#![allow(clippy::expect_used)]
use obs_multistream_credentials::Secret;
use obs_multistream_destinations::{Protocol, Target};
use obs_multistream_plugin::application::{Approval, Rate, valid_secret};
use std::time::Duration;

#[path = "../fixtures/credentials.rs"]
mod synthetic;

#[test]
fn late_approvals_do_not_cross_global_stop_profile_or_config_boundaries() {
    let issued = Approval {
        epoch: 1,
        serial: 9,
        revision: 5,
    };
    assert!(issued.matches(1, 9, 5));
    assert!(!issued.matches(2, 9, 5));
    assert!(!issued.matches(1, 10, 5));
    assert!(!issued.matches(1, 9, 6));
}

#[test]
fn first_sample_counter_rollover_and_same_timestamp_have_no_rate() {
    let mut meter = Rate::default();
    let time = Duration::from_secs;
    assert_eq!(meter.sample(time(1), 1_000), None);
    assert_eq!(meter.sample(time(3), 1_001_000), Some(4000));
    assert_eq!(meter.sample(time(4), 5), None);
    assert_eq!(meter.sample(time(4), 10), None);
    assert_eq!(
        meter.sample(time(5), u64::MAX),
        Some(147_573_952_589_676_412)
    );
}

#[test]
fn no_raw_or_encoded_control_characters_in_rtmp_keys() {
    let rt = Target::default();
    let mut playpath = synthetic::credentials(20, 0);
    playpath.key.push_str("?token=demo");
    assert!(valid_secret(&rt, &playpath));
    for key in [
        "", " key", "x\r\ny", "key%0A", "key%00", "key%ff%", "key%", "k\0", "a%20b ",
    ] {
        let mut invalid = synthetic::credentials(0, 0);
        invalid.key.push_str(key);
        assert!(!valid_secret(&rt, &invalid));
    }
    assert!(!valid_secret(&rt, &synthetic::credentials(16, 12)));
}

#[test]
fn srt_passphrase_cannot_be_empty_or_silently_ignored() {
    let mut srt = Target {
        protocol: Protocol::Srt,
        ..Target::default()
    };
    for length in [0, 5, 9, 80] {
        assert!(!valid_secret(&srt, &synthetic::credentials(0, length)));
    }
    let mut routed = synthetic::credentials(0, 10);
    routed.key.push_str("#!::r=example,m=publish");
    assert!(valid_secret(&srt, &routed));
    for length in [10, 79] {
        assert!(valid_secret(&srt, &synthetic::credentials(0, length)));
    }
    assert!(valid_secret(&srt, &synthetic::credentials(512, 10)));
    assert!(!valid_secret(&srt, &synthetic::credentials(513, 10)));
    let mut control = synthetic::credentials(0, 10);
    control.password.push('\n');
    assert!(!valid_secret(&srt, &control));
    srt.srt_encrypted = false;
    assert!(valid_secret(&srt, &synthetic::credentials(0, 0)));
    assert!(!valid_secret(&srt, &synthetic::credentials(0, 10)));
}

#[test]
fn delivery_tracking_separates_bursts_backlog_and_stalled_outputs() {
    use obs_multistream_plugin::application::{Pressure, Progress};
    let mut monitor = Progress::default();
    let s = Duration::from_secs;
    assert_eq!(monitor.check(s(0), 0, Some(100)), None);
    assert_eq!(monitor.check(s(1), 100, Some(300)), None);
    assert_eq!(monitor.check(s(2), 150, Some(500)), None);
    assert_eq!(monitor.check(s(3), 200, Some(650)), Some(Pressure::Backlog));
    let mut idle = Progress::default();
    assert_eq!(idle.check(s(0), 0, None), None);
    assert_eq!(idle.check(s(29), 0, None), None);
    assert_eq!(idle.check(s(30), 0, None), Some(Pressure::Startup));
    let mut live = Progress::default();
    assert_eq!(live.check(s(1), 800, None), None);
    assert_eq!(live.check(s(10), 800, None), None);
    assert_eq!(live.check(s(11), 800, None), Some(Pressure::Stall));
    assert_eq!(
        live.check(s(12), 810, Some(20_000_000)),
        Some(Pressure::Backlog)
    );
}

#[test]
fn a_draining_srt_queue_does_not_look_congested_when_it_never_reaches_zero() {
    use obs_multistream_plugin::application::Progress;
    let mut monitor = Progress::default();
    for i in 0..2000 {
        assert_eq!(
            monitor.check(
                Duration::from_millis(i * 200),
                i * 1000,
                Some(i * 1000 + 500)
            ),
            None
        );
    }
}
