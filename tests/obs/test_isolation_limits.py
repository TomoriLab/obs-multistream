"""Unit tests for ST-01 isolation rate limiting and bridge flow-gap tracking."""

import math
import random
import unittest

from isolation_limits import Bucket, FlowGap, SLOW_BYTES_PER_SECOND


class BucketTests(unittest.TestCase):
    def test_st01_rate_matches_ten_percent_of_stream_bitrate(self) -> None:
        self.assertEqual(SLOW_BYTES_PER_SECOND, 39_100)

    def test_initial_burst_and_single_deduction(self) -> None:
        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=100.0, burst=4096)
        available = bucket.available(100.0)
        self.assertIsInstance(available, int)
        self.assertEqual(available, 4096)

        self.assertTrue(bucket.spend(2048, 100.0))
        self.assertEqual(bucket.available(100.0), 2048)

        # Insufficient credit must fail without deducting.
        self.assertFalse(bucket.spend(2049, 100.0))
        self.assertEqual(bucket.available(100.0), 2048)

        self.assertTrue(bucket.spend(2048, 100.0))
        self.assertEqual(bucket.available(100.0), 0)
        self.assertFalse(bucket.spend(1, 100.0))

        # Spending zero leaves credit unchanged. A burst above capacity always fails.
        self.assertTrue(bucket.spend(0, 100.0))
        self.assertFalse(bucket.spend(4097, 110.0))

    def test_no_stale_burst_or_after_blackout_carryover(self) -> None:
        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=10.0, burst=4096)
        self.assertTrue(bucket.spend(4096, 10.0))
        self.assertEqual(bucket.available(10.0), 0)

        # A 60-second blackout must cap credit at burst with no leftover carryover.
        self.assertEqual(bucket.available(70.0), 4096)
        self.assertTrue(bucket.spend(4096, 70.0))
        self.assertFalse(bucket.spend(1, 70.0))

        spent_after_resume = 0
        srt_payload = 1316
        for step in range(1, 101):
            now = 70.0 + step * 0.01
            while bucket.spend(srt_payload, now):
                spent_after_resume += srt_payload

        self.assertLessEqual(spent_after_resume, SLOW_BYTES_PER_SECOND)
        self.assertGreaterEqual(spent_after_resume, SLOW_BYTES_PER_SECOND - srt_payload)

    def test_zero_and_negative_time_gaps(self) -> None:
        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=50.0, burst=4096)
        self.assertTrue(bucket.spend(3096, 50.0))
        self.assertEqual(bucket.available(50.0), 1000)

        # Zero and negative time deltas must neither drain credit nor mint tokens later.
        self.assertEqual(bucket.available(50.0), 1000)
        self.assertEqual(bucket.available(49.5), 1000)
        self.assertFalse(bucket.spend(1001, 49.0))
        self.assertEqual(bucket.available(50.0), 1000)

        # Normal refill resumes strictly after the last monotonic timestamp.
        self.assertLessEqual(
            abs(bucket.available(50.05) - (1000 + int(0.05 * SLOW_BYTES_PER_SECOND))), 1
        )

    def test_deterministic_long_run_budget_rtmp_reads_with_jitter(self) -> None:
        rng = random.Random(20250101)
        start = 1000.0
        duration = 60.0
        end = start + duration
        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=start, burst=4096)

        now = start
        spent = 0
        while now < end:
            now = min(end, now + rng.uniform(0.005, 0.025))
            credit = bucket.available(now)
            if credit > 0:
                chunk = min(credit, rng.choice((512, 1024, 2048, 4096)))
                self.assertTrue(bucket.spend(chunk, now))
                spent += chunk

        upper_bound = bucket.burst + int(SLOW_BYTES_PER_SECOND * duration)
        self.assertLessEqual(spent, upper_bound)
        self.assertGreaterEqual(spent, int(SLOW_BYTES_PER_SECOND * duration) - 4096)

    def test_deterministic_long_run_budget_srt_forwarding_with_jitter(self) -> None:
        rng = random.Random(20250102)
        start = 500.0
        duration = 60.0
        end = start + duration
        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=start, burst=4096)

        now = start
        spent = 0
        srt_payload = 1316
        while now < end:
            now = min(end, now + rng.uniform(0.010, 0.040))
            while bucket.spend(srt_payload, now):
                spent += srt_payload

        upper_bound = bucket.burst + int(SLOW_BYTES_PER_SECOND * duration)
        self.assertLessEqual(spent, upper_bound)
        self.assertGreaterEqual(spent, int(SLOW_BYTES_PER_SECOND * duration) - srt_payload)

    def test_invalid_arguments(self) -> None:
        with self.assertRaises(ValueError):
            Bucket(0, now=0.0)
        with self.assertRaises(ValueError):
            Bucket(-100, now=0.0)
        with self.assertRaises(ValueError):
            Bucket(SLOW_BYTES_PER_SECOND, now=0.0, burst=0)
        with self.assertRaises(ValueError):
            Bucket(SLOW_BYTES_PER_SECOND, now=math.nan)

        bucket = Bucket(SLOW_BYTES_PER_SECOND, now=1.0)
        with self.assertRaises(ValueError):
            bucket.spend(-1, 1.0)
        with self.assertRaises(ValueError):
            bucket.available(math.inf)


