"""Bounded progress parsing, active segment selection and resource drift tests."""

import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

from endurance import MonitoredSession, validate_snapshot, sealed_segment
from endurance_metrics import ProcessSample, Progress, ResourceWindows, cpu_percent, sample_process


class EnduranceTest(unittest.TestCase):
    def test_incremental_boundaries_and_preroll_skip(self) -> None:
        progress = Progress()
        # Negative preroll timestamps must not advance state or report counts.
        progress.feed(b"frame=0\nout_time_us=-500000\nprogress=continue\n", now=1.0)
        self.assertEqual(progress.frame, 0)
        self.assertEqual(progress.media_us, 0)
        self.assertEqual(progress.reports, 0)

        # Split keys, values, and newlines across arbitrary chunk boundaries.
        chunks = [
            (b"fra", 1.2),
            (b"me=30\nout_time_", 1.5),
            (b"us=1000000\npro", 1.8),
            (b"gress=continue\n", 2.0),
        ]
        for chunk, timestamp in chunks:
            progress.feed(chunk, now=timestamp)

        self.assertEqual(progress.frame, 30)
        self.assertEqual(progress.media_us, 1_000_000)
        self.assertEqual(progress.updated, 2.0)
        self.assertEqual(progress.reports, 1)

        progress.feed(b"frame=60\nout_time_us=2000000\nprogress=end\n", now=3.0)
        self.assertEqual(progress.frame, 60)
        self.assertEqual(progress.media_us, 2_000_000)
        self.assertEqual(progress.updated, 3.0)
        self.assertEqual(progress.reports, 2)

    def test_stale_timeout_with_repeated_progress_lines(self) -> None:
        progress = Progress()
        sample = b"frame=30\nout_time_us=1000000\nprogress=continue\n"
        progress.feed(sample, now=10.0)
        progress.check(now=15.0, timeout=10.0)

        # Repeating unchanged frame and timestamp must not refresh liveness.
        progress.feed(sample, now=18.0)
        progress.feed(sample, now=21.0)
        with self.assertRaises(RuntimeError):
            progress.check(now=21.0, timeout=10.0)

    def test_nonmonotonic_media_timestamp_raises(self) -> None:
        progress = Progress()
        progress.feed(b"frame=30\nout_time_us=1000000\nprogress=continue\n", now=1.0)
        with self.assertRaises(RuntimeError):
            progress.feed(b"frame=60\nout_time_us=999999\nprogress=continue\n", now=2.0)

    def test_nonmonotonic_frame_raises(self) -> None:
        progress = Progress()
        progress.feed(b"frame=30\nout_time_us=1000000\nprogress=continue\n", now=1.0)
        with self.assertRaises(RuntimeError):
            progress.feed(b"frame=29\nout_time_us=2000000\nprogress=continue\n", now=2.0)

    def test_overlong_line_raises_across_chunks(self) -> None:
        progress = Progress()
        progress.feed(b"key=" + b"a" * 2046, now=1.0)
        with self.assertRaises(RuntimeError):
            progress.feed(b"a" * 2047, now=1.1)

    def test_cpu_percent_deterministic_calculation(self) -> None:
        previous = ProcessSample(ticks=100, rss_kib=4096, handles=12, threads=4)
        current = ProcessSample(ticks=250, rss_kib=4128, handles=12, threads=4)
        self.assertAlmostEqual(
            cpu_percent(previous, current, elapsed=1.0, clock_ticks=100),
            150.0,
            places=6,
        )
        later = ProcessSample(ticks=300, rss_kib=4128, handles=12, threads=4)
        self.assertAlmostEqual(
            cpu_percent(current, later, elapsed=2.0, clock_ticks=100),
            25.0,
            places=6,
        )


def status(**overrides):
    return (
        dict(
            epoch=1,
            serial=5,
            main_live=True,
            rows=[dict(id=f"local-{i}", state="live", kbps=3000) for i in range(3)],
        )
        | overrides
    )


