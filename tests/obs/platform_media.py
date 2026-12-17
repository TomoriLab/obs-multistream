"""Check the encoded media of public profiles against a local TLS ingest."""

from dataclasses import dataclass
import json
import re
import subprocess


@dataclass(frozen=True)
class Profile:
    platform: str
    height: int
    fps: int
    video: int
    audio: int
    interval: int
    bframes: int
    tuning: str = "standard"
    divisor: int = 1

    @property
    def width(self):
        return self.height * 16 // 9

    def configure_source(self, basic):
        basic.write_text(
            basic.read_text()
            .replace("1280", str(self.width))
            .replace("720", str(self.height))
            .replace("FPSCommon=30\nFPSType=0", f"FPSInt={self.fps}\nFPSType=1")
        )

    def configure_target(self, target):
        target["platform"] = self.platform
        target["encoding"].update(
            width=self.width,
            height=self.height,
            video_kbps=self.video,
            audio_kbps=self.audio,
            keyframe_sec=self.interval,
            b_frames=self.bframes,
            fps_divisor=self.divisor,
            encoder="nvenc",
            nvenc_tuning=self.tuning,
        )

    def check_media(self, path, streams):
        audio = next(t for t in streams if t["codec_name"] == "aac")
        video = next(t for t in streams if t["codec_name"] == "h264")
        assert audio["channels"] == 2 and audio["sample_rate"] == "48000"
        assert audio["profile"] == "LC" and video["profile"] == "High"
        payload = subprocess.check_output(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_entries",
                "packet=codec_type,pts_time,flags,size",
                "-of",
                "json",
                str(path),
            ],
            timeout=12,
        )
        packets = json.loads(payload)["packets"]
        frames = [p for p in packets if p["codec_type"] == "video"]
        keys = [float(p["pts_time"]) for p in frames if "K" in p["flags"]]
        times = [float(p["pts_time"]) for p in frames]
        observed = (len(frames) - 1) / (max(times) - min(times))
        audio_packets = [p for p in packets if p["codec_type"] == "audio"]
        # AAC-LC at 48 kHz uses 1024 samples per access unit. Verify actual packet payloads.
        kbps = sum(int(p["size"]) for p in audio_packets) * 8 * 48 / (len(audio_packets) * 1024)
        print(
            "Media",
            self.platform,
            "frames/s",
            round(observed, 2),
            "AAC kbps",
            round(kbps, 1),
            "keyframes",
            keys,
            flush=True,
        )
        assert len(keys) >= 3 and all(abs(q - p - self.interval) < 0.08 for p, q in zip(keys, keys[1:]))
        assert abs(observed / (self.fps / self.divisor) - 1) < 0.035
        assert 0.85 <= kbps / self.audio <= 1.15

    def check_encoder(self, log):
        # Extract the NVENC block as a unit so subsequent audio settings cannot mask a bad rate.
        blocks = re.finditer(r"rate_control:\s+\S+.*?aq:\s+\S+", log, re.DOTALL)
        block = next((b for b in blocks if re.search(rf"\bbitrate:\s+{self.video}\b", b.group())), None)
        assert block, f"Missing NVENC configuration for {self.platform}"
        fields = dict(
            re.findall(
                r"\b(rate_control|bitrate|preset|multipass|keyint|tuning|lookahead|aq|b-frames):\s+(\S+)",
                block.group(),
            )
        )
        print("NVENC controls", fields, flush=True)
        assert fields["rate_control"].lower() == "cbr"
        assert fields["bitrate"] == str(self.video)
        assert fields["preset"] == {"standard": "p4", "p5": "p5", "p6": "p6"}[self.tuning]
        assert fields["keyint"] == str(self.interval * self.fps // self.divisor)
        assert fields["b-frames"] == str(self.bframes)
        assert fields["tuning"] == ("ull" if self.platform == "chzzk" else "hq")
        assert fields["aq"] == ("true" if self.tuning == "standard" else "false")
        assert fields["multipass"] == ("qres" if self.tuning == "p6" else "disabled")
        assert fields["lookahead"] == ("true" if self.tuning == "p6" else "false")


PROFILES = {
    "cime-premium": Profile("cime", 1080, 60, 8500, 320, 1, 2),
    "cime-uhd-stable": Profile("cime", 2160, 60, 25000, 320, 1, 0, "p5"),
    "cime-uhd-balanced": Profile("cime", 2160, 60, 28000, 320, 1, 2, "p6"),
    "cime-uhd": Profile("cime", 2160, 60, 32000, 320, 1, 2, "p6"),
    "cime-uhd-max": Profile("cime", 2160, 60, 35000, 320, 1, 2, "p6"),
    "chzzk": Profile("chzzk", 1080, 60, 8000, 192, 1, 0),
    "youtube": Profile("youtube", 1080, 60, 17000, 128, 2, 2),
    "twitch": Profile("twitch", 1080, 60, 6000, 96, 2, 2, "p5"),
    "twitch-50": Profile("twitch", 720, 50, 4500, 96, 2, 2, "p5"),
    "twitch-25": Profile("twitch", 720, 50, 3000, 96, 2, 2, "p5", divisor=2),
}


def profiles_for(scenario):
    if scenario == "platforms":
        return tuple(PROFILES[name] for name in ("chzzk", "youtube", "twitch", "cime-premium"))
    if scenario == "twitch-youtube":
        return PROFILES["twitch"], PROFILES["youtube"]
    return (PROFILES[scenario],) if scenario in PROFILES else ()
