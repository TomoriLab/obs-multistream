use std::time::Duration;

use super::retry::{Failure, RetryPolicy};

/// Continuous live uptime required before clearing the automatic retry budget.
const STABLE_UPTIME: Duration = Duration::from_secs(60);

/// Public lifecycle state of a single streaming destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Starting,
    Live,
    Stopping,
    RetryWait { due: Duration },
    Failed(Failure),
}

/// Inputs that drive destination lifecycle transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Start,
    Stop,
    Started(u64),
    Ended(u64, Failure),
    Drained(u64),
    Tick,
}

/// Commands emitted for the external runtime orchestrator to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Begin(u64),
    Stop(u64),
    Drain(u64),
}

/// Sticky intent preserved while waiting for the current generation to finish draining.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopReason {
    ManualStop,
    Restart,
    Failed(Failure),
}

/// Internal phase carrying state-specific metadata so invalid combinations cannot be represented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Starting {
        generation: u64,
    },
    Live {
        generation: u64,
        live_since: Duration,
    },
    Stopping {
        generation: u64,
        reason: StopReason,
    },
    RetryWait {
        due: Duration,
    },
    Failed(Failure),
}

/// Pure state machine managing lifecycle transitions and bounded retries for one destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    policy: RetryPolicy,
    phase: Phase,
    attempt: u64,
    attempts_used: u8,
}

impl Controller {
    /// Creates an idle controller configured with `policy`.
    #[must_use]
    pub const fn new(policy: RetryPolicy) -> Self {
        Self {
            policy,
            phase: Phase::Idle,
            attempt: 0,
            attempts_used: 0,
        }
    }

    /// Returns the externally observable lifecycle state.
    #[must_use]
    pub const fn state(&self) -> State {
        match self.phase {
            Phase::Idle => State::Idle,
            Phase::Starting { .. } => State::Starting,
            Phase::Live { .. } => State::Live,
            Phase::Stopping { .. } => State::Stopping,
            Phase::RetryWait { due } => State::RetryWait { due },
            Phase::Failed(failure) => State::Failed(failure),
        }
    }

    /// Returns the highest allocated attempt generation, or `0` before the first start.
    #[must_use]
    pub const fn attempt(&self) -> u64 {
        self.attempt
    }

    /// Returns the number of retries consumed in the current retry cycle.
    #[must_use]
    pub const fn attempts_used(&self) -> u8 {
        self.attempts_used
    }

    /// Processes `event` at monotonic elapsed timestamp `now` and returns any resulting action.
    pub fn on(&mut self, event: Event, now: Duration) -> Option<Action> {
        match (self.phase, event) {
            (Phase::Idle | Phase::Failed(_), Event::Start) => self.begin_attempt(0),

            (Phase::Starting { generation }, Event::Started(g)) if g == generation => {
                self.phase = Phase::Live {
                    generation,
                    live_since: now,
                };
                None
            }

            (Phase::Starting { generation } | Phase::Live { generation, .. }, Event::Stop) => {
                self.phase = Phase::Stopping {
                    generation,
                    reason: StopReason::ManualStop,
                };
                Some(Action::Stop(generation))
            }

            (
                Phase::Starting { generation } | Phase::Live { generation, .. },
                Event::Ended(g, failure),
            ) if g == generation => {
                // Evaluate stable uptime before leaving Live so backoff uses the updated budget.
                self.reset_budget_if_stable(now);
                self.phase = Phase::Stopping {
                    generation,
                    reason: StopReason::Failed(failure),
                };
                Some(Action::Drain(generation))
            }

            (Phase::Live { .. }, Event::Tick) => {
                self.reset_budget_if_stable(now);
                None
            }

            (Phase::Stopping { generation, .. }, Event::Start) => {
                self.phase = Phase::Stopping {
                    generation,
                    reason: StopReason::Restart,
                };
                None
            }

            (Phase::Stopping { generation, .. }, Event::Stop) => {
                self.phase = Phase::Stopping {
                    generation,
                    reason: StopReason::ManualStop,
                };
                None
            }

            (Phase::Stopping { generation, .. }, Event::Started(g)) if g == generation => {
                // Re-issue Stop when a late Started races with an active shutdown.
                Some(Action::Stop(generation))
            }

            (Phase::Stopping { generation, .. }, Event::Ended(g, _)) if g == generation => {
                // Preserve sticky manual stop, restart, or initial failure intent across repeated Ended events.
                Some(Action::Drain(generation))
            }

            (Phase::Stopping { generation, reason }, Event::Drained(g)) if g == generation => {
                self.finish_drain(reason, now)
            }

            (Phase::RetryWait { due }, Event::Start | Event::Tick)
                if event == Event::Start || now >= due =>
            {
                self.begin_attempt(self.attempts_used.saturating_add(1))
            }

            (Phase::RetryWait { .. } | Phase::Failed(_), Event::Stop) => {
                self.enter_idle();
                None
            }

            _ => None,
        }
    }

    fn begin_attempt(&mut self, next_attempts_used: u8) -> Option<Action> {
        // Reject generation overflow rather than saturating and reusing an earlier generation ID.
        let next = self.attempt.checked_add(1)?;
        self.attempt = next;
        self.attempts_used = next_attempts_used;
        self.phase = Phase::Starting { generation: next };
        Some(Action::Begin(next))
    }

    fn finish_drain(&mut self, reason: StopReason, now: Duration) -> Option<Action> {
        match reason {
            StopReason::ManualStop => {
                self.enter_idle();
                None
            }
            StopReason::Restart => self.begin_attempt(0).or_else(|| {
                self.enter_idle();
                None
            }),
            StopReason::Failed(failure) => {
                if let Some(delay) = self.policy.delay(failure, self.attempts_used) {
                    self.phase = Phase::RetryWait {
                        due: now.saturating_add(delay),
                    };
                } else {
                    self.phase = Phase::Failed(failure);
                }
                None
            }
        }
    }

    fn reset_budget_if_stable(&mut self, now: Duration) {
        if let Phase::Live { live_since, .. } = self.phase
            && now.saturating_sub(live_since) >= STABLE_UPTIME
        {
            self.attempts_used = 0;
        }
    }

    fn enter_idle(&mut self) {
        self.attempts_used = 0;
        self.phase = Phase::Idle;
    }
}
