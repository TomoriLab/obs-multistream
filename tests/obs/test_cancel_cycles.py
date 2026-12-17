"""Standard-library unit tests for tests/obs/cancel-cycles.py."""

from collections import Counter
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest

MODULE_PATH = Path(__file__).with_name("cancel-cycles.py")
SPEC = importlib.util.spec_from_file_location("cancel_cycles", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
MOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOD)

IDS = ["local-0", "local-1"]


def status(serial, *rows):
    return {"status": {"serial": serial, "rows": [{"id": tid, "state": st} for tid, st in rows]}}


def make_tls(**overrides):
    data = dict(
        attempts=1,
        accepted=0,
        rejected=1,
        plaintext=0,
        received=0,
        publish_requested=False,
        published=False,
    )
    return SimpleNamespace(**(data | overrides))


def make_srt(**overrides):
    return Counter(client_induction=1, server_induction=1) + Counter(overrides)


class TestP95(unittest.TestCase):
    def test_nearest_rank_positive(self):
        self.assertEqual(MOD.p95([7.5]), 7.5)
        self.assertEqual(MOD.p95(list(reversed(range(1, 21)))), 19)
        self.assertEqual(MOD.p95(list(range(1, 22))), 20)

    def test_empty_samples_rejected(self):
        with self.assertRaises((ValueError, AssertionError)):
            MOD.p95([])


class TestVerifyStates(unittest.TestCase):
    def test_healthy_and_burst_coalescing(self):
        events = [
            {"reply": {"id": 1, "ok": True, "detail": ""}},
            status(1, ("local-0", "starting"), ("local-1", "idle")),
            status(2, ("local-0", "starting"), ("local-1", "starting")),
            status(3, ("local-0", "idle"), ("local-1", "stopping")),
            status(4, ("local-0", "idle"), ("local-1", "idle")),
        ]
        MOD.verify_states(events, IDS)

    def test_transient_races_and_stale_restarts(self):
        cases = {
            "empty": [],
            "never_started": [
                status(1, ("local-0", "idle"), ("local-1", "starting")),
                status(2, ("local-0", "idle"), ("local-1", "idle")),
            ],
            "never_idle": [
                status(1, ("local-0", "starting"), ("local-1", "starting")),
                status(2, ("local-0", "stopping"), ("local-1", "idle")),
            ],
            "restart_after_stopping": [
                status(1, ("local-0", "starting"), ("local-1", "starting")),
                status(2, ("local-0", "stopping"), ("local-1", "stopping")),
                status(3, ("local-0", "starting"), ("local-1", "idle")),
                status(4, ("local-0", "idle"), ("local-1", "idle")),
            ],
            "restart_after_idle": [
                status(1, ("local-0", "starting"), ("local-1", "starting")),
                status(2, ("local-0", "idle"), ("local-1", "idle")),
                status(3, ("local-0", "starting"), ("local-1", "idle")),
                status(4, ("local-0", "idle"), ("local-1", "idle")),
            ],
        }
        for name, events in cases.items():
            with self.subTest(case=name), self.assertRaises(AssertionError):
                MOD.verify_states(events, IDS)

    def test_forbidden_states(self):
        for bad in ("live", "failed", "retry"):
            events = [
                status(1, ("local-0", "starting"), ("local-1", "starting")),
                status(2, ("local-0", bad), ("local-1", "stopping")),
                status(3, ("local-0", "idle"), ("local-1", "idle")),
            ]
            with self.subTest(state=bad), self.assertRaises(AssertionError):
                MOD.verify_states(events, IDS)

    def test_hidden_restart_between_cycles(self):
        healthy = [
            status(1, ("local-0", "starting"), ("local-1", "starting")),
            status(2, ("local-0", "idle"), ("local-1", "idle")),
        ]
        MOD.verify_states(healthy * 2, IDS, 2)
        with self.assertRaises(AssertionError):
            MOD.verify_states(healthy * 3, IDS, 2)

    def test_wrong_target_ids(self):
        cases = {
            "wrong_order": [
                status(1, ("local-1", "starting"), ("local-0", "starting")),
                status(2, ("local-1", "idle"), ("local-0", "idle")),
            ],
            "missing_id": [status(1, ("local-0", "starting")), status(2, ("local-0", "idle"))],
            "unknown_id": [
                status(1, ("local-0", "starting"), ("local-2", "starting")),
                status(2, ("local-0", "idle"), ("local-2", "idle")),
            ],
        }
        for name, events in cases.items():
            with self.subTest(case=name), self.assertRaises(AssertionError):
                MOD.verify_states(events, IDS)


class TestVerifyWire(unittest.TestCase):
    def test_healthy_wire_cancellation(self):
        MOD.verify_wire(make_tls(), make_srt())

    def test_counts_accumulate_once_per_cycle(self):
        MOD.verify_wire(make_tls(attempts=3, rejected=3), make_srt(), 3)
        for count in (2, 4):
            with self.subTest(count=count), self.assertRaises(AssertionError):
                MOD.verify_wire(make_tls(attempts=count, rejected=count), make_srt(), 3)

    def test_no_attempts(self):
        with self.subTest("tls"), self.assertRaises(AssertionError):
            MOD.verify_wire(make_tls(attempts=0, rejected=0), make_srt())
        with self.subTest("srt"), self.assertRaises(AssertionError):
            MOD.verify_wire(make_tls(), Counter())

    def test_invalid_tls_acceptance_and_traffic(self):
        for overrides in (
            {"accepted": 1, "rejected": 0},
            {"plaintext": 1},
            {"received": 16},
            {"publish_requested": True},
            {"published": True},
        ):
            with self.subTest(overrides=overrides), self.assertRaises(AssertionError):
                MOD.verify_wire(make_tls(**overrides), make_srt())

    def test_retired_srt_endpoints_detect_late_activity(self):
        listener = ("127.0.0.1", 1234)
        caller = ("127.0.0.1", 4567)

        def queued(*packets):
            queue = iter(packets)

            def recvfrom(size, flags):
                try:
                    return next(queue)
                except StopIteration:
                    raise BlockingIOError from None

            key = SimpleNamespace(data=listener, fileobj=SimpleNamespace(recvfrom=recvfrom))
            return SimpleNamespace(select=lambda timeout: [(key, 1)])

        answer = (b"\x80\x00" + bytes(62), listener)
        shutdown = (b"\x80\x05" + bytes(14), caller)
        MOD.verify_retired(queued(answer, shutdown))
        for packet in [b"\x80\x00" + bytes(62), bytes(32)]:
            with self.subTest(kind=packet[:2]), self.assertRaises(AssertionError):
                MOD.verify_retired(queued(answer, shutdown, (packet, caller)))

    def test_post_ack_srt_activity(self):
        for key in (
            "post_cancel_induction",
            "post_cancel_conclusion",
            "post_cancel_data",
            "client_conclusion",
            "data_packets",
        ):
            with self.subTest(key=key), self.assertRaises(AssertionError):
                MOD.verify_wire(make_tls(), make_srt(**{key: 1}))


if __name__ == "__main__":
    unittest.main()
