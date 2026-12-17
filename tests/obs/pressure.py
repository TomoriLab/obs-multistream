"""Exercise RTMP retry, congestion isolation and emergency stop using three shared OBS outputs.

Run only inside a private Linux loopback namespace (bwrap --unshare-net). The test
launches its own Xvfb and D-Bus. It requires xauth, xdotool, FFmpeg, OBS Studio,
the native plugin and a supported physical H.264 hardware encoder.
This is a short failure-injection test, not a bound on sustained resource consumption.
"""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import select
import shutil
import socket
import struct
import sys
import subprocess
import tempfile
import threading
import time

from loopback import Session, environment, fixture, stage, targets, validate_audio, wait_for, xdo
from rtmps import PUBLISH_ACK


class Peer:
    """Read RTMP from the publisher and forward each attempt to a fresh FFmpeg listener."""

    host = "127.0.0.1"
    port_lock = threading.Lock()
    slow_bytes_per_second = 96 * 1024

    def __init__(self, home, name):
        self.home, self.name = home, name
        self.published = self.attempts = self.finished = 0
        self.paths, self.received, self.gaps = [], [], []
        self.observe_after = float("inf")
        self.accepted_at = []
        self.drop, self.slow, self.stop = threading.Event(), threading.Event(), threading.Event()
        self.error = None

    def __enter__(self):
        self.listener = socket.socket()
        # Control the TCP window before accepting. Otherwise receive autotuning can mask a stalled reader.
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 32768)
        self.listener.bind((self.host, 0))
        self.listener.listen(4)
        self.listener.settimeout(0.1)
        self.server = f"rtmp://{self.host}:{self.listener.getsockname()[1]}/live"
        self.thread = threading.Thread(target=self.serve, name=f"peer-{self.name}")
        self.thread.start()
        return self

    def __exit__(self, exc_type, exc, tb):
        self.stop.set()
        self.listener.close()
        self.thread.join(timeout=8)
        if self.thread.is_alive():
            raise TimeoutError(f"{self.name} relay thread did not stop")
        if self.error and exc_type is None:
            raise self.error

    def serve(self):
        try:
            while not self.stop.is_set():
                try:
                    client, _ = self.listener.accept()
                except TimeoutError:
                    continue
                with client:
                    self.attempts += 1
                    self.accepted_at.append(time.monotonic())
                    path = self.home / f"{self.name}-{self.attempts}.flv"
                    self.paths.append(path)
                    self.received.append(0)
                    self.gaps.append(0.0)
                    self.capture(client, path)
                    self.finished += 1
        except Exception as error:
            if not self.stop.is_set():
                self.error = error

    def capture(self, client, path):
        with ExitStack() as resources:
            # FFmpeg cannot listen on an inherited RTMP socket. Serialize local ephemeral port reservations.
            with self.port_lock:
                with socket.socket() as probe:
                    probe.bind((self.host, 0))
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
                    f"rtmp://{self.host}:{port}/live/test",
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a:0",
                    "-c",
                    "copy",
                    "-f",
                    "flv",
                    str(path),
                ]
                receiver = subprocess.Popen(
                    command,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                resources.callback(receiver.wait, timeout=3)
                resources.callback(receiver.kill)
                upstream = resources.enter_context(self.connect(port, receiver))
            try:
                self.forward(client, upstream)
            except ConnectionError:
                # A publisher which has already failed can reset a socket with media still in flight.
                if self.published < self.attempts:
                    raise
            upstream.close()
            if receiver.wait(timeout=4) != 0:
                raise RuntimeError(f"{self.name} FFmpeg receiver failed")

    def connect(self, port, receiver):
        deadline = time.monotonic() + 4
        while not self.stop.is_set() and time.monotonic() < deadline:
            if receiver.poll() is not None:
                raise RuntimeError("FFmpeg exited before accepting")
            try:
                return socket.create_connection((self.host, port), timeout=1)
            except ConnectionRefusedError:
                self.stop.wait(0.03)
        raise TimeoutError("Unable to connect to loopback FFmpeg receiver")

    def forward(self, client, upstream):
        tail = b""
        last_media = None
        next_read = 0.0
        client.settimeout(1)
        while not self.stop.is_set():
            if last_media and self.drop.is_set():
                self.drop.clear()
                client.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
                client.close()
                return
            slow = self.slow.is_set()
            delay = next_read - time.monotonic() if slow else 0
            readers = [upstream] if delay > 0 else [upstream, client]
            ready, _, _ = select.select(readers, [], [], min(delay, 0.05) if delay > 0 else 0.05)
            if client in ready:
                data = client.recv(4096 if slow else 16384)
                if not data:
                    return
                now = time.monotonic()
                if self.published == self.attempts:
                    if last_media and last_media >= self.observe_after:
                        self.gaps[-1] = max(self.gaps[-1], now - last_media)
                    last_media = now
                self.received[-1] += len(data)
                upstream.sendall(data)
                if slow:
                    next_read = now + len(data) / self.slow_bytes_per_second
            if upstream in ready:
                data = upstream.recv(16384)
                if not data:
                    return
                if self.published < self.attempts:
                    response = tail + data
                    if PUBLISH_ACK in response:
                        self.published += 1
                    tail = response[1 - len(PUBLISH_ACK) :]
                client.sendall(data)


def inspect_capture(path, min_span):
    """Check decoded media, time continuity and track choice, independent of the published UI state."""
    entries = "stream=codec_type,codec_name,width,height,sample_rate:packet=codec_type,dts_time,flags"
    probed = subprocess.check_output(
        ["ffprobe", "-v", "error", "-of", "json", "-show_entries", entries, str(path)], timeout=10
    )
    meta = json.loads(probed)
    streams = {item["codec_name"]: item for item in meta["streams"]}
    assert set(streams) == {"h264", "aac"} and int(streams["aac"]["sample_rate"]) == 48000
    assert (streams["h264"]["width"], streams["h264"]["height"]) == (1280, 720)
    spans = {}
    for kind in ("video", "audio"):
        packets = [item for item in meta["packets"] if item["codec_type"] == kind]
        if len(packets) < 60:
            raise AssertionError(f"Too few {kind} packets")
        if kind == "video":
            assert packets[0]["flags"].startswith("K"), "late receiver did not start on a keyframe"
        dts = [float(packet["dts_time"]) for packet in packets]
        deltas = [curr - prev for prev, curr in zip(dts, dts[1:])]
        spans[kind] = dts[-1] - dts[0]
        print(
            path.name,
            kind,
            "packets",
            len(packets),
            "span",
            round(spans[kind], 3),
            "max DTS gap",
            round(max(deltas), 3),
            flush=True,
        )
        # The synthetic source is 30 fps, AAC uses 1,024 samples, and FLV timestamps are ms.
        period = 1 / 30 if kind == "video" else 1024 / 48000
        assert min(deltas) > 0 and max(deltas) < period * 1.5, (kind, min(deltas), max(deltas))
        expected_span = (len(packets) - 1) * period
        assert abs(spans[kind] - expected_span) < 0.005, (kind, expected_span, spans[kind])
        assert spans[kind] >= min_span, (kind, spans[kind], min_span)
    assert abs(spans["video"] - spans["audio"]) < 0.2
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-threads",
            "2",
            "-i",
            str(path),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-f",
            "null",
            "-",
        ],
        check=True,
        timeout=20,
    )
    validate_audio(path, 1)


