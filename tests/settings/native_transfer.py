"""Opt-in Linux test for native GPUI pickers on an isolated Xvfb and D-Bus session.

Run with /usr/bin/python3 tests/settings/native_transfer.py <settings binary>.
Needs Xvfb, xauth, xdotool, dbus-run-session, python3-dbus, python3-gi and a Vulkan backend.
"""

import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time


def send(child, snapshot):
    frame = {"version": 1, "payload": {"status": snapshot}}
    child.stdin.write((json.dumps(frame) + "\n").encode())
    child.stdin.flush()


def fixture():
    return dict(
        schema_version=1,
        revision=3,
        presets=[],
        targets=[
            dict(
                id="original",
                name="방송",
                protocol="rtmps",
                endpoint="rtmps://studio.example.net/live",
                control="linked",
                auto_start=True,
                platform="custom",
                encoding=dict(
                    encoder="auto",
                    device=None,
                    width=1920,
                    height=1080,
                    video_kbps=6000,
                    audio_kbps=160,
                    track=1,
                    keyframe_sec=2,
                    b_frames=2,
                    fps_divisor=1,
                ),
                preset_id=None,
                retry_limit=5,
                allow_plaintext=False,
                srt_encrypted=True,
                srt_latency_ms=120,
                srt_connect_timeout_ms=3000,
            )
        ],
    )


def exercise(binary, root):
    import dbus
    import dbus.service
    from dbus.mainloop.glib import DBusGMainLoop
    from gi.repository import GLib

    DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    chooser = "org.freedesktop.portal.FileChooser"
    service = dbus.service.BusName("org.freedesktop.portal.Desktop", bus=bus, do_not_queue=True)
    portal = "/org/freedesktop/portal/desktop"
    requests = []
    path = root / "설정.json"

    class Request(dbus.service.Object):
        @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
        def Response(self, result, fields):
            pass

    class Picker(dbus.service.Object):
        def opened(self, method, options, sender):
            owner = sender.lstrip(":").replace(".", "_")
            address = f"{portal}/request/{owner}/{options['handle_token']}"
            requests.append((method, Request(bus, address)))
            return address

        @dbus.service.method(
            chooser, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender"
        )
        def OpenFile(self, parent, title, options, sender):
            return self.opened("open", options, sender)

        @dbus.service.method(
            chooser, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender"
        )
        def SaveFile(self, parent, title, options, sender):
            return self.opened("save", options, sender)

        @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
        def Get(self, interface, name):
            return dbus.UInt32(4)

    picker = Picker(service, portal)
    loop = GLib.MainContext.default()

    def wait(seconds=0.25, ready=lambda: False):
        until = time.monotonic() + seconds
        while time.monotonic() < until and not ready():
            while loop.pending():
                loop.iteration(False)
            time.sleep(0.01)

    def xdo(*args):
        result = subprocess.check_output(["xdotool", *args], timeout=8, text=True).strip()
        wait()
        return result

    def answer(expected, cancel=False):
        wait(3, lambda: bool(requests))
        assert len(requests) == 1, f"Expected exactly one native {expected} dialog"
        method, request = requests.pop()
        assert method == expected
        if cancel:
            request.Response(1, dbus.Dictionary({}, signature="sv"))
        else:
            request.Response(0, {"uris": dbus.Array([path.as_uri()], signature="s")})
        wait(0.4)

    child = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    try:
        snapshot = dict(
            epoch=2,
            serial=7,
            main_live=True,
            delayed=False,
            encoders=["nvenc"],
            rows=[
                dict(
                    id="original",
                    state="live",
                    detail="",
                    kbps=6000,
                    drops=0,
                    has_key=True,
                    pending=False,
                )
            ],
            config=fixture(),
        )
        send(child, snapshot)
        window = xdo("search", "--sync", "--onlyvisible", "--name", "^OBS Multistream")
        xdo("windowsize", window, "1016", "736")
        xdo("windowfocus", window)

        def click(x, y):
            xdo("mousemove", "--window", window, str(x), str(y), "click", "1")

        def no_ipc():
            assert not select.select([child.stdout], [], [], 0.2)[0], "Unexpected host command"

        click(166, 620)
        assert not requests, "Export needs an explicit review first"
        click(930, 695)
        wait(3, lambda: bool(requests))
        # A stale save panel must never publish the previous profile.
        snapshot["epoch"] += 1
        send(child, snapshot)
        wait()
        answer("save")
        no_ipc()
        assert not path.exists()
        click(166, 620)
        click(930, 695)
        answer("save")
        wait(2, path.exists)
        content = json.loads(path.read_bytes())
        target = content["targets"][0]
        for field in ("allow_plaintext", "auto_start", "id", "credential", "preset_id"):
            assert field not in target
        assert target["name"] == "방송"
        assert target["endpoint"] == "rtmps://studio.example.net/live"
        no_ipc()

        # Even an approved native picker cannot bypass the no-overwrite policy.
        portable = path.read_bytes()
        path.write_text("keep", encoding="utf-8")
        click(166, 620)
        click(930, 695)
        answer("save")
        assert path.read_bytes() == b"keep"
        path.write_bytes(portable)
        click(61, 620)
        answer("open", cancel=True)
        no_ipc()
        click(61, 620)
        answer("open")
        xdo("key", "ctrl+s")
        no_ipc()
        xdo("key", "Escape")
        click(61, 620)
        answer("open")
        # Emergency stop while reviewing invalidates the pending import.
        snapshot["serial"] += 1
        send(child, snapshot)
        wait()
        click(930, 695)
        xdo("key", "ctrl+s")
        no_ipc()
        click(61, 620)
        answer("open")
        click(930, 695)
        no_ipc()
        xdo("key", "ctrl+s")
        assert select.select([child.stdout], [], [], 3)[0], "Explicit save should issue a command"
        command = json.loads(child.stdout.readline())["payload"]
        assert (command["epoch"], command["revision"], command["serial"], command["id"]) == (3, 3, 8, 1)
        merged = command["request"]["save"]
        original, copy = merged["targets"]
        assert original == fixture()["targets"][0]
        assert copy["id"] != original["id"] and copy["name"] == "방송 (2)"
        assert not copy["auto_start"] and not copy["allow_plaintext"]
        no_ipc()
        child.stdin.close()
        assert child.wait(timeout=5) == 0
    finally:
        child.kill()
        child.wait()
        picker.remove_from_connection()


