"""Loopback relays and ST-01 checks. Each relay owns one authorized publishing attempt."""

from contextlib import ExitStack
from pathlib import Path
import select
import socket
import ssl
import threading
import time

from endurance import Receiver
from isolation_limits import SLOW_BYTES_PER_SECOND as BYTES_PER_SECOND, Bucket, FlowGap
from rtmps import HOST, PUBLISH_ACK
from srt_gate import CONCLUSION, INDUCTION, handshake


class Continuity:
    """Check every IPC status, including intermediate transitions within one poll."""

    def __init__(self, epoch, healthy):
        self.epoch = epoch
        self.protected = {healthy}
        self.failed = set()
        self.restarting = None
        self.live = set()

    def observe(self, snapshot):
        if snapshot["epoch"] != self.epoch or not snapshot["main_live"]:
            raise RuntimeError("Main stream stopped or OBS profile changed")
        rows = {row["id"]: row for row in snapshot["rows"]}
        if not (self.protected | self.failed) <= rows.keys():
            raise RuntimeError("A monitored destination disappeared")
        self.live = {key for key, row in rows.items() if row["state"] == "live"}
        for target, row in rows.items():
            state = row["state"]
            if target in self.protected and (state != "live" or row["drops"]):
                raise RuntimeError(
                    f"{target}: previously healthy destination stopped or dropped frames"
                )
            if state == "retry" or (target in self.failed and state != "failed"):
                raise RuntimeError(f"{target}: unrequested restart")
            if target == self.restarting:
                # A previous failed snapshot can arrive before the manual Start command is processed.
                if state == "failed":
                    continue
                self.restarting = None
            if state == "failed":
                self.failed.add(target)

    def recover(self, target):
        if target not in self.failed:
            raise RuntimeError("Recovery requested before the sender failed closed")
        self.failed.remove(target)
        self.restarting = target

    def protect(self, target):
        if target in self.failed or target not in self.live:
            raise RuntimeError("Manual recovery failed")
        self.protected.add(target)


class Policy:
    """Rate-limit TCP plaintext reads or whole SRT datagrams, then stop forwarding."""

    def __init__(self):
        self.lock = threading.Lock()
        self.bucket = None
        self.paused = False
        self.limited = self.discarded = self.suppressed = 0
        self.wire_bytes = self.original_packets = self.original_payload = 0
        self.retries = self.retry_bytes = 0

    def limit(self, now):
        with self.lock:
            self.bucket = Bucket(BYTES_PER_SECOND, now)

    def blackout(self):
        with self.lock:
            self.paused = True

    def allowance(self, now):
        if self.paused:
            return 0
        return 16384 if self.bucket is None else self.bucket.available(now)

    def read(self, size, now):
        if self.bucket is not None:
            assert not self.paused and self.bucket.spend(size, now)
            self.limited += size

    def udp(self, packet, reply, now):
        if self.paused:
            return False
        if self.bucket is None:
            return True
        if reply:
            # Keep upstream SRT congestion feedback from masking the missing acknowledgments.
            if packet[:2] in (b"\x80\x02", b"\x80\x03"):
                self.suppressed += 1
            return False
        # Count all sender datagrams before shaping, including the IPv4 and UDP headers.
        size = len(packet) + 28
        self.wire_bytes += size
        if packet[0] & 0x80:
            return True
        if packet[4] & 0x04:
            self.retries += 1
            self.retry_bytes += size
        else:
            self.original_packets += 1
            self.original_payload += len(packet) - 16
        if not self.bucket.spend(len(packet), now):
            self.discarded += 1
            return False
        self.limited += len(packet)
        return True

    def srt_report(self, active_seconds):
        # Do not dilute a burst by counting the remaining idle part of a multi-minute outage.
        nominal = BYTES_PER_SECOND * 10 * active_seconds
        return dict(
            active_seconds=round(active_seconds, 4),
            wire_bytes=self.wire_bytes,
            original_packets=self.original_packets,
            original_payload_bytes=self.original_payload,
            original_ratio=round(self.original_payload / nominal, 3),
            retransmitted_packets=self.retries,
            retransmitted_bytes=self.retry_bytes,
            budget_bytes=int(nominal * 1.5),
            ratio=round(self.wire_bytes / nominal, 3),
        )

    def check_srt(self, active_seconds):
        summary = self.srt_report(active_seconds)
        if self.wire_bytes > summary["budget_bytes"]:
            raise RuntimeError(
                f"SRT sender exceeded 150% of the media budget during lost acknowledgments: {summary}"
            )
        # This fixed-rate fixture must not pass by filling the link with old repairs.
        if self.original_payload < 0.70 * BYTES_PER_SECOND * 10 * active_seconds:
            raise RuntimeError(f"SRT retries starved original media during ACK loss: {summary}")


def bind(protocol):
    udp = protocol == "srt"
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM if udp else socket.SOCK_STREAM)
    if not udp:
        # Advertise a bounded TCP receive window before accepting the connection.
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 32768)
    sock.bind((HOST, 0))
    if not udp:
        sock.listen(4)
        sock.settimeout(0.1)
    return sock


def endpoint(front, protocol):
    return f"{protocol}://{HOST}:{front.getsockname()[1]}" + ("" if protocol == "srt" else "/live")


