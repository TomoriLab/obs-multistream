"""Guard the control outputs while a fourth, disposable RTMP destination changes state."""

from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from endurance import validate_snapshot
from joins import JOIN_ID, JoinProbe


def status(*, state="live"):
    return dict(
        epoch=3,
        serial=7,
        main_live=True,
        rows=[{"id": f"local-{i}", "state": "live", "kbps": 3000} for i in range(3)]
        + [{"id": JOIN_ID, "state": state, "kbps": None, "has_key": True}],
    )


class JoinTests(unittest.TestCase):
    def test_an_intermittent_destination_cannot_hide_a_primary_failure(self):
        for phase in ("idle", "starting", "live", "retry", "stopping"):
            steady = validate_snapshot(status(state=phase), (3, 7), with_joins=True)
            self.assertEqual(len(steady), 3)
            self.assertTrue(all(row["kbps"] for row in steady))
        for i in range(3):
            event = status(state="idle")
            event["rows"][i]["state"] = "retry"
            with self.assertRaises(RuntimeError):
                validate_snapshot(event, (3, 7), with_joins=True)
        invalid = status(state="idle")
        invalid["rows"][-1]["id"] = "local-2"
        with self.assertRaises(RuntimeError):
            validate_snapshot(invalid, (3, 7), with_joins=True)
        with self.assertRaises(RuntimeError):
            validate_snapshot(status(), (3, 7))

    def test_only_the_explicit_probe_stop_can_advance_the_stop_serial_once(self):
        from endurance import MonitoredSession

        session = MonitoredSession.__new__(MonitoredSession)
        session.generation = (3, 7)
        session.with_joins = True
        session.expected_join_stop = True
        event = status(state="stopping")
        event["serial"] = 8
        session.audit_status(event)
        self.assertFalse(session.expected_join_stop)
        self.assertEqual(session.generation, (3, 8))
        for change in (dict(serial=9), dict(epoch=4), dict(serial=5)):
            with self.assertRaises(RuntimeError):
                session.audit_status(event | change)
        session.expected_join_stop = True
        for wrong in (
            status(state="live") | {"serial": 9},
            event | {"serial": 10},
            event | {"epoch": 6, "serial": 9},
        ):
            with self.assertRaises(RuntimeError):
                session.audit_status(wrong)

    def setUp(self):
        self.client = Mock()
        self.peer = SimpleNamespace(
            error=None,
            published=0,
            attempts=0,
            finished=0,
            received=[],
            drop=Mock(),
            paths=[],
            accepted_at=[],
        )
        self.probe = JoinProbe(self.client, self.peer, {"id": JOIN_ID}, interval=60, stop=Mock())

    def tick(self, phase, elapsed, remaining=125):
        self.probe.tick(status(state=phase)["rows"][-1], elapsed, remaining)

    def test_each_round_requires_a_fresh_start_a_retry_and_an_individual_stop(self):
        self.tick("idle", 2)
        self.client.command.assert_not_called()
        self.tick("idle", 15)
        self.client.command.assert_called_once_with({"start": [JOIN_ID]})
        self.peer.published = self.peer.attempts = 1
        self.peer.received = [2_000_000]
        self.tick("live", 21)
        self.peer.drop.set.assert_called_once()
        self.tick("retry", 22)
        self.peer.published = self.peer.attempts = 2
        self.peer.received.append(2_000_000)
        self.tick("live", 29)
        self.probe.stop.assert_called_once()
        self.peer.finished = 2
        self.tick("idle", 30)
        self.assertEqual(self.probe.completed, 1)
        self.tick("idle", 75, 9)
        self.client.command.assert_called_once()
        self.probe.finish()

    def test_a_stalled_attempt_or_missed_retry_fails_the_trial(self):
        self.tick("idle", 15)
        with self.assertRaises(RuntimeError):
            self.tick("starting", 55)
        with self.assertRaises(RuntimeError):
            self.probe.finish()

    def test_spurious_publication_during_a_quiet_interval_is_a_failure(self):
        self.peer.attempts = 1
        with self.assertRaises(RuntimeError):
            self.tick("idle", 4)
