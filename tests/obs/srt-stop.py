"""Run real SRT cancellation and integrity tests through tests/obs/run.sh srt-stop.

All captures and credentials are synthetic. This requires a supported hardware encoder.
Only one OBS process, one destination and one hardware session are used at a time.
"""

import argparse
from contextlib import ExitStack
from itertools import groupby
import json
import os
from pathlib import Path
import resource
import shutil
import socket
import subprocess
import tempfile
import time

from cycles import finish_process
from load import environment, stage
from loopback import Session, fixture, targets, validate_audio, wait_for, xdo
from srt_gate import BAD_SECRET, CONCLUSION, HOST, INDUCTION, Gate


CONTROLS = ("control", "encrypted", "loss")
MODES = CONTROLS + ("bad-secret", "silent", "quit", "cancel", "tombstone", "abrupt")
MATCHED = "synthetic-passphrase"
MISMATCHED = "synthetic-wrong-pass"


def receiver(home, gate, mode):
    server = f"srt://{HOST}:{gate.listener[1]}?mode=listener&latency=120000&enforced_encryption=1"
    if mode in {"encrypted", "loss"}:
        server += f"&passphrase={MATCHED}"
    elif mode == "bad-secret":
        server += f"&passphrase={MISMATCHED}"
    return subprocess.Popen(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-analyzeduration",
            "100000",
            "-probesize",
            "32768",
            "-i",
            server,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-c",
            "copy",
            str(home / "capture.mkv"),
        ],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def states(client):
    rows = (
        event["status"]["rows"][0]["state"]
        for event in client.events
        if isinstance(event, dict) and event.get("status", {}).get("rows")
    )
    return [state for state, _ in groupby(rows)]


def state(client):
    return client.poll()["rows"][0]["state"]


def stop_all(client, gate, mode):
    serial = client.last["serial"]
    xdo(
        "windowfocus",
        client.window,
        "key",
        "--clearmodifiers",
        "alt+t",
        "sleep",
        ".25",
        "key",
        "Up",
        "sleep",
        ".15",
    )
    if mode == "abrupt":
        # Race the first packet by releasing the final server reply with the stop action preselected.
        gate.release.set()
        assert gate.forwarded.wait(1) and gate.error is None
    requested = time.monotonic()
    xdo("key", "Return")
    wait_for(
        lambda: client.poll()["serial"] > serial
        and client.last["rows"][0]["state"] in ("stopping", "idle"),
        "Stop not acknowledged",
        6,
    )
    # The new serial is the observable stop fence. Hardware cleanup may finish later.
    gate.mark_cancelled()
    ack = time.monotonic()
    if mode == "cancel":
        assert not gate.stats["client_conclusion"] and not gate.stats["data_packets"]
        gate.release.set()
    wait_for(lambda: state(client) == "idle", "SRT output did not drain", 8)
    idle = time.monotonic()
    if mode == "tombstone":
        # Deliver an authentic, previously withheld CONCLUSION only after this attempt is retired.
        gate.release.set()
    if mode in ("cancel", "tombstone"):
        assert gate.forwarded.wait(1) and gate.error is None
    print(f"Stop → ack {ack - requested:.3f}s, stop → idle {idle - requested:.3f}s", flush=True)
    return idle - requested


def observe_end(client, expected):
    # Stay beyond the first 2s retry interval to catch stale scheduled starts.
    end = time.monotonic() + 2.4
    while time.monotonic() < end:
        assert state(client) == expected
        time.sleep(0.1)


def capture_positive_control(home, rx):
    assert rx.wait(timeout=5) == 0
    movie = home / "capture.mkv"
    data = json.loads(
        subprocess.check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,width,height,sample_rate:packet=codec_type,dts_time,flags",
                "-of",
                "json",
                str(movie),
            ],
            timeout=10,
        )
    )
    streams = {item["codec_name"]: item for item in data["streams"]}
    assert set(streams) == {"h264", "aac"} and int(streams["aac"]["sample_rate"]) == 48000
    assert (streams["h264"]["width"], streams["h264"]["height"]) == (640, 360)
    for kind in ["video", "audio"]:
        packets = [item for item in data["packets"] if item["codec_type"] == kind]
        assert len(packets) > 60
        if kind == "video":
            assert packets[0]["flags"].startswith("K")
        dts = [float(item["dts_time"]) for item in packets]
        periods = [b - a for a, b in zip(dts, dts[1:])]
        print(f"{kind}: {len(packets)} packets, maximum gap {max(periods):.3f}s", flush=True)
        assert min(periods) > 0 and max(periods) < (0.050 if kind == "video" else 0.035)
    subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", str(movie), "-f", "null", "-"],
        check=True,
        timeout=10,
    )
    validate_audio(movie, 2)