class SessionTest(unittest.TestCase):
    def test_bounded_fifo_and_epoch(self):
        with tempfile.TemporaryDirectory() as tmp:
            module = Path(tmp)
            process = Mock()
            process.poll.return_value = None
            with MonitoredSession(module, module, process) as session:
                with (module / "reports").open("wb", buffering=0) as pipe:
                    for serial in range(200):
                        payload = {"status": status(serial=serial)}
                        line = json.dumps({"version": 1, "payload": payload}).encode() + b"\n"
                        pipe.write(line[:7])
                        session.poll()
                        pipe.write(line[7:])
                        session.poll()
                    self.assertEqual(session.last["serial"], 199)
                    self.assertLessEqual(len(session.events), 32)
                    self.assertEqual(session.snapshots, 200)
                    self.assertEqual((module / "reports").stat().st_size, 0)
                    self.assertTrue((module / "reports").is_fifo())

    def test_detect_unexpected_restart_and_reconnect(self):
        validate_snapshot(status(), (1, 5))
        for broken in [status(serial=6), status(epoch=9), status(main_live=False), status(rows=[])]:
            with self.assertRaises(RuntimeError):
                validate_snapshot(broken, (1, 5))
        broken = status()
        broken["rows"][1]["state"] = "retry"
        with self.assertRaises(RuntimeError):
            validate_snapshot(broken, (1, 5))

    def test_segment_wrap_uses_active_fd_instead_of_mtime(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            paths = [folder / f"sample-{i}.mkv" for i in range(4)]
            for path in paths:
                path.write_bytes(b"sample")
                os.utime(path, (10, 10))
            for active in [0, 1, 2, 3]:
                with paths[active].open("wb"):
                    self.assertEqual(sealed_segment(folder, os.getpid()), paths[active - 1])
                paths[active].write_bytes(b"sample")

    def test_proc_sample(self):
        process = sample_process(os.getpid())
        self.assertGreater(process.rss_kib, 0)
        self.assertGreater(process.handles, 0)
        self.assertGreater(process.threads, 0)


class ResourceGuardTest(unittest.TestCase):
    def test_resource_windows_skip_warmup_and_evaluate_growth(self):
        windows = ResourceWindows()
        for elapsed in range(0, 600, 30):
            windows.add(elapsed, ProcessSample(0, 100_000, 500, 100))
        for elapsed in range(600, 4200, 30):
            windows.add(elapsed, ProcessSample(0, 100, 22, 8))
        self.assertEqual(windows.delta(), dict(rss_kib=0, handles=0, threads=0))
        for elapsed in range(4200, 15_000, 30):
            windows.add(elapsed, ProcessSample(0, 100 + 32 * 1024, 22, 8))
        self.assertEqual(windows.delta()["rss_kib"], 32 * 1024)
        windows.check()
        for elapsed in range(15_000, 20_000, 30):
            windows.add(elapsed, ProcessSample(0, 101 + 32 * 1024, 22, 8))
        with self.assertRaises(RuntimeError):
            windows.check()

    def test_receiver_detects_video_stall_with_moving_audio(self):
        p = Progress()
        p.feed(b"frame=1\nout_time_us=1000\nprogress=continue\n", 0.0)
        p.feed(b"frame=1\nout_time_us=11000000\nprogress=continue\n", 11.0)
        with self.assertRaises(RuntimeError):
            p.check(11.0, 10.0)


class EncoderLogLifecycleTests(unittest.TestCase):
    def _read_log(self, lines):
        from io import BytesIO
        from endurance import EncoderLog

        payload = b"\n".join(lines) + (b"\n" if lines else b"")
        return EncoderLog(BytesIO(payload))

    def test_second_video_session_can_reuse_the_only_audio_encoder(self):
        log = self._read_log(
            [
                b"encoder 'oms-v-1' (obs_nvenc) created",
                b"encoder 'oms-a-1' (ffmpeg_aac) created",
                b"encoder 'oms-v-2' (obs_nvenc) created",
                b"encoder 'oms-v-2' (obs_nvenc) destroyed",
                b"encoder 'oms-v-1' (obs_nvenc) destroyed",
                b"encoder 'oms-a-1' (ffmpeg_aac) destroyed",
            ]
        )
        log.check(2, audio=1)
        with self.assertRaisesRegex(RuntimeError, "audio"):
            log.check(2, audio=2)

    def test_check_rejects_missing_audio_encoder_destruction(self):
        log = self._read_log(
            [
                b"debug: encoder 'oms-v-1' (obs_nvenc) created",
                b"debug: encoder 'oms-a-1' (ffmpeg_aac) created",
                b"debug: output 'oms-output-1' (rtmp) created",
                b"debug: output 'oms-output-1' (rtmp) destroyed",
                b"debug: encoder 'oms-v-1' (obs_nvenc) destroyed",
            ]
        )

        with self.assertRaises(RuntimeError):
            log.check(1)
        self.assertEqual((log.created, log.destroyed), (1, 1))
        self.assertEqual((log.audio_created, log.audio_destroyed), (1, 0))
        self.assertEqual((log.outputs_created, log.outputs_destroyed), (1, 1))

    def test_check_rejects_missing_private_output_destruction(self):
        log = self._read_log(
            [
                b"debug: encoder 'oms-v-1' (obs_nvenc) created",
                b"debug: encoder 'oms-a-1' (ffmpeg_aac) created",
                b"debug: output 'oms-output-1' (rtmp) created",
                b"debug: encoder 'oms-a-1' (ffmpeg_aac) destroyed",
                b"debug: encoder 'oms-v-1' (obs_nvenc) destroyed",
            ]
        )

        with self.assertRaises(RuntimeError):
            log.check(1)
        self.assertEqual((log.created, log.destroyed), (1, 1))
        self.assertEqual((log.audio_created, log.audio_destroyed), (1, 1))
        self.assertEqual((log.outputs_created, log.outputs_destroyed), (1, 0))

    def test_check_accepts_reused_encoders_and_enforces_exact_output_count(self):
        log = self._read_log(
            [
                b"debug: encoder 'oms-v-1' (obs_nvenc) created",
                b"debug: encoder 'oms-a-1' (ffmpeg_aac) created",
                b"debug: output 'oms-output-1' (rtmp) created",
                b"debug: output 'oms-output-2' (rtmp) created",
                b"debug: output 'oms-output-1' (rtmp) destroyed",
                b"debug: output 'oms-output-2' (rtmp) destroyed",
                b"debug: encoder 'oms-a-1' (ffmpeg_aac) destroyed",
                b"debug: encoder 'oms-v-1' (obs_nvenc) destroyed",
            ]
        )

        log.check(1)
        log.check(1, outputs=2)
        self.assertEqual((log.created, log.destroyed), (1, 1))
        self.assertEqual((log.audio_created, log.audio_destroyed), (1, 1))
        self.assertEqual((log.outputs_created, log.outputs_destroyed), (2, 2))
        with self.assertRaises(RuntimeError):
            log.check(1, outputs=1)


class TransportModes(unittest.TestCase):
    def test_wait_for_obs_native_stream_and_recording_teardown_before_menu_actions(self):
        from io import BytesIO
        from endurance import EncoderLog

        start = EncoderLog(BytesIO(b"==== Streaming Start ====\n==== Recording Start ====\n"))
        start.check(0)
        self.assertFalse(start.outputs_stopped(False))
        stream = EncoderLog(BytesIO(b"==== Streaming Stop ====\n"))
        stream.check(0)
        self.assertTrue(stream.outputs_stopped(False))
        self.assertFalse(stream.outputs_stopped(True))
        both = EncoderLog(BytesIO(b"==== Streaming Stop ====\n==== Recording Stop ====\n"))
        both.check(0)
        self.assertTrue(both.outputs_stopped(True))

    header = (
        b"# GPU Session Process Codec H V Average Average\n# Idx Id Id Type Res Res FPS Latency(us)\n"
    )
    first_session = b"0 41 123 H.264 1280 720 30 700\n"

    def sample(self, report, counts, expected, code=0):
        from endurance import sample_nvenc
        from unittest.mock import patch

        with (
            patch("endurance.subprocess.Popen") as start,
            patch("endurance.subprocess.check_output", return_value=counts),
        ):
            process = start.return_value.__enter__.return_value
            process.returncode = code
            process.communicate.return_value = (report, None)
            return sample_nvenc(123, expected)

    def test_main_encoder_reuse_has_two_total_video_sessions(self):
        report = self.header + self.first_session + b"0 42 123 H.264 640 360 0 0\n"
        self.assertEqual(len(self.sample(report, b"0, 2\n", 2)), 2)
        with self.assertRaises(RuntimeError):
            self.sample(report, b"0, 2\n", 3)

    def test_a_repeated_nvenc_observation_is_not_a_second_session(self):
        with self.assertRaisesRegex(RuntimeError, "session"):
            self.sample(self.header + self.first_session * 2, b"0, 2\n", 2)

    def test_an_empty_or_failed_driver_query_cannot_prove_session_release(self):
        for code, data in ((0, b""), (0, b"unexpected result\n"), (1, b"driver failure\n")):
            with self.subTest(code=code, data=data), self.assertRaises(RuntimeError):
                self.sample(data, b"0, 0\n", 0, code=code)

    def test_headers_alone_do_not_prove_all_encoder_sessions_are_closed(self):
        empty = self.header + b"0 - - - - - - -\n"
        for counts in (b"", b"N/A\n", b"0, 1\n", b"0, 0\n1, 1\n"):
            with self.subTest(counts=counts), self.assertRaises(RuntimeError):
                self.sample(empty, counts, 0)
        with self.assertRaises(RuntimeError):
            self.sample(self.header, b"0, 0\n", 0)
        self.assertEqual(self.sample(empty, b"0, 0\n", 0), [])

    def test_a_truncated_last_row_cannot_hide_a_hardware_session(self):
        for tail in (b"0 42 123 H.264 640", b"0 42 123 H.264\n", b""):
            with self.subTest(tail=tail), self.assertRaises(RuntimeError):
                self.sample(self.header + self.first_session + tail, b"0, 2\n", 1)

    def test_sessions_must_coexist_in_one_complete_report(self):
        second = b"0 42 123 H.264 640 360 0 0\n"
        for separator in (b"", self.header):
            with self.subTest(separator=separator), self.assertRaises(RuntimeError):
                self.sample(self.header + self.first_session + separator + second, b"0, 1\n", 2)

    def test_unrecognized_columns_and_damaged_samples_fail_closed(self):
        for report in (
            self.first_session,
            self.header.replace(b"Process", b"Device") + self.first_session,
            self.header + self.first_session.replace(b"720", b"bad"),
            self.header + self.first_session.replace(b"700", b"\xff"),
        ):
            with self.subTest(report=report), self.assertRaises(RuntimeError):
                self.sample(report, b"0, 1\n", 1)

    def test_device_totals_validate_the_report_without_attributing_other_processes(self):
        report = self.header + self.first_session + b"1 79 456 AV1 720 480 30 650\n"
        self.assertEqual(self.sample(report, b"0, 1\n1, 1\n", 1), [["H.264", "1280", "720"]])
        with self.assertRaises(RuntimeError):
            self.sample(report, b"0, 2\n1, 0\n", 1)

    def test_encrypted_srt_requires_a_passphrase_on_both_ends(self):
        from endurance import Receiver, configure_destinations

        items = configure_destinations(encrypted=True, reuse_main=True)
        self.assertEqual([item["encoding"]["encoder"] for item in items], ["main", "main", "auto"])
        self.assertTrue(items[2]["srt_encrypted"])
        self.assertFalse(items[2]["allow_plaintext"])
        self.assertTrue(all("passphrase" not in item["endpoint"] for item in items))
        with tempfile.TemporaryDirectory() as temp:
            receiver = Receiver(Path(temp), "srt", items[2]["endpoint"], 640, 2, encrypted=True)
            receiver.start = Mock()
            with receiver:
                args = receiver.start.call_args.args[0]
                self.assertIn("enforced_encryption=1", args[-1])
                self.assertIn("passphrase=synthetic-passphrase", args[-1])

    def test_default_preserves_independent_srt_and_two_plugin_video_encoders(self):
        from endurance import configure_destinations

        items = configure_destinations(encrypted=False, reuse_main=False)
        self.assertEqual([item["control"] for item in items], ["linked", "linked", "independent"])
        self.assertFalse(items[-1]["srt_encrypted"])
        self.assertTrue(all(item["encoding"]["encoder"] == "auto" for item in items))


if __name__ == "__main__":
    unittest.main()
