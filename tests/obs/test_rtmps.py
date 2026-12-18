"""Loopback RTMPS TLS verification tests for TestCA and RTMPSRelay."""

from __future__ import annotations

import json
import os
import socket
import signal
import ssl
import time
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

from rtmps import TestCA, RTMPSRelay


def _publish_command(url: str) -> list[str]:
    """Build an FFmpeg client command publishing 2s of H.264 and AAC."""
    return [
        "ffmpeg",
        "-hide_banner",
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
        "-threads",
        "2",
        "-g",
        "30",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-tls_verify",
        "1",
        "-f",
        "flv",
        url,
    ]


def _probe_streams(media_path: Path) -> dict[str, tuple[str, int]]:
    """Return codec name and packet count per stream type via ffprobe."""
    proc = subprocess.run(
        [
            "ffprobe",
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=codec_type,codec_name,nb_read_packets",
            "-of",
            "json",
            str(media_path),
        ],
        capture_output=True,
        text=True,
        timeout=15,
        check=True,
    )
    return {
        stream["codec_type"]: (stream["codec_name"], int(stream["nb_read_packets"]))
        for stream in json.loads(proc.stdout).get("streams", [])
    }


class StopBoundaryTests(unittest.TestCase):
    def test_a_tls_reset_is_expected_only_after_explicit_stop_and_publication(self):
        relay = RTMPSRelay(Mock(), Path("unused.flv"))
        tls, upstream = Mock(), Mock()
        tls.pending.return_value = 1
        tls.recv.side_effect = BrokenPipeError(32, "peer shutdown")
        with patch("rtmps.select.select", return_value=([tls], [], [])):
            with self.assertRaises(RuntimeError):
                relay.expect_stop()
            relay.published = True
            with self.assertRaises(BrokenPipeError):
                relay._forward(tls, upstream)
            relay.expect_stop()
            relay._forward(tls, upstream)
            self.assertTrue(relay.reset_after_stop)
            # Delivery still requires a positive publish and a clean FFmpeg receiver exit.
            relay._done.set()
            relay.accepted = 1
            relay.receiver_status = 1
            with self.assertRaises(RuntimeError):
                relay.finish()

    def test_expected_publisher_shutdown_must_not_hide_a_listener_failure(self):
        relay = RTMPSRelay(Mock(), Path("unused.flv"))
        relay.published = True
        relay.expect_stop()
        tls, upstream = Mock(), Mock()
        tls.pending.return_value = 1
        tls.recv.return_value = b"video"
        upstream.sendall.side_effect = BrokenPipeError(32, "listener exited")
        with patch("rtmps.select.select", return_value=([tls], [], [])):
            with self.assertRaises(BrokenPipeError):
                relay._forward(tls, upstream)


