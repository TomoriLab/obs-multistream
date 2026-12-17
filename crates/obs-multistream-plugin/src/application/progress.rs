//! Observe progress without synchronizing network I/O with the encoder callback.
use super::buffer::{MAX_AGE, PER_OUTPUT};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressure {
    Startup,
    Stall,
    Backlog,
}

/// Relative time starts at the creation of this single transport attempt.
#[derive(Default)]
pub struct Progress {
    last_progress: Duration,
    written: u64,
    checkpoint: Option<(Duration, u64)>,
}

impl Progress {
    pub fn check(
        &mut self,
        now: Duration,
        written: u64,
        submitted: Option<u64>,
    ) -> Option<Pressure> {
        if self.written != written {
            self.written = written;
            self.last_progress = now;
        }
        if let Some(total) = submitted {
            // A nonempty queue is normal. A marker that does not pass the writer for
            // two seconds is not. Never attempt to inspect a private libobs queue.
            if total.saturating_sub(written) > PER_OUTPUT as u64 {
                return Some(Pressure::Backlog);
            }
            if let Some((since, mark)) = self.checkpoint
                && written < mark
            {
                if now.saturating_sub(since) >= MAX_AGE {
                    return Some(Pressure::Backlog);
                }
            } else {
                self.checkpoint = (total > written).then_some((now, total));
            }
        }
        if written == 0 {
            (now >= Duration::from_secs(30)).then_some(Pressure::Startup)
        } else {
            (now.saturating_sub(self.last_progress) >= Duration::from_secs(10))
                .then_some(Pressure::Stall)
        }
    }
}
