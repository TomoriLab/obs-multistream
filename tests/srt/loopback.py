"""Exercise plain and encrypted caller modes against the independent FFmpeg/libsrt receiver."""

import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]


def test_command():
    raw = subprocess.check_output(
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            "obs-multistream-srt",
            "--test",
            "caller",
            "--no-run",
            "--message-format=json",
        ],
        cwd=ROOT,
        text=True,
    )
    for line in raw.splitlines():
        msg = json.loads(line)
        if msg.get("executable") and msg.get("target", {}).get("name") == "caller":
            return [msg["executable"], "--ignored", "--exact", "synthetic_transport_stream"]
    raise RuntimeError("missing caller test")


def receive(client, directory, fixture, mode):
    with socket.socket(type=socket.SOCK_DGRAM) as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    endpoint = f"srt://127.0.0.1:{port}?mode=listener&latency=120000&enforced_encryption=1"
    if mode in ("secure", "wrong"):
        endpoint += "&passphrase=" + (
            "different-passphrase" if mode == "wrong" else "synthetic-passphrase"
        )
    output = directory / f"{mode}.ts"
    with subprocess.Popen(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-i",
            endpoint,
            "-map",
            "0:v",
            "-map",
            "0:a",
            "-c",
            "copy",
            "-f",
            "mpegts",
            str(output),
        ],
        stderr=subprocess.DEVNULL,
    ) as rx:
        try:
            deadline = time.monotonic() + 6
            while time.monotonic() < deadline and rx.poll() is None:
                if any(
                    line.split()[1].endswith(f":{port:04X}")
                    for line in Path("/proc/net/udp").read_text().splitlines()[1:]
                ):
                    break
                time.sleep(0.02)
            else:
                raise RuntimeError("FFmpeg did not bind the SRT listener")
            subprocess.run(
                client,
                check=True,
                timeout=15,
                env=dict(
                    os.environ, OMS_SRT_MEDIA=str(fixture), OMS_SRT_MODE=mode, OMS_SRT_PORT=str(port)
                ),
            )
            if mode in ("wrong", "downgrade"):
                assert not output.exists() or output.stat().st_size == 0
                print(mode, "rejected", flush=True)
                return
            rx.wait(timeout=8)
        finally:
            if rx.poll() is None:
                rx.kill()
    data = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=codec_name,nb_read_packets",
            "-of",
            "json",
            str(output),
        ],
        timeout=8,
    )
    counts = {item["codec_name"]: int(item["nb_read_packets"]) for item in json.loads(data)["streams"]}
    print(mode, counts, flush=True)
    assert counts["h264"] == 60 and counts["aac"] >= 90
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-i",
            str(output),
            "-map",
            "0:v",
            "-map",
            "0:a",
            "-f",
            "null",
            "-",
        ],
        check=True,
        timeout=15,
    )


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "fixture.ts"
        subprocess.run(
            [
                "ffmpeg",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-preset",
                "ultrafast",
                "-g",
                "30",
                "-c:a",
                "aac",
                "-b:a",
                "96k",
                "-f",
                "mpegts",
                str(source),
            ],
            check=True,
            timeout=20,
        )
        command = test_command()
        for case in ("plain", "secure", "wrong", "downgrade"):
            receive(command, root, source, case)