def exercise(client, peers):
    healthy, reset, slow = peers
    client.wait_live(3)
    wait_for(
        lambda: all((row["kbps"] or 0) > 0 for row in client.poll()["rows"])
        and all(p.published == 1 and p.received[0] > 300_000 for p in peers),
        "publish ACK, rate or media missing",
    )
    started = time.monotonic()
    before = healthy.received[0]
    healthy.observe_after = started
    offset = len(client.events)
    transitions = []
    rates = []

    def watch():
        nonlocal offset
        snapshot = client.poll()
        rows = snapshot["rows"]
        for event in client.events[offset:]:
            if not isinstance(event, dict) or "status" not in event:
                continue
            sample = event["status"]["rows"]
            states = tuple(row["state"] for row in sample)
            if not transitions or states != transitions[-1]:
                print(
                    f"+{time.monotonic() - started:.2f}s",
                    states,
                    [r["kbps"] for r in sample],
                    flush=True,
                )
                transitions.append(states)
            assert sample[0]["state"] == "live" and sample[0]["drops"] == 0
            rates.append(sample[0]["kbps"] or 0)
        offset = len(client.events)
        for peer in peers:
            if peer.error:
                raise peer.error
        assert healthy.attempts == 1 and healthy.published == 1 and healthy.finished == 0
        return rows

    def steady(seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            watch()
            time.sleep(0.1)

    steady(2.2)
    print("RST after publish", reset.received[0], "bytes", flush=True)
    dropped = time.monotonic()
    reset.drop.set()
    wait_for(lambda: watch()[1]["state"] == "retry", "reset did not enter retry", 7)
    wait_for(
        lambda: watch()[1]["state"] == "live" and reset.published == 2 and reset.received[-1] > 300_000,
        "retry did not republish",
        10,
    )
    assert reset.attempts == 2 and reset.published == 2
    backoff = reset.accepted_at[1] - dropped
    print(f"Reconnected after {backoff:.2f}s, second publish ACK with media", flush=True)
    assert 1.9 <= backoff < 8, "initial retry delay outside the expected 2s budget and startup margin"
    steady(2.2)
    assert (client.last["rows"][1]["kbps"] or 0) > 0
    recovered_before = reset.received[1]
    limit_start = time.monotonic()
    limited = slow.received[0]
    slow.slow.set()
    print("Throttling reads to 96 KiB/s", flush=True)
    wait_for(lambda: watch()[2]["state"] == "failed", "slow endpoint did not fail closed", 19)
    limit_end = time.monotonic()
    reason = client.last["rows"][2]["detail"]
    print("Slow failure reason:", reason, flush=True)
    assert "fell behind" in reason, "Expected the backlog protection, not a socket or encoder error"
    throttle_bps = (slow.received[0] - limited) / (limit_end - limit_start)
    print(
        f"Slow receiver failed after {limit_end - limit_start:.2f}s at {throttle_bps / 1024:.1f} KiB/s",
        "attempts",
        slow.attempts,
        "ACKs",
        slow.published,
        flush=True,
    )
    assert 32 * 1024 < throttle_bps < 140 * 1024 and slow.attempts == 1 and slow.published == 1
    assert reset.received[1] > recovered_before + 500_000
    # Drain TCP bytes already in flight before asserting that this output has actually closed.
    slow.slow.clear()
    wait_for(
        lambda: watch()[2]["state"] == "failed" and slow.finished == 1, "slow receiver still open", 6
    )
    closed_at = slow.received[0]
    steady(3)
    assert slow.received[0] == closed_at and slow.attempts == 1 and slow.finished == 1
    assert watch()[2]["state"] == "failed"
    assert all(t[2] != "retry" for t in transitions)
    assert all(t[1] == "live" for t in transitions[transitions.index(("live", "live", "failed")) :])
    print("Slow receiver closed before global stop. No more bytes or reconnects.", flush=True)
    assert min(rates) > 0 and healthy.received[0] > before + 2_000_000
    span = time.monotonic() - started
    print(
        "Healthy bytes during observation",
        healthy.received[0] - before,
        "max wall read gap",
        round(healthy.gaps[0], 3),
        "min sampled kbps",
        min(rates),
        "through",
        round(span, 2),
        "seconds",
        flush=True,
    )
    assert healthy.gaps[0] < 1.0

    # Stop all while a second reconnect is waiting. The next delay would be four seconds.
    reset.drop.set()
    wait_for(lambda: watch()[1]["state"] == "retry", "second reset did not enter retry", 5)
    serial = client.last["serial"]
    stopping_at = time.monotonic()
    xdo(
        "windowfocus",
        client.window,
        "key",
        "--clearmodifiers",
        "alt+t",
        "sleep",
        "0.25",
        "key",
        "Up",
        "sleep",
        "0.2",
        "key",
        "Return",
    )
    wait_for(
        lambda: client.poll()["serial"] > serial
        and all(r["state"] == "idle" for r in client.last["rows"]),
        "stop all did not drain",
        7,
    )
    print(
        f"Stop-all drain including menu navigation: {time.monotonic() - stopping_at:.2f}s", flush=True
    )
    deadline = time.monotonic() + 4.5
    while time.monotonic() < deadline:
        assert all(r["state"] == "idle" and not r["has_key"] for r in client.poll()["rows"])
        assert [p.attempts for p in peers] == [1, 2, 1]
        time.sleep(0.1)
    wait_for(lambda: all(p.finished == p.attempts for p in peers), "not all receivers closed", 6)
    print("Connections / publish ACKs:", {p.name: (p.attempts, p.published) for p in peers}, flush=True)
    assert [p.published for p in peers] == [1, 2, 1]
    return span


def run(plugin):
    if not os.environ.get("DISPLAY") or not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise RuntimeError("Private display and D-Bus required")
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-pressure-")))
        module, _ = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        peers = [stack.enter_context(Peer(home, name)) for name in ("healthy", "reset", "slow")]
        items = targets(["rtmp"] * 3)
        for t, peer in zip(items, peers, strict=True):
            t["endpoint"] = peer.server
            t["encoding"]["video_kbps"] = 6000
        items[1]["retry_limit"] = 2
        log = home / "run.log"
        out = stack.enter_context(log.open("w"))
        process = stack.enter_context(
            subprocess.Popen(
                ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
                env=environment(home),
                stdout=out,
                stderr=subprocess.STDOUT,
            )
        )
        try:
            client = Session(home, module, process)
            client.open_settings()
            client.save(items)
            for t in items:
                client.enter_key(t)
            client.command({"start": [t["id"] for t in items]})
            print(
                "Hardware paths:",
                client.last["encoders"],
                "· 3 RTMP destinations, 720p30 at 6000 + 128 kbps",
                flush=True,
            )
            span = exercise(client, peers)
            client.command("exit")
            xdo("windowfocus", client.window, "key", "ctrl+q")
            assert process.wait(timeout=15) == 0
            logs = log.read_text(errors="replace")
            count = sum("encoder 'oms-v-" in line and "created" in line for line in logs.splitlines())
            assert count == 1, count
            print("One shared video encoder.", flush=True)
            inspect_capture(peers[0].paths[0], span - 0.25)
            inspect_capture(peers[1].paths[1], 2)
            print(
                "PASS: healthy preserved, reattachment decoded, congestion isolated, stop cancelled retry."
            )
        except BaseException:
            if process.poll() is None:
                process.kill()
            for line in log.read_text(errors="replace").splitlines():
                if any(
                    token in line for token in ["[obs-multistream]", "oms-output", "oms-v-", "error:"]
                ):
                    print(line)
            print([(p.name, p.attempts, p.published, p.received, p.error) for p in peers])
            if client.last:
                print(client.last["rows"])
            raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--inside-display", action="store_true", help=argparse.SUPPRESS)
    options = parser.parse_args()
    if not __debug__:
        raise RuntimeError("Python assertions must be enabled")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("Run under bwrap --unshare-net with loopback as the only network interface")
    if options.inside_display:
        run(options.plugin)
    else:
        # Never let synthetic key events reach a real OBS session, even inside a network-only sandbox.
        with tempfile.TemporaryDirectory(prefix="oms-display-") as desktop:
            env = {k: os.environ[k] for k in ("PATH", "LD_LIBRARY_PATH") if k in os.environ}
            env.update(HOME=desktop, LANG="C.UTF-8", TMPDIR=desktop)
            args = [
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1440x900x24 -nolisten tcp",
                "dbus-run-session",
                "--",
                sys.executable,
                "-B",
                str(Path(__file__).resolve()),
                str(options.plugin.resolve(strict=True)),
                "--inside-display",
            ]
            start = time.monotonic()
            result = subprocess.run(args, env=env)
            print(f"Total integration duration: {time.monotonic() - start:.2f}s", flush=True)
            raise SystemExit(result.returncode)
