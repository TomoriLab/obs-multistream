//! Reserve repair traffic independently so missing ACKs cannot starve new media.
use std::time::Instant;

// Count bytes in billionths to retain fractional credit between frequent flushes.
const SCALE: u128 = 1_000_000_000;
const IP_UDP: u128 = 48;

pub(super) struct Recovery {
    bytes_per_second: u128,
    capacity: u128,
    available: u128,
    last: Instant,
}

impl Recovery {
    pub(super) fn new(media_kbps: u32, now: Instant) -> Self {
        // Restrict retransmissions to 20% of the target video and audio rate.
        let bytes_per_second = u128::from(media_kbps) * 125 / 5;
        // Allow 100 ms of credit, clamped to 4–32 full-size datagrams.
        let capacity = (bytes_per_second / 10).clamp(4 * 1500, 32 * 1500) * SCALE;
        Self {
            bytes_per_second,
            capacity,
            available: capacity,
            last: now,
        }
    }

    pub(super) fn allow(&mut self, bytes: usize, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last);
        self.last = self.last.max(now);
        self.available = self
            .available
            .saturating_add(elapsed.as_nanos().saturating_mul(self.bytes_per_second))
            .min(self.capacity);
        // Charge IPv6 plus UDP headers conservatively, including on IPv4.
        let cost = (bytes as u128 + IP_UDP) * SCALE;
        if let Some(remaining) = self.available.checked_sub(cost) {
            self.available = remaining;
            true
        } else {
            false
        }
    }
}
