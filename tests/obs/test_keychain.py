"""Only the verified Secret Service owner on the private bus may receive a test lock."""

import subprocess
import unittest
from unittest.mock import Mock, patch

import keychain


class ProfileBoundaryTests(unittest.TestCase):
    def test_old_profile_and_inherited_targets_fail_the_switch_check(self):
        fresh = {"epoch": 4, "rows": [], "config": {"targets": []}}
        keychain.verify_new_profile(3, fresh)
        for stale in (
            fresh | {"epoch": 3},
            fresh | {"rows": [{"state": "retry"}]},
            fresh | {"config": {"targets": [{"id": "local-0"}]}},
        ):
            with self.assertRaises(RuntimeError):
                keychain.verify_new_profile(3, stale)


@patch.object(keychain, "request_lock")
@patch.object(keychain, "get_keyring_owner")
class KeyringOwnerTests(unittest.TestCase):
    def _make_daemon(self, pid=4321, returncode=None):
        daemon = Mock(spec=subprocess.Popen, pid=pid)
        daemon.poll.return_value = returncode
        return daemon

    def test_rejects_exited_daemon(self, mock_owner, mock_lock):
        mock_owner.return_value = (":1.4", 4321)
        with self.assertRaises(RuntimeError):
            keychain.lock_test_collection(self._make_daemon(pid=4321, returncode=0))
        mock_lock.assert_not_called()

    def test_rejects_wrong_keyring_owner(self, mock_owner, mock_lock):
        mock_owner.return_value = (":1.4", 9999)
        with self.assertRaises(RuntimeError):
            keychain.lock_test_collection(self._make_daemon(pid=4321))
        mock_owner.assert_called_once_with()
        mock_lock.assert_not_called()

    def test_locks_for_running_daemon_with_exact_pid(self, mock_owner, mock_lock):
        mock_owner.return_value = (":1.4", 4321)
        keychain.lock_test_collection(self._make_daemon(pid=4321))
        mock_owner.assert_called_once_with()
        mock_lock.assert_called_once_with(":1.4")

    def test_missing_owner_cannot_trigger_a_lock(self, mock_owner, mock_lock):
        mock_owner.side_effect = RuntimeError("No private Secret Service owner")
        with self.assertRaises(RuntimeError):
            keychain.lock_test_collection(self._make_daemon())
        mock_lock.assert_not_called()
