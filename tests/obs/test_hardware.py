"""The hardware failure test must distinguish a device refusal from a policy limit."""

import unittest

from hardware import verify_isolation, verify_refusal

PROFILE = ["H.264", "1280", "720"]


def _snapshot(local1_state="failed", *, main_live=True, local0_state="live", drops=0):
    row0 = {"id": "local-0", "state": local0_state, "drops": drops}
    return {"main_live": main_live, "rows": [row0, {"id": "local-1", "state": local1_state}]}


def _sessions(*session_ids):
    return {(0, session_id): list(PROFILE) for session_id in session_ids}


class HardwareIsolationTest(unittest.TestCase):
    def test_saving_the_correction_must_not_queue_a_connection(self):
        sessions = _sessions(101, 102)
        held = [_snapshot("failed"), _snapshot("idle")]
        verify_isolation(held, sessions, sessions, (1, 1, 0), corrected=True)
        for transient in ("starting", "live", "retry", "stopping"):
            with self.subTest(transient=transient), self.assertRaises(RuntimeError):
                verify_isolation(
                    [*held, _snapshot(transient), _snapshot("idle")],
                    sessions,
                    sessions,
                    (1, 1, 0),
                    corrected=True,
                )
        with self.assertRaises(RuntimeError):
            verify_isolation(held, sessions, sessions, (1, 1, 1), corrected=True)

    def test_budget_error_or_software_fallback_cannot_count_as_nvenc_rejection(self):
        attempt = "debug: encoder 'oms-v-1-2' (obs_nvenc_h264_tex) created"
        refusal = "[obs-nvenc] nvEncInitializeEncoder failed: 8 (NV_ENC_ERR_INVALID_PARAM)"
        verify_refusal([attempt, refusal])
        for lines in (
            [attempt, "video session limit exceeded"],
            [attempt, refusal, "debug: encoder 'oms-v-1-3' (obs_x264) created"],
            ["debug: encoder 'oms-v-1-2' (obs_x264) created", refusal],
            [refusal],
        ):
            with self.subTest(lines=lines), self.assertRaises(RuntimeError):
                verify_refusal(lines)

    def test_accepts_startup_progression_and_steady_failure(self):
        before, after = _sessions(101, 102), _sessions(101, 102)
        startup = [_snapshot(state) for state in ("idle", "starting", "stopping", "failed")]
        self.assertIsNone(verify_isolation(startup, before, after, (1, 1, 0)))
        self.assertIsNone(verify_isolation([_snapshot()], before, after, (1, 1, 0)))

    def test_rejects_transient_and_snapshot_violations(self):
        ok = _snapshot()
        cases = {
            "empty_snapshots": [],
            "not_failed_at_end": [_snapshot("idle"), _snapshot("stopping")],
            "transient_main_down": [ok, _snapshot(main_live=False), ok],
            "transient_local0_drop": [ok, _snapshot(drops=1), ok],
            "transient_local0_interrupt": [ok, _snapshot(local0_state="idle"), ok],
            "transient_local1_live": [_snapshot("starting"), _snapshot("live"), ok],
            "transient_local1_retry": [_snapshot("starting"), _snapshot("retry"), ok],
            "restarted_after_failure": [_snapshot("starting"), ok, _snapshot("starting"), ok],
            "missing_primary": [ok, {"main_live": True, "rows": [ok["rows"][1]]}, ok],
            "replaced_primary_id": [
                ok,
                {
                    "main_live": True,
                    "rows": [{"id": "local-2", "state": "live", "drops": 0}, ok["rows"][1]],
                },
                ok,
            ],
            "reordered_rows": [ok, {"main_live": True, "rows": [ok["rows"][1], ok["rows"][0]]}, ok],
            "extra_row": [
                ok,
                {"main_live": True, "rows": ok["rows"] + [{"id": "local-2", "state": "failed"}]},
                ok,
            ],
        }
        for name, snapshots in cases.items():
            with self.subTest(name=name), self.assertRaises(RuntimeError):
                verify_isolation(snapshots, _sessions(101, 102), _sessions(101, 102), (1, 1, 0))

    def test_rejects_session_replacement_and_invalid_inventory(self):
        wrong_profile = {(0, 101): ["H.265", "1280", "720"], (0, 102): list(PROFILE)}
        cases = {
            "same_count_replacement": (_sessions(101, 102), _sessions(101, 103)),
            "session_dropped": (_sessions(101, 102), _sessions(101)),
            "empty_sessions": ({}, {}),
            "single_session": (_sessions(101), _sessions(101)),
            "three_sessions": (_sessions(101, 102, 103), _sessions(101, 102, 103)),
            "wrong_profile": (wrong_profile, dict(wrong_profile)),
        }
        for name, (before, after) in cases.items():
            with self.subTest(name=name), self.assertRaises(RuntimeError):
                verify_isolation([_snapshot()], before, after, (1, 1, 0))

    def test_rejects_unpreserved_sockets_and_rejected_attempts(self):
        for attempts in ((2, 1, 0), (1, 2, 0), (1, 1, 1), (0, 1, 0), (1, 0, 0)):
            with self.subTest(attempts=attempts), self.assertRaises(RuntimeError):
                verify_isolation([_snapshot()], _sessions(101, 102), _sessions(101, 102), attempts)


if __name__ == "__main__":
    unittest.main()
