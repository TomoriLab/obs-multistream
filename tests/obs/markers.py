"""Read a synthetic binary frame counter and synchronized flash + tone from decoded media."""

from array import array
from bisect import bisect_left
from collections import Counter
from dataclasses import dataclass, replace
import json
from math import ceil
from statistics import median
import subprocess
import sys

FPS = 30
RATE = 48_000
LOOP_FRAMES = FPS * 64
CELLS = 14
WINDOW = 96  # Two milliseconds of decoded mono PCM at 48 kHz.


@dataclass(frozen=True)
class Analysis:
    numbers: tuple[int, ...]
    offset_p95_ms: float
    offset_median_ms: float
    max_gap_ms: float
    pulses: int
    intervals_ms: tuple[float, ...]


def fixture(path, seconds=64):
    """Keep the clip longer than the active test so absolute frame IDs never wrap."""
    if not 7 <= seconds <= 64:
        raise ValueError("The marker clip must be 7 to 64 seconds long")
    filters = ["drawbox=x=0:y=0:w=896:h=64:color=black:t=fill"]
    for i in range(11):
        filters.append(
            f"drawbox=x={i * 64}:y=0:w=64:h=64:color=white:t=fill:enable='mod(floor(n/{1 << i}),2)'"
        )
    filters.extend(
        [
            "drawbox=x=704:y=0:w=64:h=64:color=white:t=fill:enable='lt(mod(n,30),3)'",
            "drawbox=x=768:y=0:w=64:h=64:color=white:t=fill",
        ]
    )
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-f",
            "lavfi",
            "-i",
            f"testsrc2=s=1280x720:r=30:d={seconds}",
            "-f",
            "lavfi",
            "-i",
            f"aevalsrc='0.69*sin(2*PI*440*t)*lt(mod(t,1),0.1)':s=48000:d={seconds}",
            "-vf",
            ",".join(filters),
            "-c:v",
            "libx264",
            "-threads",
            "3",
            "-preset",
            "ultrafast",
            "-c:a",
            "pcm_s16le",
            "-ac",
            "2",
            str(path),
        ],
        timeout=60,
        check=True,
    )


def decode_strip(strip):
    if len(strip) != CELLS or strip[12] < 192 or strip[13] > 64:
        raise ValueError("Missing calibration cells")
    if any(64 < value < 192 for value in strip):
        raise ValueError("Ambiguous frame marker")
    frame = sum(1 << bit for bit, value in enumerate(strip[:11]) if value > 127)
    if (strip[11] > 127) != (frame % FPS < 3) or frame >= LOOP_FRAMES:
        raise ValueError("Flash does not match the source frame number")
    return frame


def unwrap_ids(samples):
    """Continue the known 64-second fixture sequence only at its actual rollover."""
    result = []
    base = 0
    previous = None
    for raw, at in samples:
        if previous is not None and raw < previous:
            if previous < LOOP_FRAMES - 3 or raw >= 3:
                raise ValueError("Unexpected source clock reset")
            base += LOOP_FRAMES
        result.append((base + raw, at))
        previous = raw
    return result


def analyze(samples, tones, *, looped=False):
    if looped:
        samples = unwrap_ids(samples)
    if len(samples) < 5 * FPS or not tones:
        raise ValueError("Insufficient simultaneous media")
    gaps = []
    offsets = []
    for (previous, start), (number, at) in zip(samples, samples[1:]):
        if previous > number or start >= at:
            raise ValueError("Non-monotonic source or media clock")
        # Keep ffprobe's microsecond precision so floating-point cancellation cannot
        # turn an exact 100 ms boundary into a false failure.
        gaps.append(round((at - start) * 1_000_000) / 1_000)
        # Each flash begins at a whole second. Do not pair a clipped edge with a previous pulse.
        if previous // FPS == number // FPS or number % FPS >= 3:
            continue
        if at - samples[0][1] < 0.2 or samples[-1][1] - at < 0.2:
            continue
        pos = bisect_left(tones, at)
        nearby = tones[max(0, pos - 1) : pos + 1]
        nearest = min(nearby, key=lambda t: abs(t - at))
        offset = round((nearest - at) * 1_000_000) / 1_000
        if abs(offset) > 250:
            raise ValueError("Missing synchronized audio pulse")
        offsets.append(offset)
    if len(offsets) < max(4, int(samples[-1][1] - samples[0][1]) - 2):
        raise ValueError("Missing video flashes")
    absolute = sorted(map(abs, offsets))
    return Analysis(
        tuple(n for n, _ in samples),
        absolute[ceil(0.95 * len(absolute)) - 1],
        median(offsets),
        max(gaps),
        len(offsets),
        tuple(gaps),
    )


