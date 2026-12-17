"""The media comparison must distinguish source repeats, transport loss and A/V drift."""

from dataclasses import replace
from pathlib import Path
import tempfile
import unittest

from markers import Analysis, analyze, compare, decode_strip, fixture, inspect_media


def sample(frame):
    return bytes(
        [255 if frame & (1 << bit) else 0 for bit in range(11)] + [255 if frame % 30 < 3 else 0, 255, 0]
    )


def regular():
    return [(frame, frame / 30.0) for frame in range(660)]


class SignalTests(unittest.TestCase):
    def test_counter_and_pulse_are_independently_read(self):
        for index in (0, 1, 29, 30, 31, 299, 1440, 1919):
            self.assertEqual(decode_strip(sample(index)), index)
        corrupted = bytearray(sample(90))
        corrupted[11] = 0
        with self.assertRaises(ValueError):
            decode_strip(corrupted)
        for invalid in (b"", bytes(14), bytes(14 * [128]), sample(2047)):
            with self.assertRaises(ValueError):
                decode_strip(invalid)

    def test_checks_signed_alignment_and_continuity(self):
        media = analyze(regular(), [n - 0.022 for n in range(23)])
        self.assertIsInstance(media, Analysis)
        self.assertAlmostEqual(media.offset_p95_ms, 22.0)
        self.assertLess(media.offset_median_ms, 0)
        self.assertLess(media.max_gap_ms, 34)
        with self.assertRaises(ValueError):
            analyze(regular(), [1.0, 2.0, 3.0])
        truncated = regular()
        truncated[137] = (137, 0.01)
        with self.assertRaises(ValueError):
            analyze(truncated, list(range(23)))

    def test_self_comparison_still_rejects_audio_drift(self):
        media = analyze(regular(), [n + 0.075 for n in range(23)])
        with self.assertRaises(ValueError):
            compare({"main": media, "rtmp": media})

    def test_a_gap_unrelated_to_the_comparison_window_remains_a_reported_failure(self):
        base = analyze(regular(), list(range(23)))
        source = regular()
        source[0] = (0, -0.068)
        affected = analyze(source, list(range(23)))
        with self.assertRaises(ValueError) as failure:
            compare({"main": base, "rtmp": affected, "rtmps": base, "srt": base})
        text = str(failure.exception)
        self.assertIn("'gap_source_ids': (0, 1)", text)
        self.assertIn("'gap_in_overlap': False", text)
        self.assertIn("'overlap_max_gap_ms': 33.333", text)
        self.assertIn("'srt':", text)

    def test_flv_uses_one_time_origin_for_presentation_and_decode_timestamps(self):
        from markers import flv_cadence

        # These are the first seven presentation timestamps in the captured RTMPS stream.
        incorrect = [66, 99, 132, 166, 199, 232, 267]
        with self.assertRaises(ValueError):
            flv_cadence([b - a for a, b in zip(incorrect, incorrect[1:])])
        flv_cadence([33, 34, 33, 33, 34, 33, 66, 67, 100])
        for gap in (0, 32, 35, 65, 68, 101):
            with self.assertRaises(ValueError):
                flv_cadence([gap])

    def test_timestamp_quantization_keeps_the_exact_100ms_limit_inclusive(self):
        samples = regular()
        samples = [(n, t + (0.1 - 1.0 / 30 if n >= 91 else 0.0)) for n, t in samples]
        # Shift the pulse clock along with the picture. The step must remain exactly 100 ms.
        audio = [n + (0.1 - 1.0 / 30 if n >= 4 else 0.0) for n in range(23)]
        clip = analyze(samples, audio)
        self.assertEqual(clip.max_gap_ms, 100.0)
        self.assertEqual(compare({"main": clip, "healthy": clip})["main"]["max_gap_ms"], 100.0)

    def test_gaps_report_the_pair_of_source_frames_in_the_shared_interval(self):
        source = regular()
        source[199] = (199, source[199][1] - 0.014)
        same = analyze(source, list(range(23)))
        reports = compare({"main": same, "healthy": same})
        self.assertEqual(reports["healthy"]["gap_source_ids"], (199, 200))
        self.assertTrue(reports["healthy"]["gap_in_overlap"])
        self.assertEqual(reports["healthy"]["overlap_max_gap_ms"], 47.333)

    def test_added_losses_are_distinct_from_source_cadence(self):
        samples = [(n if n != 91 else 90, t) for n, t in regular()]
        base = analyze(samples, list(range(23)))
        same = analyze(samples[40:-55], list(range(23)))
        self.assertEqual(compare({"main": base, "srt": same})["srt"]["missing_vs_main"], 0)
        other = analyze(samples[:200] + samples[201:], list(range(23)))
        with self.assertRaises(ValueError):
            compare({"main": base, "srt": other})
        with self.assertRaises(ValueError):
            compare({"main": base, "srt": replace(same, max_gap_ms=300)})

    def test_looped_segments_align_across_the_64_second_boundary(self):
        samples = [((1890 + i) % 1920, i / 30) for i in range(300)]
        pulses = list(range(10))
        with self.assertRaises(ValueError):
            analyze(samples, pulses)
        before = analyze(samples, pulses, looped=True)
        after = analyze([(i, i / 30) for i in range(300)], pulses, looped=True)
        checked = compare({"main": before, "healthy": after}, looped=True)
        self.assertEqual(checked["healthy"]["missing_vs_main"], 0)
        self.assertEqual(checked["main"]["frames"], checked["healthy"]["frames"])
        self.assertGreater(checked["healthy"]["frames"], 180)
        with self.assertRaises(ValueError):
            compare(
                {
                    "main": before,
                    "healthy": replace(after, numbers=after.numbers[:92] + after.numbers[93:]),
                },
                looped=True,
            )

    def test_a_backward_step_away_from_the_source_boundary_is_still_an_error(self):
        discontinuity = regular()
        discontinuity[201] = (199, 201 / 30)
        with self.assertRaises(ValueError):
            analyze(discontinuity, list(range(23)), looped=True)
        discontinuity[201] = (0, 201 / 30)
        with self.assertRaises(ValueError):
            analyze(discontinuity, list(range(23)), looped=True)

    def test_real_ffmpeg_source_decodes_to_the_known_clock(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "signal.mkv"
            fixture(path, 8)
            clip = inspect_media(path)
            self.assertLessEqual(clip.offset_p95_ms, 3)
            self.assertEqual(clip.numbers, tuple(range(240)))
