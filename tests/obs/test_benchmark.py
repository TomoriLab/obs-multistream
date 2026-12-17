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


class ComparisonTests(unittest.TestCase):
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
