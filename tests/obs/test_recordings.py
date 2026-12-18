"""Reject damage outside the startup sample before retiring OBS recordings."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

import endurance


class RecordingIntegrity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        root = tempfile.TemporaryDirectory()
        cls.addClassCleanup(root.cleanup)
        cls.clean = Path(root.name) / "complete.mkv"
        cls.damaged = Path(root.name) / "damaged.mkv"
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-t",
                "5",
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-preset",
                "ultrafast",
                "-bf",
                "0",
                "-g",
                "30",
                "-c:a",
                "aac",
                str(cls.clean),
            ],
            check=True,
            timeout=15,
        )
        probe = subprocess.check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_packets",
                "-show_entries",
                "packet=pts_time,pos,size",
                "-of",
                "json",
                str(cls.clean),
            ],
            timeout=10,
        )
        packet = next(p for p in json.loads(probe)["packets"] if float(p["pts_time"]) >= 4)
        # Keep Matroska block boundaries, audio and the initial three seconds intact.
        start = int(packet["pos"]) + 4
        data = bytearray(cls.clean.read_bytes())
        data[start : start + 4] = int(packet["size"]).to_bytes(4, "big")
        cls.damaged.write_bytes(data)

    def test_decode_catches_damage_after_the_initial_three_seconds(self):
        self.assertEqual(endurance.verify_clip(self.clean, 320, 1)["h264_frames"], 150)
        with self.assertRaisesRegex(RuntimeError, "decode"):
            endurance.verify_clip(self.damaged, 320, 1)

    def test_invalid_middle_recording_is_never_silently_pruned(self):
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            for i in range(5):
                shutil.copyfile(self.clean if i else self.damaged, folder / f"{i}.mkv")
            with ThreadPoolExecutor(max_workers=1) as worker:
                audit = endurance.RecordingAudit(folder, worker)
                self.assertEqual(audit.poll(), folder / "4.mkv")
                with self.assertRaisesRegex(RuntimeError, "decode"):
                    audit.finish()
            self.assertTrue((folder / "0.mkv").is_file())

    def test_all_recordings_are_decoded_once_and_the_active_file_waits_for_shutdown(self):
        with tempfile.TemporaryDirectory() as root, ThreadPoolExecutor(max_workers=1) as worker:
            folder = Path(root)
            audit = endurance.RecordingAudit(folder, worker)
            active = folder / "4.mkv"
            for i in range(4):
                shutil.copyfile(self.clean, folder / f"{i}.mkv")
            active.touch()
            self.assertEqual(audit.poll(), active)
            audit.pending.result(timeout=15)
            self.assertEqual(audit.poll(), active)
            self.assertEqual(audit.decoded, 1)
            self.assertEqual(len(list(folder.glob("*.mkv"))), 4)
            shutil.copyfile(self.clean, active)
            self.assertEqual(audit.finish(), 5)

    def test_recording_backlog_is_bounded(self):
        with tempfile.TemporaryDirectory() as root, ThreadPoolExecutor(max_workers=1) as worker:
            folder = Path(root)
            audit = endurance.RecordingAudit(folder, worker)
            for i in range(7):
                (folder / f"{i}.mkv").touch()
            with self.assertRaisesRegex(RuntimeError, "fell behind"):
                audit.poll()
