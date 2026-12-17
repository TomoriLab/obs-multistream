"""ST-01 rate limits, healthy output continuity and peer-failure boundary checks."""

import unittest

from isolation_wires import BYTES_PER_SECOND, Policy, Continuity


class PolicyTests(unittest.TestCase):
    def test_srt_ack_suppression_data_budget_blackout_and_recovery(self):
        policy = Policy()
        packet = bytes(16 + 1316)
        ack = b"\x80\x02" + bytes(18)
        nak = b"\x80\x03" + bytes(18)
        self.assertEqual(BYTES_PER_SECOND, 39_100)
        self.assertTrue(policy.udp(packet, False, 1.0))
        self.assertTrue(policy.udp(ack, True, 1.0))
        policy.limit(3.0)
        self.assertFalse(policy.udp(ack, True, 3.1))
        self.assertFalse(policy.udp(nak, True, 3.1))
        self.assertEqual(policy.suppressed, 2)
        forwarded = sum(policy.udp(packet, False, 3.1 + tick / 1000) for tick in range(10_000))
        self.assertGreater(forwarded, 275)
        self.assertGreater(policy.discarded, 0)
        self.assertEqual(policy.limited, forwarded * len(packet))
        self.assertLessEqual(policy.limited, 10 * BYTES_PER_SECOND + 4096)
        policy.blackout()
        self.assertFalse(policy.udp(packet, False, 90.0))
        self.assertFalse(policy.udp(ack, True, 90.0))
        self.assertEqual(policy.limited, forwarded * len(packet))
        self.assertTrue(Policy().udp(packet, False, 100.0))

    def test_srt_wire_budget_counts_retries_and_headers_only_until_blackout(self):
        p = Policy()
        original = bytes(1332)
        retry = bytes(4) + b"\x04" + bytes(1327)
        control = b"\x80\x02" + bytes(18)
        p.udp(original, False, 0.0)
        p.limit(1.0)
        p.udp(original, False, 1.0)
        p.udp(retry, False, 1.0)
        p.udp(control, False, 1.0)
        p.udp(control, True, 1.0)
        report = p.srt_report(1.0)
        self.assertEqual(report["wire_bytes"], 2 * (1332 + 28) + 20 + 28)
        self.assertEqual(report["original_packets"], 1)
        self.assertEqual(report["retransmitted_packets"], 1)
        self.assertEqual(report["retransmitted_bytes"], 1332 + 28)
        self.assertEqual(report["budget_bytes"], 586_500)
        # A paced sender may leave almost no bandwidth for first transmissions.
        for _ in range(280):
            p.udp(original, False, 1.1)
        p.check_srt(1.0)
        for _ in range(500):
            p.udp(retry, False, 1.2)
        p.blackout()
        p.udp(retry, False, 5.0)
        self.assertEqual(p.srt_report(1.0)["retransmitted_packets"], 501)
        with self.assertRaises(RuntimeError):
            p.check_srt(1.0)
        with self.assertRaisesRegex(RuntimeError, "original"):
            p.check_srt(2.0)

    def test_ack_outage_keeps_fresh_transport_packets_moving(self):
        p = Policy()
        p.limit(1.0)
        for seq in range(600):
            p.udp(seq.to_bytes(4, "big") + bytes(1328), False, 1.0 + seq / 300)
        p.check_srt(2.0)
        self.assertEqual(p.srt_report(2.0)["original_payload_bytes"], 600 * 1316)

    def test_tcp_burst_is_bounded_even_after_large_clock_jump(self):
        policy = Policy()
        self.assertGreater(policy.allowance(1.0), 4096)
        policy.limit(2.0)
        permitted = policy.allowance(3.0)
        self.assertEqual(permitted, 4096)
        policy.read(permitted, 3.0)
        self.assertEqual(policy.allowance(3.0), 0)
        self.assertEqual(policy.allowance(1000), 4096)
        policy.blackout()
        self.assertEqual(policy.allowance(1100), 0)
        self.assertEqual(policy.limited, 4096)


def snapshot(state="live", *, primary=True, drops=0, other="live"):
    return {
        "epoch": 7,
        "main_live": primary,
        "rows": [
            {"id": "healthy", "state": state, "drops": drops},
            {"id": "fault", "state": other, "drops": 0},
        ],
    }


class ContinuityTests(unittest.TestCase):
    def test_only_faulted_target_may_stop(self):
        audit = Continuity(7, "healthy")
        for state in ("starting", "live", "stopping", "failed"):
            audit.observe(snapshot(other=state))
        for bad in [
            snapshot("retry"),
            snapshot("starting"),
            snapshot("failed"),
            snapshot(primary=False),
            snapshot(drops=1),
            snapshot(other="retry"),
            dict(snapshot(), epoch=8),
            dict(snapshot(), rows=[]),
        ]:
            with self.subTest(snapshot=bad), self.assertRaises(RuntimeError):
                audit.observe(bad)

    def test_recovery_handles_a_final_failed_snapshot_before_start(self):
        audit = Continuity(7, "healthy")
        audit.observe(snapshot(other="failed"))
        audit.recover("fault")
        audit.observe(snapshot(other="failed"))
        audit.observe(snapshot(other="starting"))
        with self.assertRaises(RuntimeError):
            audit.protect("fault")
        audit.observe(snapshot())
        audit.protect("fault")

    def test_restart_during_observation_cannot_hide_between_polls(self):
        audit = Continuity(7, "healthy")
        audit.observe(snapshot())
        audit.observe(snapshot(other="failed"))
        with self.assertRaises(RuntimeError):
            audit.observe(snapshot(other="starting"))
        audit.recover("fault")
        audit.observe(snapshot(other="starting"))
        audit.observe(snapshot())
        audit.protect("fault")
        with self.assertRaises(RuntimeError):
            audit.observe(snapshot(other="failed"))


class MatchedClips(unittest.TestCase):
    def test_correct_sealed_segments_are_chosen_on_either_side_of_rotation(self):
        from isolation import paired_clips
        import os
        from pathlib import Path
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            primary, other = root / "main", root / "other"
            primary.mkdir()
            other.mkdir()

            def sample(where, slot, at):
                path = where / f"sample-{slot}.mkv"
                path.write_bytes(b"clip")
                os.utime(path, (at, at))
                return path

            # The primary ring has just wrapped. Its previous sealed file is the matching one.
            latest = sample(primary, 0, 30)
            prior = sample(primary, 3, 20)
            second = sample(other, 1, 21)
            self.assertEqual(paired_clips(latest, second), (prior, second))
            self.assertEqual(paired_clips(second, latest), (second, prior))
            current = sample(other, 2, 31)
            self.assertEqual(paired_clips(latest, current), (latest, current))
            with self.assertRaises(RuntimeError):
                paired_clips(latest, sample(other, 3, 1))
