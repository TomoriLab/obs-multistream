"""ST-04. Cancel pending RTMPS and SRT handshakes repeatedly in one isolated OBS instance.

Use tests/obs/run.sh cancel-cycles <plugin> [--count 100]. The elapsed time from
pressing Return in Tools to the observed IPC stop acknowledgment includes UI
dispatch, the controller and companion IPC. The default run requires 100 stops.
"""

import argparse
from contextlib import ExitStack
from itertools import groupby
import math
import os
from pathlib import Path
import resource
import secrets
import selectors
import shutil
import socket
import subprocess
import tempfile
import time
from types import SimpleNamespace

from cycles import finish_process, key_dialog, private_store
from endurance_metrics import sample_process
from load import environment, stage
from loopback import Session, fixture, targets, xdo
from rtmps import RTMPSRelay, TestCA, obs_pid
from srt_gate import Gate, HOST


def p95(samples):
    if not samples:
        raise ValueError("Missing timing samples")
    return sorted(samples)[math.ceil(0.95 * len(samples)) - 1]


def verify_states(events, ids, count=1):
    # Examine every update so rapid Live, retry or restart transitions cannot hide between polls.
    statuses = [event["status"] for event in events if isinstance(event, dict) and "status" in event]
    assert statuses
    for status in statuses:
        assert [row["id"] for row in status["rows"]] == ids
        assert not status.get("main_live")
    for index, name in enumerate(ids):
        states = (status["rows"][index]["state"] for status in statuses)
        changes = [state for state, _ in groupby(states)]
        if changes[0] == "idle":
            changes.pop(0)
        transitions = iter(changes)
        for _ in range(count):
            assert next(transitions, None) == "starting", (name, changes)
            end = next(transitions, None)
            if end == "stopping":
                end = next(transitions, None)
            assert end == "idle", (name, changes)
        assert next(transitions, None) is None, (name, changes)


def verify_retired(retired):
    # Keep each old port bound in the test process. After a gate stops forwarding,
    # a late retry must still be visible even after a subsequent destination save.
    for key, _ in retired.select(0):
        while True:
            try:
                packet, source = key.fileobj.recvfrom(65535, socket.MSG_DONTWAIT)
            except BlockingIOError:
                break
            if source != key.data:
                assert packet[:2] == b"\x80\x05", "SRT traffic from an already retired attempt"


def verify_wire(tls, stats, count=1):
    assert tls.attempts == tls.rejected == count, (tls.attempts, tls.rejected, count)
    assert not (tls.accepted or tls.plaintext or tls.received or tls.publish_requested or tls.published)
    assert stats["client_induction"] and stats["server_induction"]
    for kind in (
        "client_conclusion",
        "server_conclusion",
        "data_packets",
        "post_cancel_induction",
        "post_cancel_conclusion",
        "post_cancel_data",
    ):
        assert not stats[kind], f"Unexpected SRT traffic: {kind}"


class ReusableTLS(RTMPSRelay):
    """Preserve the authority and keychain binding, including cumulative connection counters."""

    def arm(self, previous):
        assert self.attempts == self.rejected == previous, "Unexpected extra TLS connection"
        assert not previous or self.closed.is_set()
        self._release.clear()
        self.hello.clear()
        self.closed.clear()

    def retired(self):
        assert self.closed.wait(2), "TLS socket remained open after cancellation"
        self._release.clear()
        if self._error is not None:
            raise self._error


def stop_all(client, tls, gate):
    xdo(
        "windowfocus",
        client.window,
        "key",
        "--clearmodifiers",
        "alt+t",
        "sleep",
        ".12",
        "key",
        "Up",
        "sleep",
        ".06",
    )
    before = client.poll()
    assert all(row["state"] == "starting" for row in before["rows"])
    serial = before["serial"]
    start = time.monotonic()
    xdo("key", "Return")
    ack = None
    states = {"starting"}
    # The ordinary wait_for helper polls every 100 ms, too coarse for ST-04.
    while time.monotonic() - start < 5:
        status = client.poll()
        states = {row["state"] for row in status["rows"]}
        if ack is None and status["serial"] > serial and states <= {"stopping", "idle"}:
            ack = time.monotonic() - start
            gate.mark_cancelled()
            gate.release.set()
            tls.release()
        if ack is not None and states == {"idle"}:
            return ack, time.monotonic() - start
        time.sleep(0.002)
    raise AssertionError(f"Stop did not drain within 5 s, ack={ack}, states={states}")


def cycle(client, tls, gate, ids, round_number, final):
    tls.arm(round_number - 1)
    offset = len(client.events)
    client.command({"start": ids})
    assert tls.hello.wait(4), "No TLS ClientHello"
    assert gate.held.wait(4) and not gate.error, "No SRT INDUCTION reply"
    ack, idle = stop_all(client, tls, gate)
    assert gate.forwarded.wait(1) and not gate.error
    tls.retired()
    if final:
        # Keep both receivers alive beyond the first retry interval to catch stale timers.
        until = time.monotonic() + 2.4
        while time.monotonic() < until:
            assert all(row["state"] == "idle" for row in client.poll()["rows"])
            time.sleep(0.05)
    assert client.poll()["rows"][0]["has_key"], "Disposable RTMPS keychain reference lost"
    verify_states(client.events[offset:], ids)
    verify_wire(tls, gate.stats, round_number)
    return ack, idle


