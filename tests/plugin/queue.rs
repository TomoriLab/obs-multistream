#![allow(clippy::expect_used)]
use obs_multistream_plugin::application::buffer::{Budget, Full, MAX_AGE};
use std::time::{Duration, Instant};

#[test]
fn the_queue_holds_reservations_until_the_last_inflight_write_returns() {
    let global = Budget::new(1024);
    let (first, rx) = global.queue(2, 800);
    let (other, out) = global.queue(3, 1000);
    let now = Instant::now();
    first.push(now, 700, "frame").expect("first");
    assert_eq!(first.push(now, 200, "other"), Err(Full));
    assert_eq!(other.push(now, 400, "over-all"), Err(Full));
    other.push(now, 300, "other").expect("other");
    let current = rx.recv().expect("pending");
    assert_eq!(current.value, "frame");
    assert_eq!(global.bytes(), 1000);
    drop(current);
    assert_eq!(global.bytes(), 300);
    drop(out);
    assert_eq!(global.bytes(), 0);
    assert_eq!(other.push(now, 1, "closed"), Err(Full));
    assert_eq!(global.bytes(), 0);
}

#[test]
fn stalled_target_and_wraparound_never_exceed_byte_or_age_limits() {
    let global = Budget::new(1024);
    let (tx, rx) = global.queue(1, 1024);
    let now = Instant::now();
    tx.push(now, 12, 0).expect("packet");
    assert_eq!(tx.push(now, 10, 1), Err(Full));
    assert_eq!(tx.push(now, usize::MAX, 2), Err(Full));
    assert_eq!(global.bytes(), 12);
    let packet = rx.recv().expect("packet");
    assert!(!packet.expired(now));
    assert!(!packet.expired(now + Duration::from_millis(1999)));
    assert!(packet.expired(now + MAX_AGE));
}

#[test]
fn concurrent_destinations_cannot_overbook_the_budget() {
    let budget = Budget::new(128);
    let pairs = Vec::from_fn(16, |_| budget.queue(16, 128));
    std::thread::scope(|scope| {
        for (tx, _) in &pairs {
            scope.spawn(move || {
                for _ in 0..8 {
                    let _ = tx.push(Instant::now(), 16, 0_u8);
                }
            });
        }
    });
    assert_eq!(budget.bytes(), 128);
    drop(pairs);
    assert_eq!(budget.bytes(), 0);
}

#[test]
fn the_watchdog_sees_bytes_until_the_sender_releases_a_packet() {
    let budget = obs_multistream_plugin::application::buffer::Budget::new(4096);
    let (queue, receiver) = budget.queue(8, 1024);
    assert!(queue.push(std::time::Instant::now(), 127, ()).is_ok());
    let packet = receiver.try_recv().ok();
    assert_eq!(queue.bytes(), 127);
    drop(packet);
    assert_eq!(queue.bytes(), 0);
}