class FlowGapTests(unittest.TestCase):
    def test_healthy_long_lived_bridge_with_jitter(self) -> None:
        rng = random.Random(20250103)
        gap = FlowGap(limit=2.0)
        now = 200.0
        expected_bytes = 0

        for _ in range(600):
            now += rng.uniform(0.010, 0.350)
            size = rng.choice((1316, 4096, 8192, 16384))
            gap.observe(now, size)
            expected_bytes += size
            gap.check(now)

        self.assertEqual(gap.positive_bytes, expected_bytes)
        self.assertEqual(gap.last, now)
        self.assertGreater(gap.max_gap, 0.0)
        self.assertLess(gap.max_gap, 2.0)

    def test_zero_and_negative_sizes_and_time_gaps(self) -> None:
        gap = FlowGap(limit=2.0)
        gap.observe(10.0, 0)
        gap.observe(10.5, -128)
        self.assertEqual(gap.positive_bytes, 0)
        self.assertIsNone(gap.last)

        # Positive observation records data and anchors monotonic last timestamp.
        gap.observe(11.0, 2048)
        self.assertEqual(gap.positive_bytes, 2048)
        self.assertEqual(gap.last, 11.0)
        self.assertAlmostEqual(gap.max_gap, 1.0)

        # Zero and negative time deltas do not move last backwards or inflate max_gap.
        gap.observe(11.0, 1024)
        gap.observe(10.2, 512)
        self.assertEqual(gap.positive_bytes, 3584)
        self.assertEqual(gap.last, 11.0)
        self.assertAlmostEqual(gap.max_gap, 1.0)

        # Subsequent zero/negative observations must not reset the stall timer.
        gap.observe(12.5, 0)
        gap.observe(13.0, -1)
        gap.check(13.0)
        with self.assertRaises(RuntimeError):
            gap.check(13.05)

    def test_no_data_timeout_raises(self) -> None:
        gap = FlowGap(limit=2.0)
        gap.check(10.0)
        gap.check(12.0)
        with self.assertRaises(RuntimeError):
            gap.check(12.001)

    def test_startup_delay_exceeding_limit_raises_even_after_data(self) -> None:
        gap = FlowGap(limit=2.0)
        gap.check(10.0)
        gap.observe(12.2, 4096)
        self.assertAlmostEqual(gap.max_gap, 2.2)
        with self.assertRaises(RuntimeError):
            gap.check(12.3)

    def test_excessive_interarrival_gap_and_trailing_silence_raise(self) -> None:
        gap = FlowGap(limit=2.0)
        gap.observe(10.0, 4096)
        gap.observe(12.05, 4096)
        self.assertAlmostEqual(gap.max_gap, 2.05)
        with self.assertRaises(RuntimeError):
            gap.check(12.1)

        trailing = FlowGap(limit=2.0)
        trailing.observe(10.0, 4096)
        trailing.check(12.0)
        with self.assertRaises(RuntimeError):
            trailing.check(12.01)

    def test_invalid_arguments(self) -> None:
        with self.assertRaises(ValueError):
            FlowGap(limit=0.0)
        with self.assertRaises(ValueError):
            FlowGap(limit=-1.0)
        with self.assertRaises(ValueError):
            FlowGap(limit=math.inf)

        gap = FlowGap(limit=2.0)
        with self.assertRaises(ValueError):
            gap.observe(math.nan, 100)
        with self.assertRaises(ValueError):
            gap.check(math.inf)


if __name__ == "__main__":
    unittest.main()
