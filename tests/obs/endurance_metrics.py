"""Bounded FFmpeg progress and /proc sampling for the isolated OBS endurance test."""

from collections import deque
from dataclasses import dataclass
import os
from pathlib import Path
from statistics import median

_MAX_LINE_BYTES = 4096


@dataclass(frozen=True, slots=True)
class ProcessSample:
    ticks: int
    rss_kib: int
    handles: int
    threads: int


def sample_process(pid: int) -> ProcessSample:
    proc = Path("/proc") / str(pid)
    stat = (proc / "stat").read_text(encoding="utf-8")
    # Locate the last ')' because comm may contain spaces or parentheses.
    close = stat.rfind(")")
    fields = stat[close + 1 :].split() if close != -1 else []
    if len(fields) <= 12:
        raise RuntimeError(f"malformed /proc/{pid}/stat")
    rss_kib = threads = 0
    for line in (proc / "status").read_text(encoding="utf-8").splitlines():
        if line.startswith("VmRSS:"):
            rss_kib = int(line.split()[1])
        elif line.startswith("Threads:"):
            threads = int(line.split()[1])
    handles = len(os.listdir(proc / "fd"))
    return ProcessSample(int(fields[11]) + int(fields[12]), rss_kib, handles, threads)


def cpu_percent(
    previous: ProcessSample, current: ProcessSample, elapsed: float, clock_ticks: int
) -> float:
    if elapsed <= 0.0 or clock_ticks <= 0:
        raise ValueError("elapsed and clock_ticks must be positive")
    delta = current.ticks - previous.ticks
    return 0.0 if delta <= 0 else (delta / (elapsed * clock_ticks)) * 100.0


class Progress:
    __slots__ = (
        "frame",
        "media_us",
        "updated",
        "reports",
        "max_lag",
        "_buffer",
        "_pending_frame",
        "_pending_media_us",
        "_started",
        "_frame_updated",
        "_media_updated",
        "_base_wall",
        "_base_media_us",
    )

    def __init__(self) -> None:
        self.frame = self.media_us = self.reports = self._base_media_us = 0
        self.updated = self.max_lag = self._frame_updated = self._media_updated = self._base_wall = 0.0
        self._buffer = bytearray()
        self._pending_frame: int | None = None
        self._pending_media_us: int | None = None
        self._started: float | None = None

    def feed(self, data: bytes, now: float) -> None:
        self._started = now if self._started is None else self._started
        start = 0
        while (newline := data.find(b"\n", start)) != -1:
            part = data[start:newline]
            if len(self._buffer) + len(part) > _MAX_LINE_BYTES:
                self._buffer.clear()
                raise RuntimeError("progress line exceeds 4096 bytes")
            line = bytes(self._buffer + part) if self._buffer else part
            self._buffer.clear()
            self._parse_line(line, now)
            start = newline + 1
        if len(self._buffer) + len(data) - start > _MAX_LINE_BYTES:
            self._buffer.clear()
            raise RuntimeError("progress line exceeds 4096 bytes")
        self._buffer.extend(data[start:])

    def check(self, now: float, timeout: float) -> None:
        if self.reports == 0:
            self._started = now if self._started is None else self._started
            if now - self._started > timeout:
                raise RuntimeError("no progress before timeout")
        elif now - self._frame_updated > timeout or now - self._media_updated > timeout:
            # Fail when either frame count or media timestamp stalls independently.
            raise RuntimeError("progress stalled")

    def _parse_line(self, line: bytes, now: float) -> None:
        key, sep, value = line.rstrip(b"\r").partition(b"=")
        if not sep:
            return
        key, value = key.strip(), value.strip()
        if key in (b"frame", b"out_time_us"):
            try:
                parsed = int(value)
            except ValueError:
                return
            if key == b"frame":
                self._pending_frame = parsed
            else:
                self._pending_media_us = parsed
        elif key == b"progress" and value in (b"continue", b"end"):
            self._commit(now)

    def _commit(self, now: float) -> None:
        frame, media_us = self._pending_frame, self._pending_media_us
        self._pending_frame = self._pending_media_us = None
        if frame is None or media_us is None or (self.reports == 0 and (frame < 0 or media_us < 0)):
            return
        if self.reports == 0:
            self._frame_updated = self._media_updated = self._base_wall = now
            self._base_media_us = media_us
        else:
            if media_us < self.media_us or frame < self.frame:
                raise RuntimeError("nonmonotonic progress")
            if frame > self.frame:
                self._frame_updated = now
            if media_us > self.media_us:
                self._media_updated = now
            lag = (now - self._base_wall) - (media_us - self._base_media_us) / 1_000_000.0
            self.max_lag = max(self.max_lag, lag)
        self.frame, self.media_us = frame, media_us
        self.updated = min(self._frame_updated, self._media_updated)
        self.reports += 1


class ResourceWindows:
    """Compare bounded, 30-minute OBS median samples after ten minutes of warm-up."""

    def __init__(self):
        self.next_at = 600
        self.initial = []
        self.tail = deque(maxlen=60)

    def add(self, elapsed, sample):
        if elapsed < self.next_at:
            return
        self.next_at = elapsed + 30
        if len(self.initial) < 60:
            self.initial.append(sample)
        else:
            self.tail.append(sample)

    def delta(self):
        if len(self.tail) < 60:
            return None
        return {
            name: median(getattr(item, name) for item in self.tail)
            - median(getattr(item, name) for item in self.initial)
            for name in ("rss_kib", "handles", "threads")
        }

    def check(self):
        delta = self.delta()
        if delta and (delta["rss_kib"] > 32 * 1024 or delta["handles"] > 8 or delta["threads"] > 8):
            raise RuntimeError(f"Observed sustained resource growth: {delta}")


class Telemetry:
    def __init__(self, pids):
        self.pids = pids
        self.previous = None
        self.observed = None
        self.windows = ResourceWindows()
        self.peak_rss = 0
        self.peak_fds = 0

    def sample(self, now):
        current = {name: sample_process(pid) for name, pid in self.pids.items()}
        obs = current["obs"]
        self.peak_rss = max(self.peak_rss, obs.rss_kib)
        self.peak_fds = max(self.peak_fds, obs.handles)
        samples = {}
        for name, item in current.items():
            cpu = (
                None
                if self.observed is None
                else round(
                    cpu_percent(
                        self.previous[name], item, now - self.observed, os.sysconf("SC_CLK_TCK")
                    ),
                    2,
                )
            )
            samples[name] = dict(
                pid=self.pids[name],
                cpu=cpu,
                rss_kib=item.rss_kib,
                fds=item.handles,
                threads=item.threads,
            )
        self.observed = now
        self.previous = current
        return samples