def inspect_media(path, *, looped=False):
    def read(*args):
        return subprocess.check_output(args, timeout=55)

    entries = json.loads(
        read(
            "ffprobe",
            "-v",
            "error",
            "-show_frames",
            "-show_entries",
            "frame=media_type,best_effort_timestamp_time,nb_samples",
            "-of",
            "json",
            str(path),
        )
    )["frames"]
    video = [
        float(frame["best_effort_timestamp_time"])
        for frame in entries
        if frame["media_type"] == "video"
    ]
    audio = [
        (float(frame["best_effort_timestamp_time"]), int(frame["nb_samples"]))
        for frame in entries
        if frame["media_type"] == "audio"
    ]
    base = ["ffmpeg", "-v", "error", "-nostdin", "-xerror", "-threads", "2", "-i", str(path)]
    strips = read(
        *base,
        "-map",
        "0:v:0",
        "-vf",
        "crop=896:64:0:0,scale=14:1:flags=area,format=gray",
        "-fps_mode",
        "passthrough",
        "-c:v",
        "rawvideo",
        "-threads",
        "1",
        "-f",
        "rawvideo",
        "-",
    )
    if len(strips) != CELLS * len(video):
        raise ValueError("Video probe differs from actual frame count")
    samples = [(decode_strip(strips[i * CELLS : (i + 1) * CELLS]), pts) for i, pts in enumerate(video)]
    pcm = array("h", read(*base, "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"))
    if sys.byteorder != "little":
        pcm.byteswap()
    if len(pcm) != sum(length for _, length in audio):
        raise ValueError("Audio probe differs from decoded sample count")
    tones = []
    cursor = 0
    last = -1.0
    for at, length in audio:
        for k in range(0, length, WINDOW):
            wave = pcm[cursor + k : cursor + min(k + WINDOW, length)]
            if max(map(abs, wave), default=0) > 2800:
                onset = at + k / RATE
                if onset - last > 0.35:
                    tones.append(onset)
                last = onset
        cursor += length
    return analyze(samples, tones, looped=looped)


def flv_cadence(intervals_ms):
    """An interval of N 30 fps ticks must occupy floor or ceil of N * 1000/30 ms."""
    for index, gap in enumerate(intervals_ms):
        ticks = round(gap * FPS / 1000)
        floor, remainder = divmod(ticks * 1000, FPS)
        if ticks < 1 or gap not in (floor, floor + int(remainder != 0)):
            raise ValueError(f"Off-grid FLV timestamp at frame {index}: {gap} ms for {ticks} ticks")


def compare(receivers, *, looped=False):
    """Compare identical source intervals without mistaking a late join for lost frames."""
    if "main" not in receivers or len(receivers) < 2:
        raise ValueError("A primary receiver and an additional receiver are required")
    if looped:
        # Simultaneously captured rings may start on opposite sides of the same fixture wrap.
        first = receivers["main"].numbers[0]

        def align(clip):
            rounds = (first - clip.numbers[0] + LOOP_FRAMES // 2) // LOOP_FRAMES
            return replace(clip, numbers=tuple(n + rounds * LOOP_FRAMES for n in clip.numbers))

        receivers = {name: align(clip) for name, clip in receivers.items()}
    start = max(stream.numbers[0] for stream in receivers.values()) + FPS
    end = min(stream.numbers[-1] for stream in receivers.values()) - FPS
    if end - start < 3 * FPS:
        raise ValueError("Not enough shared source time")

    def coverage(clip):
        return Counter(n for n in clip.numbers if start <= n <= end)

    baseline = coverage(receivers["main"])
    reports = {}
    violations = []
    for name, clip in receivers.items():
        present = coverage(clip)
        missing = (baseline - present).total()
        gap_index = max(range(len(clip.intervals_ms)), key=clip.intervals_ms.__getitem__)
        first, second = clip.numbers[gap_index : gap_index + 2]
        common_gaps = [
            delta
            for a, b, delta in zip(clip.numbers[:-1], clip.numbers[1:], clip.intervals_ms, strict=True)
            if start <= a and b <= end
        ]
        reports[name] = dict(
            frames=present.total(),
            source_range=(clip.numbers[0], clip.numbers[-1]),
            comparison_range=(start, end),
            gap_source_ids=(first, second),
            gap_index=gap_index,
            gap_in_overlap=start <= first and second <= end,
            overlap_max_gap_ms=round(max(common_gaps, default=0), 3),
            intervals_ms=dict(sorted(Counter(clip.intervals_ms).items())),
            missing_vs_main=missing,
            source_duplicates=present.total() - len(present),
            distinct_ids=len(present),
            pulses=clip.pulses,
            offset_median_ms=round(clip.offset_median_ms, 3),
            offset_p95_ms=round(clip.offset_p95_ms, 3),
            max_gap_ms=round(clip.max_gap_ms, 3),
        )
        if missing * 1000 > baseline.total() or clip.offset_p95_ms > 50 or clip.max_gap_ms > 100:
            violations.append(name)
    for label in ("rtmp", "rtmps"):
        if label in receivers:
            try:
                flv_cadence(receivers[label].intervals_ms)
            except ValueError as error:
                violations.append(f"{label}: {error}")
    if violations:
        # Keep the full-clip limit, including startup and shutdown, and report every receiver.
        raise ValueError(f"Media continuity threshold failed for {violations}: {reports}")
    return reports
