"""Opt-in Linux test for native GPUI pickers on an isolated Xvfb and D-Bus session.

Run with /usr/bin/python3 tests/settings/native_transfer.py <settings binary>.
Needs Xvfb, xauth, xdotool, ImageMagick, Pillow, dbus-run-session, python3-dbus, python3-gi
and a Vulkan backend.
"""

import json
from io import BytesIO
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

from PIL import Image

WINDOW_SIZE = (1016, 736)
MAX_FRAME_BYTES = 128 * 1024


def read_command(stream, timeout=3):
    # Use the descriptor throughout. A buffered readline can hide a second command
    # from select, and one readable byte does not guarantee a complete frame.
    frame = bytearray()
    deadline = time.monotonic() + timeout
    while b"\n" not in frame:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([stream], [], [], remaining)[0]:
            raise AssertionError("Timed out waiting for a complete save command")
        chunk = os.read(stream.fileno(), 16384)
        if not chunk or len(frame) + len(chunk) > MAX_FRAME_BYTES:
            raise AssertionError("Truncated or oversized host command")
        frame.extend(chunk)
    if frame.find(b"\n") != len(frame) - 1:
        raise AssertionError("Received extra host command data")
    message = json.loads(frame)
    assert message["version"] == 1
    return message["payload"]


def rendered_view(image):
    """Recognize the controls at the fixed size used for the synthetic input."""
    if image.size != WINDOW_SIZE:
        return None
    # The OBS Live dot appears only on the editor. A filled primary button appears
    # on a review or a dirty editor. Use color differences that cover both themes.
    live = any(
        green - red > 40 and green - blue > 10
        for _, (red, green, blue) in image.crop((10, 700, 42, 728)).getcolors(1024)
    )
    button = image.crop((902, 682, 982, 716))
    primary = (
        sum(
            count
            for count, (red, green, blue) in button.getcolors(4096)
            if blue - red > 65 and blue - green > 25
        )
        > 700
    )
    if live:
        return "edited" if primary else "editor"
    if primary:
        return "review"
    # The pending screen has a Cancel button. A blank X11 surface has no label.
    low, high = button.convert("L").getextrema()
    return "picker" if high - low > 60 else None


def dialog_ready(requests, expected):
    methods = [method for method, _ in requests]
    if not methods:
        return expected is None
    if methods != [expected]:
        raise AssertionError(f"Expected {expected or 'no'} dialog, received {methods}")
    return True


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

    def xdo(*args):
        return subprocess.check_output(["xdotool", *args], timeout=8, text=True).strip()

    def pump():
        while loop.pending():
            loop.iteration(False)

    def wait_view(expected, dialog=None):
        # Mapping a window and receiving an IPC write do not imply GPUI has painted
        # the new controls. Pump the private portal while waiting, without replaying input.
        deadline = time.monotonic() + 8
        observed = None
        while time.monotonic() < deadline:
            if child.poll() is not None:
                raise RuntimeError(f"Settings exited before {expected} (status {child.returncode})")
            pump()
            if dialog_ready(requests, dialog):
                # Eight-bit channels avoid Pillow's software conversion of 16-bit PPM frames.
                frame = subprocess.check_output(
                    ["import", "-window", window, "-depth", "8", "PPM:-"], timeout=4
                )
                with Image.open(BytesIO(frame)) as image:
                    observed = rendered_view(image.convert("RGB"))
                pump()
                if observed == expected and dialog_ready(requests, dialog):
                    return
            time.sleep(0.04)
        methods = [method for method, _ in requests]
        raise AssertionError(f"Expected {expected} with {dialog}, saw {observed} with {methods}")

    def answer(expected, destination):
        pump()
        if not dialog_ready(requests, expected):
            raise AssertionError(f"Missing native {expected} dialog")
        _, request = requests.pop()
        if destination is None:
            request.Response(1, dbus.Dictionary({}, signature="sv"))
        else:
            request.Response(0, {"uris": dbus.Array([destination.as_uri()], signature="s")})
        bus.flush()
        request.remove_from_connection()
        pump()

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
        window = xdo(
            "search", "--sync", "--onlyvisible", "--pid", str(child.pid), "--name", "^OBS Multistream"
        )
        xdo("windowsize", window, *map(str, WINDOW_SIZE))
        xdo("windowfocus", window)

        def click(x, y):
            xdo("mousemove", "--window", window, str(x), str(y), "click", "1")

        def no_ipc():
            assert not select.select([child.stdout], [], [], 0.2)[0], "Unexpected host command"

        def export_dialog():
            wait_view("editor")
            click(166, 620)
            wait_view("review")
            click(930, 695)
            wait_view("picker", "save")

        def open_dialog():
            wait_view("editor")
            click(61, 620)
            wait_view("picker", "open")

        # A stale save panel must never publish the previous profile.
        stale = root / "previous-profile.json"
        export_dialog()
        snapshot["epoch"] += 1
        send(child, snapshot)
        wait_view("editor", "save")
        answer("save", stale)
        no_ipc()
        assert not stale.exists()
        export_dialog()
        answer("save", path)
        wait_view("editor")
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
        export_dialog()
        answer("save", path)
        wait_view("editor")
        assert path.read_bytes() == b"keep"
        path.write_bytes(portable)
        open_dialog()
        answer("open", None)
        wait_view("editor")
        no_ipc()
        open_dialog()
        answer("open", path)
        wait_view("review")
        xdo("key", "ctrl+s")
        no_ipc()
        xdo("key", "Escape")
        open_dialog()
        answer("open", path)
        wait_view("review")
        # Emergency stop while reviewing invalidates the pending import.
        snapshot["serial"] += 1
        send(child, snapshot)
        wait_view("editor")
        click(930, 695)
        xdo("key", "ctrl+s")
        no_ipc()
        open_dialog()
        answer("open", path)
        wait_view("review")
        click(930, 695)
        wait_view("edited")
        no_ipc()
        xdo("key", "ctrl+s")
        command = read_command(child.stdout)
        assert (command["epoch"], command["revision"], command["serial"], command["id"]) == (3, 3, 8, 1)
        merged = command["request"]["save"]
        original, copy = merged["targets"]
        assert original == fixture()["targets"][0]
        assert copy["id"] != original["id"] and copy["name"] == "방송 (2)"
        assert not copy["auto_start"] and not copy["allow_plaintext"]
        no_ipc()
        child.stdin.close()
        assert child.wait(timeout=5) == 0
        pump()
        assert not requests and not stale.exists()
    finally:
        child.kill()
        child.wait(timeout=5)
        picker.remove_from_connection()


def main():
    if not __debug__:
        raise RuntimeError("The file dialog test requires Python assertions")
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
                timeout=75,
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