class Ring(Receiver):
    """Give every authorized attempt a new four-segment FFmpeg ring."""

    def __init__(self, home, name, udp, *, segment_seconds=4):
        self.segment_seconds = segment_seconds
        self.udp = udp
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM if udp else socket.SOCK_STREAM) as probe:
            probe.bind((HOST, 0))
            self.address = probe.getsockname()
        super().__init__(home, name, "", 1280, 1)

    def __enter__(self):
        port = self.address[1]
        args = (
            ["-i", f"srt://{HOST}:{port}?mode=listener&latency=120000"]
            if self.udp
            else ["-listen", "1", "-i", f"rtmp://{HOST}:{port}/live/test"]
        )
        self.start(
            ["-analyzeduration", "100000", "-probesize", "65536", *args],
            segment_seconds=self.segment_seconds,
        )
        # Bind before reserving another ephemeral port or allowing the first UDP handshake.
        proc = Path("/proc/net/udp" if self.udp else "/proc/net/tcp")
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline and self.process.poll() is None:
            if any(
                line.split()[1].endswith(f":{port:04X}") for line in proc.read_text().splitlines()[1:]
            ):
                return self
            time.sleep(0.01)
        self.__exit__()
        raise RuntimeError(f"{self.name} FFmpeg listener did not bind")


class Bridge:
    """One connection per attempt. Preserve the public listener for manual recovery."""

    def __init__(self, front, rx, ca=None):
        self.front, self.rx, self.ca = front, rx, ca
        self.policy = Policy()
        self.flow = FlowGap()
        self.published = False
        self.error = None
        self.closed = threading.Event()
        self.stop = threading.Event()
        self.worker = threading.Thread(target=self.serve, name=rx.name)

    def __enter__(self):
        self.no_retry()
        self.worker.start()
        return self

    def __exit__(self, *_):
        self.retire()

    def retire(self):
        self.stop.set()
        self.worker.join(6)
        if self.worker.is_alive():
            raise RuntimeError("Relay worker did not stop")
        if self.error:
            raise self.error

    def no_retry(self):
        if select.select([self.front], [], [], 0)[0]:
            raise RuntimeError(f"{self.rx.name}: unexpected new connection or stale packet")

    def check(self, now):
        if self.error:
            raise self.error
        if not self.rx.udp or self.closed.is_set():
            self.no_retry()
        if not self.published or self.closed.is_set():
            raise RuntimeError(f"{self.rx.name}: receiver disconnected")
        with self.policy.lock:
            self.flow.check(now)
        self.rx.poll(now)
        self.rx.progress.check(now, 4)
        if self.rx.progress.max_lag > 3:
            raise RuntimeError(f"{self.rx.name}: media lag grew beyond three seconds")

    def serve(self):
        try:
            if self.rx.udp:
                self.udp()
            else:
                self.tcp()
        except (ConnectionError, TimeoutError, ssl.SSLError) as exc:
            # Forced pressure can close a connected publisher with bytes in flight.
            if not self.published:
                self.error = exc
        except Exception as exc:
            self.error = exc
        finally:
            self.closed.set()

    def connect(self):
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            try:
                return socket.create_connection(self.rx.address, timeout=2)
            except ConnectionRefusedError:
                if self.rx.process.poll() is not None:
                    raise RuntimeError("FFmpeg listener exited early")
                time.sleep(0.03)
        raise TimeoutError("FFmpeg did not bind")

    def tcp(self):
        with ExitStack() as stack:
            while True:
                if self.stop.is_set():
                    return
                try:
                    raw, _ = self.front.accept()
                    break
                except TimeoutError:
                    continue
            client = stack.enter_context(raw)
            client.settimeout(2)
            if self.ca is not None:
                client = stack.enter_context(
                    self.ca.context(False).wrap_socket(client, server_side=True)
                )
            sink = stack.enter_context(self.connect())
            tail = b""
            while not self.stop.is_set():
                with self.policy.lock:
                    credit = self.policy.allowance(time.monotonic())
                # Avoid one-byte reads and never drain OpenSSL's buffered plaintext during a blackout.
                allowed = credit >= 1024
                ready = allowed and self.ca is not None and client.pending()
                readers = [sink, client] if allowed else [sink]
                readable, _, _ = select.select(readers, [], [], 0 if ready else 0.01)
                if ready or client in readable:
                    with self.policy.lock:
                        permitted = self.policy.allowance(time.monotonic())
                        limited = self.policy.bucket is not None
                    if not permitted:
                        continue
                    try:
                        data = client.recv(permitted)
                    except TimeoutError:
                        continue
                    if not data:
                        return
                    with self.policy.lock:
                        if self.policy.paused:
                            continue
                        now = time.monotonic()
                        if limited:
                            self.policy.read(len(data), now)
                        if self.published:
                            self.flow.observe(now, len(data))
                    sink.sendall(data)
                if sink in readable:
                    data = sink.recv(16384)
                    if not data:
                        return
                    if not self.published:
                        response = tail + data
                        self.published = PUBLISH_ACK in response
                        tail = response[1 - len(PUBLISH_ACK) :]
                    if not self.policy.paused:
                        client.sendall(data)

    def udp(self):
        # A fresh connected socket per receiver prevents old listener replies crossing attempts.
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as back:
            back.connect(self.rx.address)
            caller = None
            while not self.stop.is_set():
                readable, _, _ = select.select([self.front, back], [], [], 0.025)
                for current in readable:
                    packet, address = current.recvfrom(65535)
                    reply = current is back
                    kind = handshake(packet)
                    if reply:
                        if caller is None:
                            raise RuntimeError("Unsolicited SRT response")
                        if kind == CONCLUSION:
                            self.published = True
                    else:
                        if caller is None and address[0] == HOST and kind == INDUCTION:
                            caller = address
                        if address != caller or (self.published and kind == INDUCTION):
                            raise RuntimeError("Unexpected second SRT caller")
                    with self.policy.lock:
                        now = time.monotonic()
                        if not self.policy.udp(packet, reply, now):
                            continue
                        if reply:
                            self.front.sendto(packet, caller)
                        else:
                            if not packet[0] & 0x80:
                                self.flow.observe(now, len(packet))
                            back.send(packet)
