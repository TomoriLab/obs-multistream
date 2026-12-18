"""Isolated Linux RTMPS receiver for generated media; no global trust changes."""

from pathlib import Path
import select
import socket
import ssl
import subprocess
import tempfile
import threading
import time

HOST = "127.0.0.1"
# Observe the AMF0 method name plus numeric transaction marker and the receiver's status.
PUBLISH_REQUEST = b"\x02\x00\x07publish\x00"
PUBLISH_ACK = b"\x00\x04code\x02\x00\x17NetStream.Publish.Start"


def obs_pid(process):
    """X11 reports the OBS process, not its enclosing bubblewrap process."""
    proc = Path("/proc") / str(process.pid)
    try:
        if (proc / "comm").read_text().strip() == "bwrap":
            children = (proc / "task" / str(process.pid) / "children").read_text().split()
            if children:
                return int(children[0])
    except FileNotFoundError:
        pass
    return process.pid


class TestCA:
    """Materialize only the public root under a fresh test directory."""

    __test__ = False

    def __init__(self, directory):
        directory = Path(directory).absolute()
        directory.mkdir(mode=0o700)
        self.trust_dir = directory / "roots"
        self.trust_dir.mkdir(mode=0o700)
        root = self.trust_dir / "ca-certificates.crt"
        self.contexts = {}

        # Destroy all private keys as soon as the in-memory server contexts are loaded.
        with tempfile.TemporaryDirectory(dir=directory) as private:

            def openssl(*args):
                subprocess.run(
                    ["openssl", *args],
                    cwd=private,
                    check=True,
                    timeout=15,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.PIPE,
                )

            openssl(
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-sha256",
                "-days",
                "1",
                "-subj",
                "/CN=OBS Multistream disposable root",
                "-keyout",
                "ca.key",
                "-out",
                root,
                "-addext",
                "basicConstraints=critical,CA:TRUE,pathlen:0",
                "-addext",
                "keyUsage=critical,keyCertSign,cRLSign",
            )
            for mismatch, identity in [(False, HOST), (True, "mismatch.invalid")]:
                san = "DNS:mismatch.invalid" if mismatch else f"IP:{HOST}"
                Path(private, "server.ext").write_text(
                    "basicConstraints=critical,CA:FALSE\n"
                    "keyUsage=critical,digitalSignature,keyEncipherment\n"
                    "extendedKeyUsage=serverAuth\n"
                    f"subjectAltName={san}\n"
                )
                openssl(
                    "req",
                    "-new",
                    "-newkey",
                    "rsa:2048",
                    "-nodes",
                    "-sha256",
                    "-subj",
                    f"/CN={identity}",
                    "-out",
                    "server.csr",
                    "-keyout",
                    "server.key",
                )
                openssl(
                    "x509",
                    "-req",
                    "-in",
                    "server.csr",
                    "-CA",
                    root,
                    "-CAkey",
                    "ca.key",
                    "-set_serial",
                    "2" if mismatch else "1",
                    "-days",
                    "1",
                    "-sha256",
                    "-extfile",
                    "server.ext",
                    "-out",
                    "server.crt",
                )
                context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                context.minimum_version = ssl.TLSVersion.TLSv1_2
                context.load_cert_chain(Path(private, "server.crt"), Path(private, "server.key"))
                self.contexts[mismatch] = context

    def client_context(self) -> ssl.SSLContext:
        context = ssl.create_default_context(cafile=str(self.trust_dir / "ca-certificates.crt"))
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        return context

    def context(self, mismatch):
        return self.contexts[mismatch]

    def wrap(self, command, home):
        # libobs reads /etc/ssl/certs directly. The test bus and X display remain inherited.
        home = Path(home).resolve(strict=True)
        if home != self.trust_dir.resolve(strict=True).parent.parent or home in (
            Path("/"),
            Path.home(),
        ):
            raise ValueError("expected the private test home containing the generated CA")
        return [
            "bwrap",
            "--die-with-parent",
            "--ro-bind",
            "/",
            "/",
            "--dev-bind",
            "/dev",
            "/dev",
            "--proc",
            "/proc",
            "--bind",
            str(home),
            str(home),
            "--ro-bind",
            str(self.trust_dir),
            "/etc/ssl/certs",
            "--unsetenv",
            "SSLKEYLOGFILE",
            "--unsetenv",
            "FFREPORT",
            "--unsetenv",
            "HTTP_PROXY",
            "--unsetenv",
            "http_proxy",
            "--unsetenv",
            "HTTPS_PROXY",
            "--unsetenv",
            "https_proxy",
            "--unsetenv",
            "ALL_PROXY",
            "--unsetenv",
            "all_proxy",
            "--setenv",
            "SSL_CERT_FILE",
            "/etc/ssl/certs/ca-certificates.crt",
            "--setenv",
            "SSL_CERT_DIR",
            "/etc/ssl/certs",
            "--",
            *command,
        ]