class TestRTMPSHarness(unittest.TestCase):
    def test_local_clients_and_relays_require_tls_12_or_newer(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_dir:
            ca = TestCA(Path(tmp_dir) / "test-ca")
            client = ca.client_context()
            self.assertTrue(client.check_hostname)
            self.assertEqual(client.verify_mode, ssl.CERT_REQUIRED)
            for context in (client, ca.context(True), ca.context(False)):
                self.assertGreaterEqual(context.minimum_version, ssl.TLSVersion.TLSv1_2)

    def test_namespace_trust_and_cleanup(self) -> None:
        with tempfile.TemporaryDirectory(prefix="rtmps-isolation-") as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            roots = list((home / "test-ca").rglob("*"))
            self.assertEqual([p.name for p in roots if p.is_file()], ["ca-certificates.crt"])
            original = Path("/etc/ssl/certs/ca-certificates.crt").read_bytes()
            client = ca.wrap(["cat", "/etc/ssl/certs/ca-certificates.crt"], home)
            env = dict(
                os.environ, HTTPS_PROXY="https://example.invalid", SSLKEYLOGFILE=str(home / "log")
            )
            self.assertEqual(
                subprocess.check_output(client, env=env),
                (ca.trust_dir / "ca-certificates.crt").read_bytes(),
            )
            for name in ("HTTPS_PROXY", "SSLKEYLOGFILE"):
                probe = subprocess.run(
                    ca.wrap(["printenv", name], home), env=env, stdout=subprocess.DEVNULL
                )
                self.assertEqual(probe.returncode, 1)
            self.assertEqual(Path("/etc/ssl/certs/ca-certificates.crt").read_bytes(), original)
            with self.assertRaises(ValueError):
                ca.wrap(["true"], Path("/"))

    def test_bad_handshake_and_existing_output_are_safe(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            with RTMPSRelay(ca, home / "new.flv") as relay:
                with socket.create_connection(("127.0.0.1", relay.port), timeout=2) as client:
                    client.sendall(b"plain")
                deadline = time.monotonic() + 1
                while not relay.rejected and time.monotonic() < deadline:
                    time.sleep(0.01)
                self.assertEqual(relay.plaintext, 1)
                self.assertEqual(relay.received, 0)
            self.assertFalse(relay.output.exists())
            existing = home / "existing.flv"
            existing.write_bytes(b"keep")
            with self.assertRaises(FileExistsError):
                with RTMPSRelay(ca, existing):
                    pass
            self.assertEqual(existing.read_bytes(), b"keep")

    def test_hold_before_server_hello_and_observe_publish(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            with RTMPSRelay(ca, home / "delayed.flv", hold=True) as relay:
                command = ca.wrap(_publish_command(f"{relay.server}/test"), home)
                with subprocess.Popen(
                    command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
                ) as client:
                    try:
                        self.assertTrue(relay.hello.wait(5))
                        self.assertIsNone(client.poll())
                        self.assertEqual((relay.accepted, relay.received), (0, 0))
                        self.assertFalse(relay.publish_requested or relay.published)
                        relay.release()
                        self.assertEqual(client.wait(10), 0)
                    finally:
                        if client.poll() is None:
                            client.kill()
                self.assertTrue(relay.closed.wait(5))
                relay.finish()
                self.assertTrue(relay.publish_requested)
                self.assertTrue(relay.published)
                self.assertEqual(_probe_streams(relay.output)["video"], ("h264", 60))

    def test_cancel_before_server_hello_cannot_publish(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            with RTMPSRelay(ca, home / "cancel.flv", hold=True) as relay:
                command = ca.wrap(_publish_command(f"{relay.server}/test"), home)
                with subprocess.Popen(
                    command,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                    start_new_session=True,
                ) as client:
                    try:
                        self.assertTrue(relay.hello.wait(5))
                    finally:
                        # Stop both bubblewrap and FFmpeg before releasing the pending ServerHello.
                        # Killing only the wrapper allowed its child to finish the handshake.
                        if client.poll() is None:
                            os.killpg(client.pid, signal.SIGKILL)
                relay.release()
                self.assertTrue(relay.closed.wait(5))
                self.assertFalse(relay.publish_requested or relay.published)
                self.assertEqual((relay.accepted, relay.received), (0, 0))
                self.assertFalse(relay.output.exists())

    def test_valid_rtmps_publish_and_decode(self) -> None:
        with tempfile.TemporaryDirectory(prefix="rtmps-valid-") as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            self.assertEqual([p.name for p in ca.trust_dir.iterdir()], ["ca-certificates.crt"])
            with RTMPSRelay(ca, home / "good.flv") as relay:
                self.assertRegex(relay.server, r"^rtmps://127\.0\.0\.1:\d+/live$")
                cmd = ca.wrap(_publish_command(f"{relay.server}/test"), home)
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=30, check=False)
                self.assertEqual(proc.returncode, 0, proc.stderr)
                self.assertNotIn("PRIVATE KEY", proc.stdout + proc.stderr)
                relay.finish(timeout=15)
                self.assertGreaterEqual(relay.attempts, 1)
                self.assertEqual(relay.accepted, 1)
                self.assertEqual(relay.rejected, 0)
                self.assertEqual(relay.plaintext, 0)
                self.assertGreater(relay.received, 0)
                self.assertTrue(relay.publish_requested)
                self.assertTrue(relay.published)
                self.assertTrue(relay.output.is_file() and relay.output.stat().st_size > 0)
            streams = _probe_streams(relay.output)
            self.assertEqual(streams.get("video", ("", 0))[0], "h264")
            self.assertGreaterEqual(streams.get("video", ("", 0))[1], 30)
            self.assertEqual(streams.get("audio", ("", 0))[0], "aac")
            self.assertGreaterEqual(streams.get("audio", ("", 0))[1], 40)
            decode = subprocess.run(
                [
                    "ffmpeg",
                    "-hide_banner",
                    "-nostdin",
                    "-v",
                    "error",
                    "-i",
                    str(relay.output),
                    "-f",
                    "null",
                    "-",
                ],
                capture_output=True,
                text=True,
                timeout=15,
                check=False,
            )
            self.assertEqual(decode.returncode, 0, decode.stderr)
            self.assertEqual(decode.stderr, "")

    def test_mismatched_hostname_aborts_a_strict_tls_handshake(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            client = ca.client_context()
            with RTMPSRelay(ca, home / "rejected.flv", mismatch=True) as relay:
                with socket.create_connection(("127.0.0.1", relay.port), timeout=3) as connection:
                    with self.assertRaises(ssl.SSLCertVerificationError):
                        client.wrap_socket(connection, server_hostname="127.0.0.1")
                self.assertTrue(relay.closed.wait(3))
            self.assertEqual((relay.rejected, relay.accepted, relay.received), (1, 0, 0))
            self.assertFalse(relay.publish_requested or relay.plaintext)

    def test_mismatched_cert_rejected_without_downgrade(self) -> None:
        with tempfile.TemporaryDirectory(prefix="rtmps-mismatch-") as tmp_dir:
            home = Path(tmp_dir)
            ca = TestCA(home / "test-ca")
            with (
                RTMPSRelay(ca, home / "good.flv") as good_relay,
                RTMPSRelay(ca, home / "bad.flv", mismatch=True) as bad_relay,
            ):
                self.assertNotEqual(good_relay.server, bad_relay.server)
                cmd = ca.wrap(_publish_command(f"{bad_relay.server}/test"), home)
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=30, check=False)
                self.assertNotEqual(proc.returncode, 0)
                self.assertNotIn("PRIVATE KEY", proc.stdout + proc.stderr)
            # Join both listeners before inspecting the TLS alert and downgrade counters.
            self.assertGreaterEqual(bad_relay.attempts, 1)
            if bad_relay.accepted:
                # FFmpeg with GnuTLS can verify the hostname after completing TLS.
                # Require its certificate diagnostic and zero bytes of RTMP in this case.
                version = subprocess.check_output(["ffmpeg", "-version"], text=True, timeout=5)
                self.assertIn("--enable-gnutls", version)
                self.assertIn("certificate", proc.stderr.lower())
                self.assertEqual(bad_relay.accepted, 1)
            else:
                self.assertEqual(bad_relay.rejected, 1)
            self.assertEqual(bad_relay.attempts, 1)
            self.assertEqual(bad_relay.plaintext, 0)
            self.assertEqual(bad_relay.received, 0)
            self.assertFalse(bad_relay.publish_requested or bad_relay.published)
            self.assertEqual(good_relay.attempts, 0)
            self.assertTrue(not bad_relay.output.exists() or bad_relay.output.stat().st_size == 0)


if __name__ == "__main__":
    unittest.main()
