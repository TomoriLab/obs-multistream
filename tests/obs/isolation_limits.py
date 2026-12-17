"""Deterministic rate limiting and bridge flow-gap helpers for ST-01 isolation."""

import math

# 10% of the synthetic 3,000 + 128 kbit/s stream bitrate (391,000 bytes/s).
SLOW_BYTES_PER_SECOND = ((3000 + 128) * 1000 // 8) // 10


class Bucket:
    """Monotonic token bucket for RTMP(S) throttled reads and SRT forwarding."""

    __slots__ = ("limit_per_s", "burst", "_credit", "_updated")

    def __init__(self, limit_per_s: float, now: float, burst: int = 4096) -> None:
        if not math.isfinite(limit_per_s) or limit_per_s <= 0.0:
            raise ValueError("limit_per_s must be positive and finite")
        if not math.isfinite(now):
            raise ValueError("now must be finite")
        if burst <= 0:
            raise ValueError("burst must be positive")
        self.limit_per_s = float(limit_per_s)
        self.burst = int(burst)
        self._credit = float(self.burst)
        self._updated = float(now)

    def _refill(self, now: float) -> None:
        if not math.isfinite(now):
            raise ValueError("now must be finite")
        if now > self._updated:
            elapsed = now - self._updated
            self._credit = min(
                float(self.burst),
                self._credit + elapsed * self.limit_per_s,
            )
            self._updated = float(now)

    def available(self, now: float) -> int:
        self._refill(now)
        return int(self._credit)

    def spend(self, size: int, now: float) -> bool:
        if size < 0:
            raise ValueError("size must be non-negative")
        self._refill(now)
        if size > int(self._credit):
            return False
        self._credit -= size
        return True


class FlowGap:
    """Track byte throughput and peak interarrival gaps on a healthy TCP bridge."""

    __slots__ = ("limit", "positive_bytes", "last", "max_gap", "_started")

    def __init__(self, limit: float = 2.0) -> None:
        if not math.isfinite(limit) or limit <= 0.0:
            raise ValueError("limit must be positive and finite")
        self.limit = float(limit)
        self.positive_bytes = 0
        self.last: float | None = None
        self.max_gap = 0.0
        self._started: float | None = None

    def observe(self, now: float, size: int) -> None:
        if not math.isfinite(now):
            raise ValueError("now must be finite")
        if self._started is None:
            self._started = float(now)
        if size <= 0:
            return
        if self.last is None:
            gap = now - self._started
            if gap > self.max_gap:
                self.max_gap = gap
            self.last = float(now)
        elif now > self.last:
            gap = now - self.last
            if gap > self.max_gap:
                self.max_gap = gap
            self.last = float(now)
        self.positive_bytes += size

    def check(self, now: float) -> None:
        if not math.isfinite(now):
            raise ValueError("now must be finite")
        if self._started is None:
            self._started = float(now)
        if self.last is None:
            elapsed = now - self._started
            if elapsed > self.limit:
                raise RuntimeError(f"no data received for {elapsed:.3f}s (limit {self.limit:.3f}s)")
            return
        if self.max_gap > self.limit:
            raise RuntimeError(
                f"peak interarrival gap {self.max_gap:.3f}s exceeded limit {self.limit:.3f}s"
            )
        trailing = now - self.last
        if trailing > self.limit:
            raise RuntimeError(f"no data for {trailing:.3f}s (limit {self.limit:.3f}s)")