def positive(client, gate, mode):
    # Establish a normal connection after the same delay as the cancellation test.
    time.sleep(0.60)
    gate.release.set()
    client.wait_live(1)
    wait_for(
        lambda: (client.poll()["rows"][0]["kbps"] or 0) > 0 and gate.stats["data_bytes"] > 250_000,
        "No SRT payload confirmed",
        8,
    )
    if mode == "loss":
        for n in (1, 2):
            previous = gate.stats["original_packets"]
            gate.lose_one()
            wait_for(lambda: gate.stats["dropped"] == n, "No original packet dropped", 2)
            wait_for(lambda: gate.stats["recovered"] == n, "No matching retransmission", 2)
            wait_for(lambda: gate.stats["acked"] == n, "Recovered packet not acknowledged", 2)
            wait_for(
                lambda: gate.stats["original_packets"] >= previous + 100,
                "Media did not continue after loss",
                3,
            )
        print("Lost and recovered sequence IDs:", gate.verify_recovery(), flush=True)
    wait_for(lambda: gate.stats["data_bytes"] > 780_000, "Control stream too short", 7)
    assert state(client) == "live"
    assert gate.stats["server_conclusion"] and gate.stats["client_conclusion"]
    if mode == "control":
        assert gate.stats["ts_packets"] > 0 and gate.stats["encrypted_packets"] == 0
    else:
        assert (
            gate.stats["data_packets"] == gate.stats["encrypted_packets"]
            and not gate.stats["ts_packets"]
        )


def run(plugin, mode):
    print("Scenario:", mode, flush=True)
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-srt-")))
        module, _ = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        target = targets(["srt"])[0]
        target["srt_connect_timeout_ms"] = 5000
        target["srt_encrypted"] = mode in ("encrypted", "bad-secret", "loss")
        target["allow_plaintext"] = not target["srt_encrypted"]
        phase = CONCLUSION if mode in ("tombstone", "abrupt") else INDUCTION
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.bind((HOST, 0))
            gate = stack.enter_context(Gate(probe.getsockname()[1], phase))
        target["endpoint"] = gate.server
        rx = receiver(home, gate, mode)
        stack.callback(finish_process, rx)
        log = home / "run.log"
        out = stack.enter_context(log.open("w"))
        obs = subprocess.Popen(
            ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
            env=environment(home),
            stdout=out,
            stderr=subprocess.STDOUT,
        )
        stack.callback(finish_process, obs)
        client = Session(home, module, obs)
        client.open_settings()
        client.save([target])
        if target["srt_encrypted"]:
            client.enter_key(target)
        elapsed = None
        try:
            assert rx.poll() is None, "FFmpeg listener failed before OBS started"
            client.command({"start": [target["id"]]})
            assert gate.held.wait(timeout=5) and gate.error is None, "No expected handshake response"
            assert state(client) == "starting" and not gate.stats["data_packets"]
            if mode in CONTROLS:
                positive(client, gate, mode)
                elapsed = stop_all(client, gate, mode)
                capture_positive_control(home, rx)
            elif mode == "bad-secret":
                gate.release.set()
                wait_for(lambda: state(client) == "failed", "Mismatch did not fail closed", 9)
                print("Mismatch notice:", client.last["rows"][0]["detail"], flush=True)
                observe_end(client, "failed")
            elif mode != "quit":
                elapsed = stop_all(client, gate, mode)
                observe_end(client, "idle")

            client.command("exit")
            shutdown = time.monotonic()
            xdo("windowfocus", client.window, "key", "--clearmodifiers", "ctrl+q")
            if mode == "quit":
                gate.mark_cancelled()
            assert obs.wait(timeout=6) == 0
            print(f"OBS exit 0 in {time.monotonic() - shutdown:.3f}s", flush=True)
            gate.finish()
        finally:
            print("States:", states(client), "Wire:", dict(gate.stats), "OBS:", obs.poll(), flush=True)
        logs = log.read_text(errors="replace")
        assert MATCHED not in logs and MISMATCHED not in logs
        # Intermediate IPC updates can be coalesced. A second start or a state reversal is never valid.
        sequence = states(client)
        expected = [
            "idle",
            "starting",
            "live",
            "stopping",
            "failed" if mode == "bad-secret" else "idle",
        ]
        assert sequence[:2] == expected[:2] and sequence.count("starting") == 1
        assert sequence in (
            expected,
            expected[:3] + expected[4:],
            expected[:2] + expected[3:],
            expected[:2] + expected[4:],
        ) or (mode == "quit" and sequence == expected[:2])
        if mode not in CONTROLS and mode != "abrupt":
            assert "live" not in states(client)
            assert not gate.stats["data_packets"], "Cancelled or unauthorized session emitted data"
            movie = home / "capture.mkv"
            assert not movie.exists() or not movie.stat().st_size
        if mode == "bad-secret":
            assert gate.stats[f"rejection_{BAD_SECRET}"] and not gate.stats["server_conclusion"]
        if mode in ("cancel", "silent", "quit"):
            assert not gate.stats["client_conclusion"] and not gate.stats["server_conclusion"]
        for kind in ("induction", "conclusion", "data"):
            assert not gate.stats["post_cancel_" + kind], f"Traffic after stop acknowledgement: {kind}"
        if elapsed is not None:
            assert elapsed <= 1.5, "Stop to idle exceeded the unloaded-host budget"
        print("PASS", mode, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--mode", nargs="+", choices=MODES, default=list(MODES))
    opts = parser.parse_args()
    if (
        os.environ.get("OMS_ISOLATED") != "1"
        or {name for _, name in socket.if_nameindex()} != {"lo"}
        or not os.environ.get("DISPLAY")
        or not os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    ):
        raise RuntimeError("Use the isolated OBS test launcher")
    if not __debug__:
        raise RuntimeError("This test requires Python assertions enabled")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    for selected in opts.mode:
        run(opts.plugin, selected)
