"""Validate real start/stop reuse and vault persistence with generated loopback media only."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

from load import stage, environment
from loopback import Session, fixture, targets, wait_for, xdo


def finish_process(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


def private_store(stack, home):
    # The launcher provisions a private dbus and an empty HOME. Never fall back to a login bus.
    daemon = home / "private-keyring"
    daemon.mkdir(mode=0o700)
    keyring = subprocess.Popen(
        ["gnome-keyring-daemon", "--foreground", "--unlock", "--components=secrets", "-C", str(daemon)],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=environment(home),
    )
    stack.callback(finish_process, keyring)
    keyring.stdin.write(secrets.token_hex(16).encode() + b"\n")
    keyring.stdin.close()
    subprocess.run(
        ["gdbus", "wait", "--session", "--timeout", "10", "org.freedesktop.secrets"], check=True
    )
    assert keyring.poll() is None
    return keyring


def key_dialog(client, target, sentinel):
    # Wait for an actual new key version; a previous key can keep has_key true during rotation.
    def version():
        for path in client.home.glob(
            ".config/obs-studio/plugin_config/obs-multistream/profiles/*.json"
        ):
            doc = json.loads(path.read_text())
            return doc["active"].get(target["id"], {}).get("version", 0)
        return 0

    before = version()
    client.command({"credential": target["id"]})

    def prompt():
        return xdo(
            "search",
            "--onlyvisible",
            "--all",
            "--pid",
            str(client.process.pid),
            "--name",
            "Stream credentials",
            check=False,
        )

    wid = wait_for(prompt, "credentials not shown", 5)
    xdo("windowfocus", wid)
    # This is a disposable synthetic test marker, never a user's key.
    xdo("type", "--delay", "6", sentinel)
    # A stored key locks the persistent option. Qt skips the disabled checkbox in focus order.
    xdo("key", *(["Tab"] * (2 if before else 3)), "space")
    wait_for(
        lambda: client.poll()["rows"][0]["has_key"] and version() > before,
        "OS keychain entry missing",
        8,
    )


def state(obs):
    proc = Path("/proc") / str(obs.pid)
    entries = (proc / "status").read_text().splitlines()
    rss = int(next(s for s in entries if s.startswith("VmRSS:")).split()[1])
    return len(list((proc / "fd").iterdir())), rss


def run(plugin, count):
    if [name for _, name in socket.if_nameindex()] != ["lo"] or os.environ.get("OMS_ISOLATED") != "1":
        raise RuntimeError("Use the isolated test launcher")
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oms-cycles-")))
        module, _ = stage(home, plugin)
        helper = module / "obs-multistream-settings"
        helper.write_bytes(Path(__file__).with_name("companion.py").read_bytes())
        helper.chmod(0o700)
        (module / "commands").mkdir()
        fixture(home)
        private_store(stack, home)
        log = home / "run.log"
        output = stack.enter_context(log.open("w"))
        process = subprocess.Popen(
            ["obs", "--multi", "--disable-updater", "--disable-missing-files-check", "--verbose"],
            env=environment(home),
            stdout=output,
            stderr=subprocess.STDOUT,
        )
        stack.callback(finish_process, process)
        client = Session(home, module, process)
        client.open_settings()
        items = targets(["rtmp", "srt"])
        client.save(items)
        marker = "omsprobe" + secrets.token_hex(8)
        key_dialog(client, items[0], marker)
        first = None
        times = []
        for iteration in range(count):
            with ExitStack() as receivers:
                outputs = []
                for item in items:
                    output_file = home / (item["id"] + ".mkv")
                    url = item["endpoint"]
                    args = (
                        ["-listen", "1", "-i", url + "/test"]
                        if item["protocol"] == "rtmp"
                        else ["-i", url + "?mode=listener&latency=120000"]
                    )
                    sink = subprocess.Popen(
                        [
                            "ffmpeg",
                            "-nostdin",
                            "-v",
                            "error",
                            "-y",
                            "-analyzeduration",
                            "100000",
                            "-probesize",
                            "32768",
                            *args,
                            "-map",
                            "0:v:0",
                            "-map",
                            "0:a:0",
                            "-c",
                            "copy",
                            str(output_file),
                        ],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                    receivers.callback(finish_process, sink)
                    outputs.append((sink, output_file))
                time.sleep(0.25)
                client.command({"start": [t["id"] for t in items]})
                client.wait_live(2)
                time.sleep(0.55)
                serial = client.last["serial"]
                xdo(
                    "windowfocus",
                    client.window,
                    "key",
                    "alt+t",
                    "sleep",
                    "0.25",
                    "key",
                    "Up",
                    "sleep",
                    "0.1",
                )
                before = time.monotonic()
                xdo("key", "Return")
                wait_for(
                    lambda: client.poll()["serial"] > serial
                    and all(r["state"] == "idle" for r in client.last["rows"]),
                    "failed to drain",
                )
                times.append(time.monotonic() - before)
                assert client.last["rows"][0]["has_key"]
                for sink, media in outputs:
                    sink.wait(timeout=8)
                    probe = subprocess.check_output(
                        [
                            "ffprobe",
                            "-v",
                            "error",
                            "-show_entries",
                            "stream=codec_name,nb_read_packets",
                            "-count_packets",
                            "-of",
                            "json",
                            str(media),
                        ]
                    )
                    streams = json.loads(probe)["streams"]
                    assert {t["codec_name"] for t in streams} == {"h264", "aac"}
                    assert min(int(t["nb_read_packets"]) for t in streams) >= 4
            fds, rss = state(process)
            if first is None or iteration < 4:
                first = (fds, rss)
            if (iteration + 1) % 10 == 0 or iteration == 0 or iteration == count - 1:
                print(
                    f"{iteration + 1}/{count}: fds={fds} rss={rss} KiB max_drain={max(times):.3f}s",
                    flush=True,
                )
        assert fds <= first[0] + 4
        assert max(times) < 5
        # A replacement creates a new protected entry. Forget requires an explicit dialog.
        key_dialog(client, items[0], marker + "rotated")

        def forget_window():
            return xdo(
                "search",
                "--onlyvisible",
                "--all",
                "--pid",
                str(process.pid),
                "--name",
                "Forget credentials",
                check=False,
            )

        # The destructive dialog deliberately focuses Cancel. Check its default action before
        # moving focus to the explicit removal button on the second invocation.
        for confirm in (False, True):
            client.command({"forget": items[0]["id"]})
            wid = wait_for(forget_window, "credential deletion confirmation missing", 6)
            keys = ("Tab", "space") if confirm else ("space",)
            xdo("windowfocus", wid, "key", *keys)
            wait_for(lambda: not forget_window(), "credential dialog remained open", 6)
            if not confirm:
                assert client.poll()["rows"][0]["has_key"], "Cancel deleted the credential"
        wait_for(lambda: not client.poll()["rows"][0]["has_key"], "credential not removed")
        client.command("exit")
        xdo("windowfocus", client.window, "key", "ctrl+q")
        assert process.wait(timeout=20) == 0
        data = log.read_text(errors="replace")
        assert data.count("output 'oms-output-") >= 4 * count
        for kind in ("'oms-v-", "'oms-a-", "'oms-output-"):
            creations = sum(kind in row and "created" in row for row in data.splitlines())
            releases = sum(kind in row and "destroyed" in row for row in data.splitlines())
            assert creations and releases == creations, (kind, creations, releases)
        for path in [
            log,
            module / "reports",
            *(home / ".config").rglob("*.json"),
            *(home / ".config").rglob("*.ini"),
        ]:
            assert marker.encode() not in path.read_bytes(), f"test credential escaped into {path.name}"
        print(
            "Validated credential reuse, rotation, removal, no data leakage, balanced native lifetimes.",
            flush=True,
        )


if __name__ == "__main__":
    options = argparse.ArgumentParser()
    options.add_argument("plugin", type=Path)
    options.add_argument("--count", type=int, default=100)
    args = options.parse_args()
    if args.count < 1:
        options.error("--count must be positive")
    run(args.plugin, args.count)