class RTMPSRelay:
    """Terminate test TLS locally and pass one verified connection to FFmpeg."""

    def __init__(
        self, ca: TestCA, output: Path, *, mismatch: bool = False, hold: bool = False, app: str = "live"
    ):
        self.app = app
        self._context = ca.context(mismatch)
        self.output = Path(output).absolute()
        self.attempts = 0
        self.accepted = 0
        self.rejected = 0
        self.plaintext = 0
        self.received = 0
        self.reset_after_stop = False
        self._expected_stop = threading.Event()
        self.publish_requested = False
        self.published = False
        self.hello = threading.Event()
        self.closed = threading.Event()
        self._release = threading.Event()
        self._cancel_test = hold
        self.receiver_status = None
        if not hold:
            self._release.set()
        self._stop = threading.Event()
        self._done = threading.Event()
        self._error = None

    def __enter__(self):
        if self.output.exists() or self.output.is_symlink():
            raise FileExistsError(self.output)
        self._listener = socket.create_server((HOST, 0), backlog=4)
        self._listener.settimeout(0.1)
        self.port = self._listener.getsockname()[1]
        self.server = f"rtmps://{HOST}:{self.port}/{self.app}"
        self._thread = threading.Thread(target=self._serve)
        self._thread.start()
        return self

    def release(self):
        """Allow the server to answer the pending ClientHello."""
        self._release.set()

    def __exit__(self, exc_type, exc, tb):
        self._stop.set()
        self.release()
        self._listener.close()
        self._thread.join(timeout=8)
        if exc_type is None:
            if self._thread.is_alive():
                raise TimeoutError("RTMPS relay thread did not stop")
            if self._error is not None:
                raise self._error

    def expect_stop(self):
        """Arm only for an operator stop of an already published stream."""
        if not self.published or self.closed.is_set():
            raise RuntimeError("RTMPS ended before the requested stop")
        self._expected_stop.set()

    def finish(self, timeout=15):
        """Wait for FFmpeg to finish writing a successful capture."""
        if not self._done.wait(timeout):
            raise TimeoutError("RTMPS receiver did not finish")
        if self._error is not None:
            raise self._error
        if self.accepted != 1 or not self.published or self.receiver_status != 0:
            raise RuntimeError("No successful RTMPS session")

    def _serve(self):
        try:
            while not self._stop.is_set():
                try:
                    connection, _ = self._listener.accept()
                except TimeoutError:
                    continue
                self.attempts += 1
                try:
                    with connection:
                        tls = self._handshake(connection)
                        if tls is None:
                            self.rejected += 1
                            continue
                        self.accepted += 1
                        with tls:
                            self._capture(tls)
                        return
                finally:
                    self.closed.set()
        except Exception as error:
            if not self._stop.is_set():
                self._error = error
        finally:
            self._done.set()

    def _handshake(self, connection):
        try:
            connection.settimeout(3)
            first = connection.recv(1, socket.MSG_PEEK)
            if first != b"\x16":
                self.plaintext += int(bool(first))
                return None
            self.hello.set()
            if not self._release.wait(timeout=30):
                raise RuntimeError("Timed out waiting for handshake release")
            if self._stop.is_set():
                return None
            return self._context.wrap_socket(connection, server_side=True)
        except OSError:
            return None

    def _capture(self, tls):
        with socket.socket() as probe:
            probe.bind((HOST, 0))
            port = probe.getsockname()[1]
        command = [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-listen",
            "1",
            "-i",
            f"rtmp://{HOST}:{port}/{self.app}/test",
            "-c",
            "copy",
            "-f",
            "flv",
            str(self.output),
        ]
        with subprocess.Popen(
            command, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        ) as receiver:
            try:
                with self._connect(port, receiver) as upstream:
                    try:
                        self._forward(tls, upstream)
                    except ConnectionError:
                        if not self._cancel_test:
                            raise
                self.receiver_status = receiver.wait(timeout=3)
                # A canceled client can close before sending media. The publish markers
                # must remain observable even if that leaves no valid FLV to remux.
                if self.receiver_status and not self._cancel_test:
                    raise RuntimeError("FFmpeg RTMP listener failed")
            finally:
                if receiver.poll() is None:
                    receiver.kill()
                    receiver.wait(timeout=3)

    def _connect(self, port, receiver):
        deadline = time.monotonic() + 4
        while not self._stop.is_set() and time.monotonic() < deadline:
            if receiver.poll() is not None:
                raise RuntimeError("FFmpeg RTMP listener exited before accepting")
            try:
                return socket.create_connection((HOST, port), timeout=1)
            except ConnectionRefusedError:
                self._stop.wait(0.03)
        raise TimeoutError("Unable to connect to loopback FFmpeg receiver")

    def _forward(self, tls, upstream):
        # Keep OpenSSL reads and writes on one thread and drain its decrypted buffer.
        request_tail = response_tail = b""
        while not self._stop.is_set():
            readable, _, _ = select.select([tls, upstream], [], [], 0 if tls.pending() else 0.1)
            if tls in readable or tls.pending():
                try:
                    data = tls.recv(16_384)
                except BrokenPipeError:
                    # Cancellation deliberately shuts down both socket directions. OpenSSL can
                    # return EPIPE instead of EOF, even on recv. Never swallow listener failures.
                    if not self._expected_stop.is_set() or not self.published:
                        raise
                    self.reset_after_stop = True
                    return
                if not data:
                    return
                self.received += len(data)
                if not self.publish_requested:
                    request = request_tail + data
                    self.publish_requested = PUBLISH_REQUEST in request
                    request_tail = request[1 - len(PUBLISH_REQUEST) :]
                upstream.sendall(data)
            if upstream in readable:
                data = upstream.recv(16_384)
                if not data:
                    return
                if not self.published:
                    response = response_tail + data
                    self.published = PUBLISH_ACK in response
                    response_tail = response[1 - len(PUBLISH_ACK) :]
                tls.sendall(data)
