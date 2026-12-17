"""Exercise the synchronous publisher against FFmpeg and a private test CA on Linux."""

import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "obs"))
from rtmps import HOST, RTMPSRelay, TestCA  # noqa: E402


def binary():
    result = subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            "obs-multistream-rtmp",
            "--test",
            "rtmp_media",
            "--no-run",
            "--message-format=json",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    for row in result.stdout.splitlines():
        record = json.loads(row)
        if record.get("target", {}).get("name") == "rtmp_media" and record.get("executable"):
            return [record["executable"], "--ignored", "--exact", "rtmp_synthetic_media"]
    raise RuntimeError("Media test executable missing")


def generate(path):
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
            "sine=frequency=1000:sample_rate=48000",
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "2",
            "-g",
            "30",
            "-b:v",
            "256k",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
            "-f",
            "flv",
            str(path),
        ],
        check=True,
        timeout=20,
    )


def verify(path):
    result = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=codec_name,nb_read_packets",
            "-of",
            "json",
            str(path),
        ],
        timeout=10,
    )
    counts = {s["codec_name"]: int(s["nb_read_packets"]) for s in json.loads(result)["streams"]}
    if counts.get("h264") != 60 or counts.get("aac", 0) < 90:
        raise AssertionError(f"Missing output frames: {counts}")
    subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-i",
            str(path),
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
    return counts


def plain(client, home, env):
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        port = sock.getsockname()[1]
    endpoint = f"rtmp://{HOST}:{port}/live"
    output = home / "received.flv"
    with subprocess.Popen(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-listen",
            "1",
            "-i",
            endpoint + "/test",
            "-c",
            "copy",
            "-f",
            "flv",
            str(output),
        ],
        stderr=subprocess.PIPE,
    ) as receiver:
        try:
            # A probe connection would consume FFmpeg's one permitted client.
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline and receiver.poll() is None:
                if any(
                    line.split()[1].endswith(f":{port:04X}") and line.split()[3] == "0A"
                    for line in Path("/proc/net/tcp").read_text().splitlines()[1:]
                ):
                    break
                time.sleep(0.02)
            else:
                raise RuntimeError("FFmpeg did not listen")
            subprocess.run(
                client,
                env=dict(env, TEST_RTMP_URL=endpoint, TEST_RTMP_CASE="ok"),
                check=True,
                timeout=20,
            )
            if receiver.wait(timeout=8):
                raise RuntimeError("FFmpeg failed")
        finally:
            if receiver.poll() is None:
                receiver.kill()
    print("Plain RTMP", verify(output), flush=True)


def tls(client, home, env, ca, case):
    mismatch = case in ("mismatch", "dns")
    hold = case == "cancel"
    marker = home / "cancel"
    wrapped = ca.wrap(client, home) if case != "untrusted" else client
    with RTMPSRelay(ca, home / f"{case}.flv", mismatch=mismatch, hold=hold) as relay:
        local = dict(
            env,
            TEST_RTMP_URL=relay.server,
            TEST_RTMP_CASE="security" if case in ("untrusted", "mismatch") else case,
            TEST_RTMP_CANCEL_FILE=str(marker),
        )
        with subprocess.Popen(wrapped, env=local) as publisher:
            try:
                if not relay.hello.wait(5):
                    raise RuntimeError("No TLS ClientHello received")
                if hold:
                    marker.touch()
                    # Releasing the ServerHello is deliberately contingent on client teardown.
                    if publisher.wait(timeout=2) != 0:
                        raise RuntimeError("Cancellation failed")
                    relay.release()
                if publisher.wait(timeout=20) != 0 or not relay.closed.wait(5):
                    raise RuntimeError("Unexpected publisher result")
                if case in ("ok", "dns"):
                    relay.finish()
                    print("RTMPS", verify(relay.output), flush=True)
                elif relay.publish_requested or relay.published or relay.received or relay.accepted:
                    raise RuntimeError("Unsafe TLS failure or publish after cancellation")
                if relay.plaintext or relay.attempts != 1:
                    raise RuntimeError("Unexpected fallback or extra connection")
                print(
                    f"{case}: attempts={relay.attempts}, publish={relay.publish_requested}, plaintext={relay.plaintext}",
                    flush=True,
                )
            finally:
                relay.release()
                if publisher.poll() is None:
                    publisher.kill()


def main():
    client = binary()
    with tempfile.TemporaryDirectory(prefix="obs-rtmp-") as tmp:
        home = Path(tmp)
        media = home / "source.flv"
        generate(media)
        ca = TestCA(home / "certificates")
        env = dict(os.environ, TEST_RTMP_FLV=str(media))
        for key in ("SSL_CERT_FILE", "SSL_CERT_DIR", "SSLKEYLOGFILE", "FFREPORT"):
            env.pop(key, None)
        plain(client, home, env)
        for case in ("ok", "dns", "untrusted", "mismatch", "bad-host", "cancel"):
            tls(client, home, env, ca, case)


if __name__ == "__main__":
    main()
