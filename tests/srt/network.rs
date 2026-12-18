#![allow(clippy::expect_used)]
use super::*;

fn datagram_pair() -> (UdpSocket, UdpSocket, SocketAddr) {
    let listener = UdpSocket::bind("127.0.0.1:0").expect("listener");
    let sender = UdpSocket::bind("127.0.0.1:0").expect("sender");
    listener
        .connect(sender.local_addr().expect("sender address"))
        .expect("connect to the test peer");
    let address = listener.local_addr().expect("listen address");
    (listener, sender, address)
}

#[test]
fn a_truncated_datagram_does_not_hide_a_waiting_control_response() {
    let (listener, sender, address) = datagram_pair();
    // Peeking the first packet does not tell us when the second datagram reaches the socket.
    // Bound this single-call check while allowing either delivery order in the scheduler.
    listener
        .set_read_timeout(Some(Duration::from_secs(1)))
        .expect("read deadline");
    sender.send_to(&[0; 4], address).expect("short packet");
    sender
        .send_to(&[0x80; 16], address)
        .expect("control packet");
    let mut data = [0; MAX_DATAGRAM];
    assert_eq!(receive(&listener, &mut data), Ok(Some(16)));
    assert_eq!(data.first(), Some(&0x80));
}

#[test]
fn nonblocking_control_reads_retry_after_a_gap_in_delivery() {
    let (listener, sender, address) = datagram_pair();
    listener.set_nonblocking(true).expect("nonblocking");
    let mut data = [0; MAX_DATAGRAM];
    for (payload, expected) in [(&[0_u8; 4][..], None), (&[0x80; 16][..], Some(16))] {
        sender.send_to(payload, address).expect("test packet");
        let deadline = Instant::now() + Duration::from_secs(1);
        while let Err(error) = listener.peek(&mut data) {
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
            assert!(Instant::now() < deadline, "test datagram did not arrive");
            thread::yield_now();
        }
        assert_eq!(receive(&listener, &mut data), Ok(expected));
        assert_eq!(receive(&listener, &mut data), Ok(None));
    }
    assert_eq!(data.first(), Some(&0x80));
}

#[test]
fn transient_socket_pressure_is_bounded_and_can_be_cancelled() {
    let mut tries = 0;
    let until = Instant::now() + Duration::from_millis(200);
    let result = send_until(32, &|| false, until, || {
        tries += 1;
        if tries == 1 {
            Err(ErrorKind::WouldBlock.into())
        } else {
            Ok(32)
        }
    });
    assert_eq!(result, Ok(()));
    assert_eq!(tries, 2);

    let stopped = std::cell::Cell::new(false);
    let result = send_until(32, &|| stopped.get(), until, || {
        stopped.set(true);
        Err(ErrorKind::Interrupted.into())
    });
    assert_eq!(result, Err(PublishError::Cancelled));
    let result = send_until(
        32,
        &|| false,
        Instant::now() + Duration::from_millis(5),
        || Err(ErrorKind::WouldBlock.into()),
    );
    assert_eq!(result, Err(PublishError::Congested));
}

#[test]
fn retransmission_budget_preserves_startup_and_bounds_two_seconds_of_ack_loss() {
    let now = Instant::now();
    let mut budget = Recovery::new(3128, now);
    let mut sent = 0;
    for step in 0..=2000 {
        let at = now + Duration::from_millis(step);
        for _ in 0..32 {
            if budget.allow(1332, at) {
                sent += 1332 + 48;
            }
        }
    }
    // Allow at most one fifth of 391,000 B/s plus a bounded initial burst.
    assert!(
        (156_400..=164_220).contains(&sent),
        "outgoing repair bytes: {sent}"
    );
}

#[test]
fn recovery_allowance_caps_idle_credit_and_preserves_fractional_refills() {
    let now = Instant::now();
    let mut budget = Recovery::new(400, now);
    for _ in 0..4 {
        assert!(budget.allow(1452, now));
    }
    assert!(!budget.allow(1452, now));
    for tick in 1..150 {
        assert!(!budget.allow(1452, now + Duration::from_millis(tick)));
    }
    assert!(budget.allow(1452, now + Duration::from_millis(150)));
    assert!(!budget.allow(1452, now));
    let idle = now + Duration::from_secs(3600);
    for _ in 0..4 {
        assert!(budget.allow(1452, idle));
    }
    assert!(!budget.allow(1452, idle));
    assert!(!budget.allow(usize::MAX, idle));
}

