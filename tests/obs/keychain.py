"""Exercise credential lifetime across retries on the isolated OBS test desktop."""

import argparse
from contextlib import ExitStack
import os
from pathlib import Path
import re
import secrets
import shutil
import socket
import subprocess
import tempfile
import time

from cycles import finish_process, key_dialog, private_store
from endurance import EncoderLog, emit, helper_pid, sample_nvenc, verify_clip
from load import environment, stage
from loopback import Session, fixture, targets, wait_for, xdo
from pressure import Peer


def bus_call(destination, path, method, *arguments):
    if os.getenv("OMS_ISOLATED") != "1" or not os.getenv("DBUS_SESSION_BUS_ADDRESS"):
        raise RuntimeError("Missing private test bus")
    return subprocess.check_output(
        [
            "gdbus",
            "call",
            "--session",
            "--dest",
            destination,
            "--object-path",
            path,
            "--method",
            method,
            *arguments,
        ],
        timeout=3,
        text=True,
    ).strip()


def get_keyring_owner():
    bus = "org.freedesktop.DBus"
    path = "/org/freedesktop/DBus"
    name = re.fullmatch(
        r"\('(:[0-9]+\.[0-9]+)',\)",
        bus_call(bus, path, bus + ".GetNameOwner", "org.freedesktop.secrets"),
    )
    if not name:
        raise RuntimeError("Missing private Secret Service owner")
    process = re.fullmatch(
        r"\(uint32 ([0-9]+),\)",
        bus_call(bus, path, bus + ".GetConnectionUnixProcessID", name[1]),
    )
    if not process:
        raise RuntimeError("Missing private Secret Service process ID")
    return name[1], int(process[1])


def request_lock(owner):
    root = "/org/freedesktop/secrets"
    login = root + "/collection/login"
    bus_call(owner, root, "org.freedesktop.Secret.Service.Lock", f"['{login}']")
    state = bus_call(
        owner,
        login,
        "org.freedesktop.DBus.Properties.Get",
        "org.freedesktop.Secret.Collection",
        "Locked",
    )
    if state != "(<true>,)":
        raise RuntimeError("Disposable keyring did not lock")


def lock_test_collection(daemon):
    if daemon.poll() is not None:
        raise RuntimeError("Disposable keyring exited")
    owner, pid = get_keyring_owner()
    if pid != daemon.pid:
        raise RuntimeError("Secret Service is not the keyring started by this test")
    # Address the unique bus owner so a service restart cannot redirect this request.
    request_lock(owner)


def stop_all(client):
    serial = client.poll()["serial"]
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
        "Stop All did not drain the private outputs",
    )


def verify_new_profile(previous_epoch, snapshot):
    if snapshot["epoch"] <= previous_epoch or snapshot["rows"] or snapshot["config"]["targets"]:
        raise RuntimeError("The new profile inherited old destinations or approvals")


def check_new_session(client, old_helper):
    wait_for(lambda: not Path(f"/proc/{old_helper}").exists(), "Previous settings process survived")
    # The test helper starts its commands at one. Never replay the previous profile's commands.
    (client.module / "commands").rename(client.home / "previous-commands")
    (client.module / "commands").mkdir()
    (client.module / "reports").rename(client.home / "previous-reports")
    fresh = Session(client.home, client.module, client.process)
    xdo("windowfocus", client.window, "key", "--clearmodifiers", "alt+t", "sleep", "0.25", "key", "m")
    snapshot = wait_for(fresh.poll, "No snapshot for the new OBS profile", 6)
    verify_new_profile(client.last["epoch"], snapshot)
    fresh.command("exit")