def main():
    binary = str(Path(sys.argv[1]).resolve(strict=True))
    if len(sys.argv) == 2:
        with tempfile.TemporaryDirectory(prefix="settings-picker-") as temp:
            env = dict(os.environ)
            for key in [
                "DISPLAY",
                "WAYLAND_DISPLAY",
                "WAYLAND_SOCKET",
                "XAUTHORITY",
                "DBUS_SESSION_BUS_ADDRESS",
                "DBUS_STARTER_ADDRESS",
                "GPUI_HEADLESS",
            ]:
                env.pop(key, None)
            env.update(
                HOME=temp,
                XDG_RUNTIME_DIR=temp,
                XDG_CACHE_HOME=temp + "/cache",
                XDG_CONFIG_HOME=temp + "/config",
                XDG_SESSION_TYPE="x11",
            )
            subprocess.run(
                [
                    "xvfb-run",
                    "-a",
                    "-s",
                    "-screen 0 1366x850x24 -nolisten tcp",
                    "dbus-run-session",
                    "--",
                    sys.executable,
                    __file__,
                    binary,
                    temp,
                ],
                check=True,
                timeout=45,
                env=env,
            )
    else:
        root = Path(sys.argv[2])
        if (
            os.environ.get("HOME") != str(root)
            or "xvfb-run" not in os.environ.get("XAUTHORITY", "")
            or not os.environ.get("DBUS_SESSION_BUS_ADDRESS")
        ):
            raise RuntimeError("A private display and session bus are required")
        exercise(binary, root)


if __name__ == "__main__":
    main()