def verify_native(home, module, log, marker, count):
    lines = log.read_text(errors="replace").splitlines()
    for kind, expected in (("'oms-v-", count), ("'oms-a-", count), ("'oms-output-", 2 * count)):
        creations = sum(kind in row and "created" in row for row in lines)
        releases = sum(kind in row and "destroyed" in row for row in lines)
        assert creations == releases == expected, (kind, creations, releases, expected)
    for path in [log, module / "reports", *(home / ".config").rglob("*")]:
        if path.is_file():
            assert marker.encode() not in path.read_bytes(), f"Credential leaked into {path.name}"


def run(plugin, count):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-st04-")))
        module, _ = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        private_store(stack, home)

        ca = TestCA(home / "ca")
        tls = stack.enter_context(ReusableTLS(ca, home / "capture.flv", hold=True))
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.bind((HOST, 0))
            listener = probe.getsockname()[1]
        capture = home / "capture.mkv"
        rx = subprocess.Popen(
            [
                "ffmpeg",
                "-nostdin",
                "-v",
                "error",
                "-i",
                f"srt://{HOST}:{listener}?mode=listener&latency=120000",
                "-map",
                "0:v:0",
                "-map",
                "0:a:0",
                "-c",
                "copy",
                str(capture),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        stack.callback(finish_process, rx)
        log = home / "run.log"
        out = stack.enter_context(log.open("w"))
        command = [
            "/usr/bin/obs",
            "--multi",
            "--disable-updater",
            "--disable-missing-files-check",
            "--verbose",
        ]
        process = subprocess.Popen(
            ca.wrap(command, home), env=environment(home), stdout=out, stderr=subprocess.STDOUT
        )
        stack.callback(finish_process, process)
        client = Session(home, module, process)
        client.open_settings()
        pid = obs_pid(process)
        # The credential dialog belongs to the OBS child inside the private CA mount.
        ui = SimpleNamespace(
            home=home, process=SimpleNamespace(pid=pid), command=client.command, poll=client.poll
        )
        marker = "omsprobe" + secrets.token_hex(8)
        rtmps, srt = targets(["rtmps", "srt"])
        rtmps.update(endpoint=tls.server, encoding=srt["encoding"].copy())
        srt.update(srt_connect_timeout_ms=5000)
        ids = [rtmps["id"], srt["id"]]
        acks, drains, samples = [], [], []
        retired = stack.enter_context(selectors.DefaultSelector())

        for number in range(1, count + 1):
            # Give each attempt a distinct UDP destination. Keep the RTMPS authority unchanged.
            with Gate(listener) as gate:
                srt["endpoint"] = gate.server
                client.save([rtmps, srt], dict(max_video_sessions=1, max_kbps=3456))
                if number == 1:
                    key_dialog(ui, rtmps, marker)
                    event_start = len(client.events)
                assert rx.poll() is None
                ack, idle = cycle(client, tls, gate, ids, number, number == count)
                port = stack.enter_context(gate.socket.dup())
                retired.register(port, selectors.EVENT_READ, gate.listener)
            verify_retired(retired)
            verify_wire(tls, gate.stats, number)
            assert rx.poll() is None and not capture.exists() and not tls.output.exists()
            sample = sample_process(pid)
            acks.append(ack)
            drains.append(idle)
            samples.append(sample)
            if number in (1, count) or number % 10 == 0:
                print(
                    f"{number}/{count} ack={ack * 1000:.1f} ms idle={idle * 1000:.1f} ms "
                    f"handles={sample.handles} RSS={sample.rss_kib} KiB threads={sample.threads}",
                    flush=True,
                )

        verify_states(client.events[event_start:], ids, count)
        client.command("exit")
        xdo("windowfocus", client.window, "key", "--clearmodifiers", "ctrl+q")
        assert process.wait(timeout=6) == 0
        verify_wire(tls, gate.stats, count)
        verify_retired(retired)
        verify_native(home, module, log, marker, count)
        baseline = 4 if len(samples) > 4 else 1
        base = samples[baseline - 1]
        print(
            f"Stop acknowledgment p95={p95(acks) * 1000:.1f} ms max={max(acks) * 1000:.1f} ms, "
            f"idle p95={p95(drains) * 1000:.1f} ms max={max(drains) * 1000:.1f} ms, "
            f"vs cycle {baseline} handles delta={sample.handles - base.handles:+d}, RSS delta={sample.rss_kib - base.rss_kib:+d} KiB, "
            f"max sampled RSS={max(s.rss_kib for s in samples)} KiB",
            flush=True,
        )
        assert sample.handles <= base.handles + 4
        assert p95(acks) <= 0.1 and max(drains) <= 5
        print(
            f"PASS ST-04 {count} cycles, {count * 2} canceled connections, "
            "zero accepted publications, balanced native lifetimes.",
            flush=True,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--count", type=int, default=100)
    args = parser.parse_args()
    if args.count < 1:
        parser.error("--count must be positive")
    if (
        os.environ.get("OMS_ISOLATED") != "1"
        or {name for _, name in socket.if_nameindex()} != {"lo"}
        or not os.environ.get("DISPLAY")
        or not os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    ):
        raise RuntimeError("Use the isolated OBS test launcher")
    if not __debug__:
        raise RuntimeError("Python assertions are required")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    run(args.plugin, args.count)
