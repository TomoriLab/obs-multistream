"""Test a real H.264 NVENC start refusal while two OBS streams are already live."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

from cycles import finish_process
from endurance import EncoderLog, emit, nvenc_sessions, verify_clip
from keychain import stop_all
from load import environment, stage
from loopback import Session, fixture, targets, wait_for, xdo
from pressure import Peer, inspect_capture


def verify_isolation(snapshots, sessions_before, sessions_after, attempts, *, corrected=False):
    if not snapshots or attempts != (1, 1, 0):
        raise RuntimeError("Missing status or unexpected RTMP connection")
    if (
        len(sessions_before) != 2
        or sessions_before != sessions_after
        or any(values != ["H.264", "1280", "720"] for values in sessions_before.values())
    ):
        raise RuntimeError("A protected NVENC session changed")
    failed = False
    for status in snapshots:
        rows = status["rows"]
        if not status["main_live"] or [r["id"] for r in rows] != ["local-0", "local-1"]:
            raise RuntimeError("Main output stopped or destinations changed")
        healthy, rejected = rows
        if healthy["state"] != "live" or healthy["drops"] != 0:
            raise RuntimeError("Healthy output was interrupted or dropped frames")
        if corrected:
            if rejected["state"] not in ("failed", "idle"):
                raise RuntimeError("Saving a correction caused an unrequested start")
        elif rejected["state"] == "failed":
            failed = True
        elif failed or rejected["state"] not in ("idle", "starting", "stopping"):
            raise RuntimeError("Rejected output started or attempted a retry")
    if not corrected and not failed:
        raise RuntimeError("New destination did not reach a terminal failure")


def verify_refusal(lines):
    created = [line for line in lines if "encoder 'oms-v-" in line and "created" in line]
    if not created or any("(obs_nvenc_h264" not in line for line in created):
        raise RuntimeError("Expected only NVENC video encoder creation during the rejected start")
    if not any(
        "nvEncInitializeEncoder" in line and "NV_ENC_ERR_INVALID_PARAM" in line for line in lines
    ):
        raise RuntimeError("No matching NVENC driver refusal for the unsupported frame size")


def exercise(client, items, peers, log):
    main, healthy, candidate = peers

    def toggle_main():
        xdo(
            "windowfocus",
            client.window,
            "mousemove",
            "--window",
            client.window,
            "1178",
            "716",
            "click",
            "1",
        )

    toggle_main()
    wait_for(lambda: client.poll()["main_live"] and main.published == 1, "Main output did not start")
    client.command({"start": [items[0]["id"]]})
    client.wait_live(1)
    wait_for(
        lambda: client.poll()["rows"][0]["drops"] == 0
        and all(peer.published == 1 and peer.received[0] > 1_200_000 for peer in (main, healthy)),
        "Missing protected media before admission",
    )

    sessions = nvenc_sessions(client.process.pid, 2)
    before = [p.received[0] for p in (main, healthy)]
    first = len(client.events)
    offset = log.stat().st_size
    client.command({"start": [items[1]["id"]]}, accepted=False)
    wait_for(lambda: client.poll()["rows"][1]["state"] == "failed", "Missing hardware rejection")
    if "Encoder init failed" not in client.last["rows"][1]["detail"]:
        raise RuntimeError("OBS rejected the request for a reason other than encoder initialization")
    # Observe beyond the first retry deadline. Check every intermediate state, not just the last one.
    time.sleep(3)
    client.poll()
    snapshots = [event["status"] for event in client.events[first:] if "status" in event]
    verify_isolation(
        snapshots,
        sessions,
        nvenc_sessions(client.process.pid, 2),
        tuple(peer.attempts for peer in peers),
    )
    if any(p.received[0] <= count for p, count in zip((main, healthy), before, strict=True)):
        raise RuntimeError("Protected receivers stopped advancing")
    with log.open("rb") as stream:
        stream.seek(offset)
        verify_refusal(stream.read().decode(errors="replace").splitlines())
    emit("isolated", attempts=[p.attempts for p in peers], snapshots=len(snapshots))

    # Only a new user request may start the corrected destination.
    items[1]["encoding"] = items[0]["encoding"].copy()
    first = len(client.events)
    client.save(items)
    if not client.last["rows"][1]["has_key"]:
        client.enter_key(items[1])
    # An immediate check can miss work still queued behind the settings reply.
    time.sleep(2.5)
    client.poll()
    verify_isolation(
        [event["status"] for event in client.events[first:] if "status" in event],
        sessions,
        nvenc_sessions(client.process.pid, 2),
        tuple(peer.attempts for peer in peers),
        corrected=True,
    )
    client.command({"start": [items[1]["id"]]})
    client.wait_live(2)
    wait_for(
        lambda: candidate.published == 1 and candidate.received[0] >= 1_600_000,
        "Corrected target did not receive media",
    )
    if nvenc_sessions(client.process.pid, 2) != sessions:
        raise RuntimeError("Corrected target did not share the active encoder")
    stop_all(client)
    if not client.poll()["main_live"]:
        raise RuntimeError("Stopping extra streams interrupted the main output")
    toggle_main()
    wait_for(lambda: not client.poll()["main_live"] and main.finished == 1, "Main did not stop")
    client.command("exit")
    xdo("windowfocus", client.window, "key", "ctrl+q")
    if client.process.wait(timeout=20) != 0:
        raise RuntimeError("OBS did not exit cleanly")
    for peer in peers:
        if peer.error:
            raise peer.error
        if not peer.attempts == peer.published == peer.finished == 1:
            raise RuntimeError(f"{peer.name} disconnected or published twice")
    verify_clip(main.paths[0], 1280, 1)
    inspect_capture(healthy.paths[0], 6)
    inspect_capture(candidate.paths[0], 2)


def run(plugin):
    if (
        not __debug__
        or os.getenv("OMS_ISOLATED") != "1"
        or {n for _, n in socket.if_nameindex()} != {"lo"}
    ):
        raise RuntimeError("Run with assertions enabled via tests/obs/run.sh hardware")
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-hardware-")))
        module, profile = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        peers = [stack.enter_context(Peer(home, name)) for name in ("main", "healthy", "candidate")]
        items = targets(["rtmp", "rtmp"])
        for item, peer in zip(items, peers[1:], strict=True):
            item["endpoint"] = peer.server
            item["encoding"]["encoder"] = "nvenc"
        # This legal profile size is below the minimum supported by the NVENC device under test.
        items[1]["encoding"].update(width=128, height=72)
        (profile / "service.json").write_text(
            json.dumps({"type": "rtmp_custom", "settings": {"server": peers[0].server, "key": "test"}})
        )
        with (profile / "basic.ini").open("a") as out:
            out.write(
                "[Output]\nMode=Simple\n[SimpleOutput]\nStreamEncoder=nvenc\nVBitrate=3000\nABitrate=128\n"
            )
        log = home / "run.log"
        process = subprocess.Popen(
            ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
            env=environment(home),
            stdout=stack.enter_context(log.open("w")),
            stderr=subprocess.STDOUT,
        )
        stack.callback(finish_process, process)
        client = Session(home, module, process)
        client.open_settings()
        client.save(items)
        for item in items:
            client.enter_key(item)
        exercise(client, items, peers, log)
        with log.open("rb") as output:
            lifecycle = EncoderLog(output)
            lifecycle.check(2, audio=1, outputs=3)
        emit(
            "passed",
            sessions=2,
            publications=[p.published for p in peers],
            plugin_video_encoders=lifecycle.created,
            plugin_audio_encoders=lifecycle.audio_created,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    run(parser.parse_args().plugin.resolve(strict=True))
