"""Capture the real GPUI demo on a private display. Only generated demo data is used."""

import argparse
from io import BytesIO
import os
from pathlib import Path
import socket
from statistics import median
import subprocess
import time
from PIL import Image


def xdo(*args, check=True):
    return subprocess.run(
        ["xdotool", *map(str, args)], capture_output=True, check=check, text=True, timeout=5
    ).stdout.strip()


def check_window(pid, until):
    while time.monotonic() < until:
        windows = xdo(
            "search", "--all", "--pid", pid, "--onlyvisible", "--name", "OBS Multistream", check=False
        )
        if windows:
            return windows.splitlines()[0]
        time.sleep(0.1)
    raise RuntimeError("GPUI window did not open")


def run(binary, folder, locale, width, height, inspect):
    if os.getenv("OMS_ISOLATED") != "1" or "xvfb-run" not in os.environ.get("XAUTHORITY", ""):
        raise RuntimeError("Run via tests/obs/run.sh appearance")
    if {s for _, s in socket.if_nameindex()} != {"lo"}:
        raise RuntimeError("An isolated network is required")
    folder.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, OBS_MULTISTREAM_LOCALE=locale)
    with subprocess.Popen([str(binary.resolve(strict=True)), "--demo"], env=env) as child:
        try:
            window = check_window(child.pid, time.monotonic() + 12)
            xdo("windowfocus", window)
            xdo("windowmove", window, 10, 10)
            xdo("windowsize", window, width, height)
            xdo("mousemove", 0, 0)
            time.sleep(0.75)

            def shot(label):
                time.sleep(0.33)
                raw = subprocess.check_output(["import", "-window", window, "PNG:-"], timeout=8)
                (folder / f"{locale}-{label}.png").write_bytes(raw)
                image = Image.open(BytesIO(raw)).convert("RGB")
                if image.size != (width, height):
                    raise ValueError(image.size)
                values = [
                    sum(image.getpixel((x, y))) / 3
                    for x in range(10, width - 10, 21)
                    for y in range(8, height - 8, 19)
                ]
                return median(values)

            def key(stroke):
                xdo("key", "--clearmodifiers", stroke)

            light = shot("recommend")
            key("ctrl+1")
            shot("connection")
            key("ctrl+2")
            shot("encoding")
            key("ctrl+4")
            shot("review")
            key("ctrl+3")
            key("ctrl+shift+l")
            dark = shot("alternate")
            print(f"{locale} median intensity {light:.1f} → {dark:.1f}", flush=True)
            key("ctrl+1")
            shot("alternate-connection")
            if inspect and abs(light - dark) < 115:
                raise AssertionError("Appearance control must switch all visible GPUI surfaces")
            key("ctrl+shift+l")
            key("ctrl+n")
            added = shot("new")
            key("ctrl+w")
            prompt = shot("prompt")
            if inspect and prompt > added - 23:
                raise AssertionError(
                    "A confirmation must isolate destructive actions from the editable page"
                )
            key("Escape")
            key("ctrl+w")
            key("Tab")
            key("Return")
            assert child.wait(timeout=8) == 0
        finally:
            if child.poll() is None:
                child.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("folder", type=Path)
    parser.add_argument("locale", choices=("ko", "en", "jp"), nargs="?", default="ko")
    parser.add_argument("--width", type=int, default=1100)
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument("--capture-only", action="store_true")
    args = parser.parse_args()
    run(args.binary, args.folder, args.locale, args.width, args.height, not args.capture_only)
