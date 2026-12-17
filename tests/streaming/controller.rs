use std::time::Duration;

use obs_multistream_streaming::{
    Action, Controller, Event, Failure, InvalidRetryLimit, RetryPolicy, State,
};

fn sec(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn adversarial_stop_late_started_and_restart_intent() -> Result<(), InvalidRetryLimit> {
    let mut ctl = Controller::new(RetryPolicy::new(3)?);
    assert_eq!(ctl.state(), State::Idle);
    assert_eq!(ctl.attempt(), 0);
    assert_eq!(ctl.attempts_used(), 0);
    assert_eq!(ctl.on(Event::Stop, sec(0)), None);

    // Duplicate Start while Starting must not allocate another generation.
    assert_eq!(ctl.on(Event::Start, sec(1)), Some(Action::Begin(1)));
    assert_eq!(ctl.state(), State::Starting);
    assert_eq!(ctl.on(Event::Start, sec(1)), None);
    assert_eq!(ctl.attempt(), 1);

    // Stop while Starting enters Stopping; duplicate Stop is idempotent.
    assert_eq!(ctl.on(Event::Stop, sec(2)), Some(Action::Stop(1)));
    assert_eq!(ctl.state(), State::Stopping);
    assert_eq!(ctl.on(Event::Stop, sec(2)), None);

    // Late Started during Stopping must re-issue Stop for the same generation.
    assert_eq!(ctl.on(Event::Started(1), sec(3)), Some(Action::Stop(1)));
    assert_eq!(ctl.state(), State::Stopping);

    // Explicit Start during Stopping defers Begin until Drained, even if Ended arrives first.
    assert_eq!(ctl.on(Event::Start, sec(4)), None);
    assert_eq!(
        ctl.on(Event::Ended(1, Failure::Disconnected), sec(5)),
        Some(Action::Drain(1))
    );
    assert_eq!(ctl.state(), State::Stopping);
    assert_eq!(ctl.on(Event::Drained(1), sec(6)), Some(Action::Begin(2)));
    assert_eq!(ctl.state(), State::Starting);
    assert_eq!(ctl.attempt(), 2);

    // Manual Stop after Start-while-Stopping clears restart intent and prevents auto-retry.
    assert_eq!(ctl.on(Event::Started(2), sec(7)), None);
    assert_eq!(ctl.state(), State::Live);
    assert_eq!(ctl.on(Event::Start, sec(7)), None);
    assert_eq!(ctl.on(Event::Stop, sec(8)), Some(Action::Stop(2)));
    assert_eq!(ctl.on(Event::Start, sec(9)), None);
    assert_eq!(ctl.on(Event::Stop, sec(10)), None);
    assert_eq!(
        ctl.on(Event::Ended(2, Failure::Disconnected), sec(11)),
        Some(Action::Drain(2))
    );
    assert_eq!(ctl.on(Event::Drained(2), sec(12)), None);
    assert_eq!(ctl.state(), State::Idle);
    Ok(())
}

#[test]
fn retry_exhaustion_schedule_and_non_retryable_failures() -> Result<(), InvalidRetryLimit> {
    let mut ctl = Controller::new(RetryPolicy::new(5)?);
    let mut now = sec(0);
    assert_eq!(ctl.on(Event::Start, now), Some(Action::Begin(1)));

    // Five automatic retries follow [2, 4, 8, 16, 30]s (60s total wait, 6 total attempts).
    let mut expected_attempt = 1u64;
    let mut expected_used = 0u8;
    let mut total_wait = 0u64;
    for delay in [2u64, 4, 8, 16, 30] {
        assert_eq!(
            ctl.on(Event::Ended(expected_attempt, Failure::Disconnected), now),
            Some(Action::Drain(expected_attempt))
        );
        assert_eq!(ctl.on(Event::Drained(expected_attempt), now), None);
        let due = now.saturating_add(sec(delay));
        assert_eq!(ctl.state(), State::RetryWait { due });
        now = due;
        total_wait = total_wait.saturating_add(delay);
        expected_attempt = expected_attempt.saturating_add(1);
        expected_used = expected_used.saturating_add(1);
        assert_eq!(
            ctl.on(Event::Tick, now),
            Some(Action::Begin(expected_attempt))
        );
        assert_eq!(ctl.attempt(), expected_attempt);
        assert_eq!(ctl.attempts_used(), expected_used);
    }
    assert_eq!(total_wait, 60);
    assert_eq!(expected_attempt, 6);

    // Exhausting the retry budget transitions to Failed; manual Start resets budget with a new generation.
    assert_eq!(
        ctl.on(Event::Ended(6, Failure::Disconnected), now),
        Some(Action::Drain(6))
    );
    assert_eq!(ctl.on(Event::Drained(6), now), None);
    assert_eq!(ctl.state(), State::Failed(Failure::Disconnected));
    assert_eq!(ctl.attempts_used(), 5);
    assert_eq!(ctl.on(Event::Start, now), Some(Action::Begin(7)));
    assert_eq!(ctl.state(), State::Starting);
    assert_eq!(ctl.attempts_used(), 0);

    // Non-retryable failures fail immediately without entering RetryWait; Stop returns to Idle.
    for failure in [
        Failure::ConnectFailed,
        Failure::InvalidStream,
        Failure::Encoder,
        Failure::Unknown(-1),
    ] {
        let g = ctl.attempt();
        assert_eq!(
            ctl.on(Event::Ended(g, failure), now),
            Some(Action::Drain(g))
        );
        assert_eq!(ctl.on(Event::Drained(g), now), None);
        assert_eq!(ctl.state(), State::Failed(failure));
        assert_eq!(ctl.on(Event::Stop, now), None);
        assert_eq!(ctl.state(), State::Idle);
        assert_eq!(
            ctl.on(Event::Start, now),
            Some(Action::Begin(g.saturating_add(1)))
        );
    }
    Ok(())
}

#[test]
fn immediate_retry_stale_events_and_cancel_during_wait() -> Result<(), InvalidRetryLimit> {
    let mut ctl = Controller::new(RetryPolicy::new(2)?);
    assert_eq!(ctl.on(Event::Start, sec(0)), Some(Action::Begin(1)));
    assert_eq!(
        ctl.on(Event::Ended(1, Failure::Disconnected), sec(1)),
        Some(Action::Drain(1))
    );
    assert_eq!(ctl.on(Event::Drained(1), sec(1)), None);
    assert_eq!(ctl.state(), State::RetryWait { due: sec(3) });

    // Early Tick does nothing; manual Start consumes one retry immediately.
    assert_eq!(ctl.on(Event::Tick, sec(2)), None);
    assert_eq!(ctl.on(Event::Start, sec(2)), Some(Action::Begin(2)));
    assert_eq!(ctl.attempts_used(), 1);

    // Stale events from generation 1 and the superseded timer Tick must be ignored.
    assert_eq!(ctl.on(Event::Tick, sec(3)), None);
    assert_eq!(ctl.on(Event::Started(1), sec(3)), None);
    assert_eq!(ctl.on(Event::Ended(1, Failure::Disconnected), sec(3)), None);
    assert_eq!(ctl.on(Event::Drained(1), sec(3)), None);
    assert_eq!(ctl.state(), State::Starting);

    // Stop during RetryWait returns to Idle and invalidates the scheduled retry.
    assert_eq!(
        ctl.on(Event::Ended(2, Failure::Disconnected), sec(4)),
        Some(Action::Drain(2))
    );
    assert_eq!(ctl.on(Event::Drained(2), sec(4)), None);
    assert_eq!(ctl.state(), State::RetryWait { due: sec(8) });
    assert_eq!(ctl.on(Event::Stop, sec(5)), None);
    assert_eq!(ctl.state(), State::Idle);
    assert_eq!(ctl.on(Event::Tick, sec(10)), None);
    assert_eq!(ctl.attempt(), 2);
    Ok(())
}

#[test]
fn stable_uptime_60s_resets_budget_on_tick_and_ended() -> Result<(), InvalidRetryLimit> {
    let mut ctl = Controller::new(RetryPolicy::new(5)?);
    assert_eq!(ctl.on(Event::Start, sec(0)), Some(Action::Begin(1)));
    assert_eq!(
        ctl.on(Event::Ended(1, Failure::Disconnected), sec(1)),
        Some(Action::Drain(1))
    );
    assert_eq!(ctl.on(Event::Drained(1), sec(1)), None);
    assert_eq!(ctl.on(Event::Tick, sec(3)), Some(Action::Begin(2)));
    assert_eq!(ctl.attempts_used(), 1);

    // 59s live retains the retry count; reaching 60s on Tick resets it to zero.
    assert_eq!(ctl.on(Event::Started(2), sec(10)), None);
    assert_eq!(ctl.on(Event::Tick, sec(69)), None);
    assert_eq!(ctl.attempts_used(), 1);
    assert_eq!(ctl.on(Event::Tick, sec(70)), None);
    assert_eq!(ctl.attempts_used(), 0);

    // Disconnecting after 59s keeps the budget used (4s backoff); 60s resets on Ended (2s backoff).
    assert_eq!(
        ctl.on(Event::Ended(2, Failure::Disconnected), sec(71)),
        Some(Action::Drain(2))
    );
    assert_eq!(ctl.on(Event::Drained(2), sec(71)), None);
    assert_eq!(ctl.on(Event::Tick, sec(73)), Some(Action::Begin(3)));
    assert_eq!(ctl.on(Event::Started(3), sec(100)), None);
    assert_eq!(
        ctl.on(Event::Ended(3, Failure::Disconnected), sec(159)),
        Some(Action::Drain(3))
    );
    assert_eq!(ctl.attempts_used(), 1);
    assert_eq!(ctl.on(Event::Drained(3), sec(159)), None);
    assert_eq!(ctl.state(), State::RetryWait { due: sec(163) });

    assert_eq!(ctl.on(Event::Tick, sec(163)), Some(Action::Begin(4)));
    assert_eq!(ctl.on(Event::Started(4), sec(200)), None);
    assert_eq!(
        ctl.on(Event::Ended(4, Failure::Disconnected), sec(260)),
        Some(Action::Drain(4))
    );
    assert_eq!(ctl.attempts_used(), 0);
    assert_eq!(ctl.on(Event::Drained(4), sec(260)), None);
    assert_eq!(ctl.state(), State::RetryWait { due: sec(262) });
    Ok(())
}
