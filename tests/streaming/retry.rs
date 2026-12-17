#![allow(clippy::expect_used)]

use obs_multistream_streaming::{Failure, RetryPolicy};
use std::time::Duration;

#[test]
fn disconnected_uses_bounded_backoff_totaling_sixty_seconds() {
    let policy = RetryPolicy::new(5).expect("limit of 5 retries should be valid");
    let expected_schedule: [(u8, u64); 5] = [(0, 2), (1, 4), (2, 8), (3, 16), (4, 30)];

    let mut total_wait = Duration::ZERO;
    for (attempts_used, expected_secs) in expected_schedule {
        let delay = policy.delay(Failure::Disconnected, attempts_used);
        assert_eq!(delay, Some(Duration::from_secs(expected_secs)));
        total_wait += delay.expect("retry within limit should return a delay");
    }

    assert_eq!(total_wait, Duration::from_secs(60));
}

#[test]
fn disconnected_returns_none_once_retry_limit_is_exhausted() {
    let policy = RetryPolicy::new(5).expect("limit of 5 retries should be valid");

    for attempts_used in [5, 6, u8::MAX] {
        assert_eq!(policy.delay(Failure::Disconnected, attempts_used), None);
    }
}

#[test]
fn policy_enforces_valid_and_invalid_retry_limit_boundaries() {
    assert!(RetryPolicy::new(6).is_err());
    assert!(RetryPolicy::new(u8::MAX).is_err());

    let zero_retries = RetryPolicy::new(0).expect("limit of 0 retries should be valid");
    assert_eq!(zero_retries.delay(Failure::Disconnected, 0), None);
    assert_eq!(zero_retries.delay(Failure::Disconnected, u8::MAX), None);

    let single_retry = RetryPolicy::new(1).expect("limit of 1 retry should be valid");
    assert_eq!(
        single_retry.delay(Failure::Disconnected, 0),
        Some(Duration::from_secs(2))
    );
    assert_eq!(single_retry.delay(Failure::Disconnected, 1), None);
    assert_eq!(single_retry.delay(Failure::Disconnected, u8::MAX), None);

    let max_retries = RetryPolicy::new(5).expect("limit of 5 retries should be valid");
    assert_eq!(
        max_retries.delay(Failure::Disconnected, 4),
        Some(Duration::from_secs(30))
    );
    assert_eq!(max_retries.delay(Failure::Disconnected, 5), None);
}

#[test]
fn ambiguous_and_non_retryable_failures_never_schedule_retries() {
    let policy = RetryPolicy::new(5).expect("limit of 5 retries should be valid");

    // Connection, stream/header, encoder, and unknown status codes may represent
    // authentication, TLS, or configuration errors and must not trigger automatic retries.
    for attempts_used in [0, 1, 4, 5, u8::MAX] {
        let non_retryable = [
            Failure::Capacity,
            Failure::ConnectFailed,
            Failure::InvalidStream,
            Failure::Encoder,
            Failure::Unknown(0),
            Failure::Unknown(-1),
            Failure::Unknown(i32::MIN),
            Failure::Unknown(i32::MAX),
        ];

        for failure in non_retryable {
            assert_eq!(policy.delay(failure, attempts_used), None);
        }
    }
}