def exercise(client, daemon, items, retry, healthy, scenario):
    client.command({"start": [item["id"] for item in items]})
    client.wait_live(2)
    wait_for(
        lambda: all(p.published == 1 and p.received[0] >= 1_600_000 for p in (retry, healthy)),
        "Both receivers must receive decodable media before the reset",
    )
    sample_nvenc(client.process.pid, 1)
    retry.drop.set()
    wait_for(lambda: client.poll()["rows"][0]["state"] == "retry", "Retry did not start")
    # RetryPolicy waits two seconds on the first disconnect. Observe one extra second for late dials.
    retry_deadline = time.monotonic() + 2
    if retry.attempts != 1 or client.poll()["rows"][1]["state"] != "live":
        raise RuntimeError("The pending retry was not isolated to one destination")
    if scenario == "lock":
        before = healthy.received[0]
        lock_test_collection(daemon)
        if client.poll()["rows"][0]["state"] != "retry" or retry.attempts != 1:
            raise RuntimeError("Keyring lock missed the pending retry")
        wait_for(
            lambda: retry.published == 2 and retry.received[-1] >= 1_600_000,
            "The approved attempt did not recover with the locked keyring",
        )
        if (
            healthy.attempts != 1
            or healthy.received[0] <= before
            or any(row["state"] != "live" for row in client.poll()["rows"])
        ):
            raise RuntimeError("Existing stream interrupted during keyring lock")
        stop_all(client)
        client.command({"start": [items[0]["id"]]})
        wait_for(
            lambda: client.poll()["rows"][0]["state"] == "failed",
            "Manual restart must recheck the locked keyring",
        )
        if "keychain" not in client.last["rows"][0]["detail"].lower():
            raise RuntimeError("Restart failed for a different reason")
        client.command("exit")
    elif scenario == "profile":
        old_helper = helper_pid(client.process.pid, client.module)
        xdo(
            "windowfocus",
            client.window,
            "key",
            "--clearmodifiers",
            "alt+p",
            "sleep",
            "0.2",
            "key",
            "Up",
            "key",
            "Return",
        )
        wait_for(
            lambda: xdo(
                "search",
                "--all",
                "--onlyvisible",
                "--pid",
                str(client.process.pid),
                "--name",
                "Profile: ZAlternate",
                check=False,
            ),
            "Alternate OBS profile was not selected",
            6,
        )
        check_new_session(client, old_helper)
    if scenario != "exit":
        time.sleep(max(0, retry_deadline + 1 - time.monotonic()))
        if any(p.finished != p.attempts for p in (healthy, retry)):
            raise RuntimeError("An output survived a stop or profile switch")
        sample_nvenc(client.process.pid, 0)
    elif client.poll()["rows"][0]["state"] != "retry" or retry.attempts != 1:
        raise RuntimeError("OBS exit missed the pending retry")
    xdo("windowfocus", client.window, "key", "ctrl+q")
    if client.process.wait(timeout=15) != 0:
        raise RuntimeError("OBS did not exit cleanly")
    wait_for(
        lambda: all(p.finished == p.attempts for p in (healthy, retry)),
        "Loopback receivers did not close",
        6,
    )
    for peer, count in ((healthy, 1), (retry, 2 if scenario == "lock" else 1)):
        if peer.error:
            raise peer.error
        if not peer.attempts == peer.published == peer.finished == count:
            raise RuntimeError(f"Unexpected {peer.name} connection after {scenario}")
        for path in peer.paths:
            verify_clip(path, 1280, 1)


def run(plugin, scenario):
    if {name for _, name in socket.if_nameindex()} != {"lo"} or os.getenv("OMS_ISOLATED") != "1":
        raise RuntimeError("Run via tests/obs/run.sh keychain")
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-keychain-")))
        module, profile = stage(home, plugin)
        if scenario == "profile":
            alternate = profile.with_name("ZAlternate")
            alternate.mkdir()
            config = (profile / "basic.ini").read_text().replace("Name=Synthetic", "Name=ZAlternate")
            (alternate / "basic.ini").write_text(config)
        helper = module / "obs-multistream-settings"
        shutil.copy(Path(__file__).with_name("companion.py"), helper)
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        daemon = private_store(stack, home)
        if daemon is None or daemon.poll() is not None or get_keyring_owner()[1] != daemon.pid:
            raise RuntimeError("The disposable keyring PID was not verified")
        retry = stack.enter_context(Peer(home, "retry"))
        healthy = stack.enter_context(Peer(home, "healthy"))
        items = targets(["rtmp", "rtmp"])
        items[0]["endpoint"], items[1]["endpoint"] = retry.server, healthy.server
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
        marker = "omsprobe" + secrets.token_hex(12)
        key_dialog(client, items[0], marker)
        client.enter_key(items[1])
        exercise(client, daemon, items, retry, healthy, scenario)
        if scenario == "profile":
            marker_file = ".obs-multistream-id"
            if (profile / marker_file).read_bytes() == (alternate / marker_file).read_bytes():
                raise RuntimeError("New profile unexpectedly retained the old identity")
        with log.open("rb") as lines:
            lifecycle = EncoderLog(lines)
            lifecycle.check(1, outputs=retry.published + healthy.published)
        for path in [
            log,
            module / "reports",
            home / "previous-reports",
            *(home / ".config").rglob("*.json"),
            *(home / ".config").rglob("*.ini"),
        ]:
            if path.is_file() and marker.encode() in path.read_bytes():
                raise RuntimeError("The test credential reached a log, IPC or configuration")
        emit(
            "passed",
            scenario=scenario,
            retry_publications=retry.published,
            healthy_publications=healthy.published,
            verified_clips=len(retry.paths) + len(healthy.paths),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path)
    parser.add_argument("--scenario", choices=("lock", "profile", "exit"), required=True)
    arguments = parser.parse_args()
    run(arguments.plugin.resolve(strict=True), arguments.scenario)
