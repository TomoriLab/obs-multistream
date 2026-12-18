"""Threshold calculations for per-process observations, independent of real GPU state."""

import unittest
from benchmark import compare, measurement_summary
from endurance_metrics import ProcessSample


def sample(case, cpu, rss, encoders):
    return dict(case=case, cpu=cpu, rss_kib=rss, nvenc=encoders)


class Measurements(unittest.TestCase):
    def test_whole_window_average_uses_elapsed_time_and_keeps_interval_median(self):
        readings = [
            (10.0, ProcessSample(100, 650, 4, 8)),
            (11.0, ProcessSample(200, 850, 5, 8)),
            (12.0, ProcessSample(310, 1400, 4, 12)),
            (14.0, ProcessSample(810, 1000, 4, 8)),
        ]
        summary = measurement_summary(readings, clock_ticks=100)
        self.assertEqual(summary["samples"], 3)
        self.assertEqual(summary["sample_seconds"], 4.0)
        self.assertEqual(summary["cpu"], 110.0)
        self.assertEqual(summary["p95"], 236.0)
        self.assertEqual(summary["mean_cpu"], 177.5)
        self.assertEqual(summary["rss_kib"], 1000)
        self.assertEqual(
            (summary["peak_rss_kib"], summary["peak_handles"], summary["peak_threads"]), (1400, 5, 12)
        )

    def test_too_few_or_nonmonotonic_samples_are_not_measurements(self):
        first = ProcessSample(15, 850, 5, 8)
        later = ProcessSample(50, 950, 5, 8)
        for readings in [
            [],
            [(1.0, first), (2.0, later)],
            [(1.0, first), (2.0, later), (2.0, later)],
            [(1.0, first), (2.0, later), (3.0, first)],
        ]:
            with self.assertRaises(ValueError):
                measurement_summary(readings, clock_ticks=100)


class GpuReadings(unittest.TestCase):
    def test_only_one_target_pid_and_gpu_can_contribute(self):
        from benchmark import parse_pmon

        rows = """# gpu pid type sm mem enc dec jpg ofa fb ccpm command
# Idx # C/G % % % % % % MB MB name
0 999 C 0 0 14 0 - - 902 0 other
1 123 C 1 0 90 0 - - 970 0 obs
0 123 C 0 0 - 0 - - 650 0 obs
"""
        self.assertEqual(parse_pmon(rows, 123, "0"), (650, None))
        self.assertEqual(parse_pmon(rows, 123, "1"), (970, 90))
        self.assertEqual(parse_pmon(rows, 456, "0"), (None, None))

    def test_missing_metrics_do_not_count_as_zero_or_shift_columns(self):
        from benchmark import parse_pmon, gpu_summary

        self.assertEqual(parse_pmon("# gpu pid enc fb\n0 123 0 -", 123, "0"), (None, 0))
        self.assertEqual(parse_pmon("# gpu pid dec\n0 123 22", 123, "0"), (None, None))
        report = gpu_summary([(600, None), (None, 0), (800, 12)])
        self.assertEqual(report["fb_mb"], 700)
        self.assertEqual(report["enc_percent"], 6)
        self.assertEqual((report["fb_samples"], report["enc_samples"]), (2, 2))
        self.assertIsNone(gpu_summary([(None, None)])["fb_mb"])

    def test_duplicate_contexts_keep_known_utilization_without_guessing_memory(self):
        from benchmark import parse_pmon

        rows = """# gpu pid type sm mem enc dec jpg ofa fb ccpm command
0 123 C 3 0 5 - - - 850 0 obs
0 123 G 12 4 - - - - 150 0 obs
0 789 G 0 - - - - - - - obs helper
1 - - - - - - - - - - -
"""
        self.assertEqual(parse_pmon(rows, 123, "0"), (None, 5))
        self.assertEqual(parse_pmon(rows, 789, "0"), (None, None))

    def test_unsupported_pmon_does_not_discard_session_evidence(self):
        import subprocess
        from unittest.mock import patch
        from benchmark import gpu_sample

        initial = {("0", "42"): ["H.264", "1280", "720"]}
        with (
            patch("benchmark.nvenc_sessions", return_value=initial),
            patch(
                "benchmark.subprocess.run", side_effect=subprocess.CalledProcessError(1, "nvidia-smi")
            ),
        ):
            self.assertEqual(gpu_sample(123, initial), (None, None))

    def test_same_count_different_session_id_fails(self):
        from unittest.mock import patch
        from benchmark import gpu_sample

        before = {("0", "42"): ["H.264", "1280", "720"]}
        after = {("0", "43"): ["H.264", "1280", "720"]}
        with patch("benchmark.nvenc_sessions", return_value=after):
            with self.assertRaisesRegex(RuntimeError, "sessions changed"):
                gpu_sample(123, before)


class ComparisonTests(unittest.TestCase):
    def test_missing_encoder_is_not_a_resource_saving(self):
        runs = [
            sample("base", 100, 100, 1),
            sample("idle", 99, 110, 1),
            sample("single", 120, 263, 2),
            sample("shared", 123, 273, 1),
            sample("split", 150, 455, 3),
        ]
        with self.assertRaisesRegex(ValueError, "session"):
            compare(runs)

    def test_medians_exclude_outliers_and_deltas_keep_signed_values(self):
        runs = [
            sample("base", 100, 100, 1),
            sample("idle", 99, 110, 1),
            sample("single", 120, 263, 2),
            sample("shared", 123, 273, 2),
            sample("split", 150, 455, 3),
        ]
        result = compare(runs + runs + [sample("shared", 250, 500, 2)])
        self.assertEqual(result["idle_delta"]["cpu_points"], -1)
        self.assertEqual(result["additional_destination"]["cpu_points"], 3)
        self.assertEqual(result["additional_destination"]["rss_kib"], 10)
        self.assertEqual(result["additional_destination"]["nvenc"], 0)
        self.assertEqual(result["sharing_vs_split"]["nvenc"], -1)

    def test_missing_scenarios_cannot_generate_a_passing_result(self):
        with self.assertRaises(ValueError):
            compare([sample("base", 30, 100, 1)])
