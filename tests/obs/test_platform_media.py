"""Exercise multi-destination trace checks without requiring GPU access on hosted runners."""

from contextlib import redirect_stdout
import io
import unittest

from platform_media import PROFILES, profiles_for


def encoder(rate, gop, bframes, preset, tuning, aq):
    return f"""
    rate_control: cbr
    bitrate: {rate}
    keyint: {gop}
    preset: {preset}
    tuning: {tuning}
    multipass: disabled
    b-frames: {bframes}
    lookahead: false
    aq: {aq}
    """


class PlatformStreams(unittest.TestCase):
    def test_distinct_outputs_share_the_program_but_have_independent_budgets(self):
        profiles = profiles_for("platforms")
        self.assertEqual([(p.width, p.height, p.fps) for p in profiles], [(1920, 1080, 60)] * 4)
        self.assertEqual({p.platform for p in profiles}, {"chzzk", "cime", "twitch", "youtube"})
        self.assertEqual(sum(p.video + p.audio for p in profiles), 40236)
        self.assertEqual(profiles_for("handoff"), ())
        self.assertEqual(profiles_for("twitch-25"), (PROFILES["twitch-25"],))

    def test_concurrent_encoders_are_identified_by_video_rate_not_log_order(self):
        log = encoder(8000, 60, 0, "p4", "ull", "true")
        log += encoder(6000, 120, 2, "p5", "hq", "false")
        log += "audio bitrate: 96, sample rate: 48000"
        with redirect_stdout(io.StringIO()):
            PROFILES["twitch"].check_encoder(log)
            PROFILES["chzzk"].check_encoder(log)
            with self.assertRaises(AssertionError):
                PROFILES["twitch"].check_encoder(log.replace("keyint: 120", "keyint: 60"))
            with self.assertRaises(AssertionError):
                PROFILES["youtube"].check_encoder(log)
