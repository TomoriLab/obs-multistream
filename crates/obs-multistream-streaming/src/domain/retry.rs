use std::error::Error;
use std::fmt;
use std::time::Duration;

const BACKOFF_SCHEDULE_SECS: [u64; 5] = [2, 4, 8, 16, 30];

/// Failure categories reported by a streaming output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    /// An established stream dropped unexpectedly.
    Disconnected,
    /// Initial connection setup failed.
    ConnectFailed,
    /// The stream target, key, or protocol header was rejected.
    InvalidStream,
    /// This request exceeds the operator's video session or upload limit.
    Capacity,
    /// The media encoder reported a failure.
    Encoder,
    /// This output exceeded its bounded backlog. Do not amplify it by reconnecting.
    Congested,
    /// A transport exceeded a progress deadline.
    Stalled,
    /// An unrecognized status code from the underlying output.
    Unknown(i32),
}

/// Error returned when a requested retry limit exceeds the supported schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidRetryLimit {
    requested: u8,
    max_supported: usize,
}

impl fmt::Display for InvalidRetryLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "retry limit {} exceeds maximum supported limit of {}",
            self.requested, self.max_supported
        )
    }
}

impl Error for InvalidRetryLimit {}

/// Bounded backoff policy for retrying transient streaming disconnections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    limit: u8,
}

impl RetryPolicy {
    /// Creates a retry policy allowing up to `limit` automatic retries.
    pub fn new(limit: u8) -> Result<Self, InvalidRetryLimit> {
        let max_supported = BACKOFF_SCHEDULE_SECS.len();
        if usize::from(limit) > max_supported {
            return Err(InvalidRetryLimit {
                requested: limit,
                max_supported,
            });
        }

        Ok(Self { limit })
    }

    /// Returns the delay before the next retry, or `None` if no retry should occur.
    pub fn delay(&self, failure: Failure, attempts_used: u8) -> Option<Duration> {
        if failure != Failure::Disconnected || attempts_used >= self.limit {
            return None;
        }

        BACKOFF_SCHEDULE_SECS
            .get(usize::from(attempts_used))
            .copied()
            .map(Duration::from_secs)
    }
}