#[test]
fn a_high_rate_cannot_collect_an_unbounded_repair_burst() {
    let now = Instant::now();
    let mut budget = Recovery::new(1_001_024, now);
    for _ in 0..32 {
        assert!(budget.allow(1452, now));
    }
    assert!(!budget.allow(1452, now));
}

#[test]
fn a_nonempty_send_window_can_keep_making_progress() {
    let start = Instant::now();
    let mut progress = SenderProgress::default();
    // Each feedback pass frees only part of the flight. New frames refill it between passes.
    for tick in 0..600 {
        let now = start + Duration::from_millis(tick * 10);
        assert_eq!(progress.observe(6, 3, now), Ok(()));
    }
}

#[test]
fn empty_and_partial_acknowledgments_reset_the_stall_clock() {
    let now = Instant::now();
    let mut progress = SenderProgress::default();
    assert_eq!(progress.observe(4, 4, now), Ok(()));
    let almost = SEND_LIMIT - Duration::from_millis(1);
    assert_eq!(progress.observe(4, 2, now + almost), Ok(()));
    assert_eq!(progress.observe(2, 2, now + almost * 2), Ok(()));
    assert_eq!(progress.observe(2, 0, now + almost * 2), Ok(()));
    // No polling or DATA during a long idle period must not consume the next send budget.
    assert_eq!(progress.observe(3, 3, now + SEND_LIMIT * 10), Ok(()));
}

#[test]
fn new_submissions_and_stale_feedback_do_not_reset_the_stall_clock() {
    let now = Instant::now();
    let mut progress = SenderProgress::default();
    assert_eq!(progress.observe(2, 2, now), Ok(()));
    assert_eq!(progress.observe(6, 6, now + SEND_LIMIT / 2), Ok(()));
    assert_eq!(
        progress.observe(10, 10, now + SEND_LIMIT),
        Err(PublishError::Congested)
    );
}

fn data(flags: u8) -> Vec<u8> {
    let mut packet = vec![0, 0, 0, 1, 0xc0 | flags, 0, 0, 1];
    packet.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 42, 0x47]);
    packet
}

#[test]
fn original_and_retransmitted_packets_use_the_same_encryption_policy() {
    assert_eq!(srt::checked_retry(&[0x80; 16], true), Ok(false));
    assert_eq!(srt::checked_retry(&[], true), Err(PublishError::Protocol));
    for flag in [0x00, 0x04] {
        let packet = |key: u8| data(key | flag);
        assert_eq!(srt::checked_retry(&packet(0), false), Ok(flag != 0));
        assert_eq!(
            srt::checked_retry(&packet(0), true),
            Err(PublishError::Security)
        );
        for key in [0x08, 0x10] {
            assert_eq!(srt::checked_retry(&packet(key), true), Ok(flag != 0));
            assert_eq!(
                srt::checked_retry(&packet(key), false),
                Err(PublishError::Security)
            );
        }
        assert!(srt::checked_retry(&packet(0x18), true).is_err());
    }
}

#[test]
fn an_exhausted_repair_budget_preserves_cancellation_and_fresh_media() {
    let sink = UdpSocket::bind("127.0.0.1:0").expect("listener");
    sink.set_read_timeout(Some(Duration::from_millis(500)))
        .expect("timeout");
    let sender = UdpSocket::bind("127.0.0.1:0").expect("publisher");
    sender
        .connect(sink.local_addr().expect("local address"))
        .expect("connect");
    let now = Instant::now();
    let mut budget = Recovery::new(1, now);
    for _ in 0..4 {
        assert!(budget.allow(1452, now));
    }
    let until = now + Duration::from_secs(1);
    let mut send = |packet: &[u8], cancelled: bool| {
        emit(
            &sender,
            &|| cancelled,
            packet,
            false,
            until,
            Some(&mut budget),
        )
    };
    assert_eq!(send(&data(0x04), true), Err(PublishError::Cancelled));
    assert_eq!(send(&data(0x04), false), Ok(()));
    assert_eq!(send(&data(0x0c), false), Err(PublishError::Security));
    let fresh = data(0);
    assert_eq!(send(&fresh, false), Ok(()));
    let mut received = [0; MAX_DATAGRAM];
    let n = sink.recv(&mut received).expect("original media");
    assert_eq!(received.get(..n), Some(fresh.as_slice()));
}
