"""Regression checks for the private GPUI file chooser driver."""

import os
import tempfile
import unittest

from PIL import Image

from native_transfer import dialog_ready, read_command, rendered_view


class HostCommandTests(unittest.TestCase):
    command = b'{"version":1,"payload":{"id":1}}\n'

    def test_only_one_complete_command_is_accepted(self):
        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd, "rb") as reader, os.fdopen(write_fd, "wb", buffering=0) as writer:
            writer.write(self.command)
            self.assertEqual(read_command(reader), {"id": 1})
            writer.write(self.command * 2)
            with self.assertRaisesRegex(AssertionError, "extra"):
                read_command(reader)

    def test_unterminated_command_respects_the_deadline(self):
        read_fd, write_fd = os.pipe()
        with os.fdopen(read_fd, "rb") as reader, os.fdopen(write_fd, "wb", buffering=0) as writer:
            writer.write(self.command[:-1])
            with self.assertRaisesRegex(AssertionError, "Timed out"):
                read_command(reader, timeout=0.05)

    def test_truncated_and_oversized_commands_fail(self):
        for data in (self.command[:-1], b" " * (128 * 1024) + self.command):
            with self.subTest(length=len(data)), tempfile.TemporaryFile() as stream:
                stream.write(data)
                stream.seek(0)
                with self.assertRaises(AssertionError):
                    read_command(stream)


class PickerSynchronization(unittest.TestCase):
    def test_blank_and_pre_resize_frames_are_not_interactive(self):
        blank = Image.new("RGB", (1016, 736), "white")
        self.assertIsNone(rendered_view(blank))
        before = Image.new("RGB", (1140, 766), "white")
        before.paste("#0d6e4f", (18, 710, 25, 717))
        self.assertIsNone(rendered_view(before))

    def test_waits_for_review_after_the_editor_and_before_the_native_dialog(self):
        for panel, text, live, accent in (
            ("white", "#161b26", "#0d6e4f", "#0065c8"),
            ("#232833", "#f2f4f8", "#4adeb0", "#7bb9ff"),
        ):
            with self.subTest(panel=panel):
                frame = Image.new("RGB", (1016, 736), panel)
                frame.paste(live, (18, 710, 25, 717))
                self.assertEqual(rendered_view(frame), "editor")
                frame.paste(accent, (904, 687, 984, 715))
                self.assertEqual(rendered_view(frame), "edited")
                frame.paste(panel, (18, 710, 25, 717))
                self.assertEqual(rendered_view(frame), "review")
                frame.paste(panel, (904, 687, 984, 715))
                frame.paste(text, (944, 696, 968, 704))
                self.assertEqual(rendered_view(frame), "picker")

    def test_missing_dialog_waits_but_wrong_unexpected_and_duplicate_requests_fail(self):
        save = ("save", object())
        self.assertFalse(dialog_ready([], "save"))
        self.assertTrue(dialog_ready([], None))
        self.assertTrue(dialog_ready([save], "save"))
        for requests, expected in (([save], "open"), ([save], None), ([save, save], "save")):
            with self.subTest(expected=expected), self.assertRaises(AssertionError):
                dialog_ready(requests, expected)
