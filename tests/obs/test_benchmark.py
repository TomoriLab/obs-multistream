"""Threshold calculations for per-process observations, independent of real GPU state."""

import unittest
from benchmark import compare


def sample(case, cpu, rss, encoders):
    return dict(case=case, cpu=cpu, rss_kib=rss, nvenc=encoders)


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
