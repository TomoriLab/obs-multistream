#![allow(clippy::expect_used)]
use obs_multistream_srt::{Options, PublishError, Publisher};
use std::{
    net::UdpSocket,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

fn config() -> Options<'static> {
    Options {
        media_kbps: 3128,
        latency_ms: 120,
        connect_timeout_ms: 5000,
        stream_id: "synthetic-source",
        passphrase: Some("synthetic-passphrase"),
    }
}

fn listener() -> UdpSocket {
    let udp = UdpSocket::bind("127.0.0.1:0").expect("private listener");
    udp.set_read_timeout(Some(Duration::from_millis(500)))
        .expect("deadline");
    udp
}

#[test]
fn cancelled_before_dial_never_emits_induction() {
    let peer = listener();
    let address = peer.local_addr().expect("address");
    let err = Publisher::connect(&[address], config(), || true).err();
    assert_eq!(err, Some(PublishError::Cancelled));
    assert!(peer.recv(&mut [0; 2048]).is_err());
}

#[test]
fn stop_interrupts_a_held_handshake_and_prevents_retransmission() {
    let peer = listener();
    let address = peer.local_addr().expect("address");
    let stop = Arc::new(AtomicBool::new(false));
    let token = Arc::clone(&stop);
    let worker = thread::spawn(move || {
        Publisher::connect(&[address], config(), || token.load(Ordering::Acquire)).err()
    });
    let mut induction = [0u8; 2048];
    let n = peer.recv(&mut induction).expect("induction");
    assert!(n >= 64);
    assert!(!induction.windows(10).any(|window| window == b"synthetic-"));
    let start = Instant::now();
    stop.store(true, Ordering::Release);
    assert_eq!(
        worker.join().expect("worker"),
        Some(PublishError::Cancelled)
    );
    assert!(start.elapsed() < Duration::from_millis(250));
    assert!(peer.recv(&mut induction).is_err());
}

#[test]
fn a_silent_listener_expires_at_the_configured_deadline() {
    let peer = listener();
    let address = peer.local_addr().expect("address");
    let opts = Options {
        connect_timeout_ms: 75,
        ..config()
    };
    let start = Instant::now();
    let result = Publisher::connect(&[address], opts, || false);
    assert_eq!(result.err(), Some(PublishError::Connection));
    assert!(start.elapsed() < Duration::from_millis(600));
}

#[test]
fn invalid_options_do_not_send_an_unencrypted_handshake() {
    let peer = listener();
    let address = peer.local_addr().expect("address");
    for options in [
        Options {
            media_kbps: 0,
            ..config()
        },
        Options {
            media_kbps: u32::MAX,
            ..config()
        },
        Options {
            passphrase: Some(""),
            ..config()
        },
        Options {
            passphrase: Some("short"),
            ..config()
        },
        Options {
            passphrase: Some(&"a".repeat(80)),
            ..config()
        },
        Options {
            stream_id: "raw\0name",
            ..config()
        },
        Options {
            stream_id: &"s".repeat(513),
            ..config()
        },
        Options {
            latency_ms: 65536,
            ..config()
        },
        Options {
            connect_timeout_ms: 0,
            ..config()
        },
        Options {
            connect_timeout_ms: 15001,
            ..config()
        },
    ] {
        let result = Publisher::connect(&[address], options, || false);
        assert_eq!(result.err(), Some(PublishError::Rejected));
    }
    assert!(peer.recv(&mut [0; 2048]).is_err());
}

#[test]
#[ignore = "uses an isolated FFmpeg listener, run tests/srt/loopback.py"]
fn synthetic_transport_stream() {
    let port = std::env::var("OMS_SRT_PORT")
        .expect("port")
        .parse::<u16>()
        .expect("number");
    let media =
        std::fs::read(std::env::var_os("OMS_SRT_MEDIA").expect("input")).expect("TS source");
    let mode = std::env::var("OMS_SRT_MODE").expect("mode");
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut opts = config();
    if mode == "plain" {
        opts.passphrase = None;
        opts.stream_id = "";
    }
    let stop = AtomicBool::new(false);
    let result = Publisher::connect(&[address], opts, || stop.load(Ordering::Acquire));
    if mode == "wrong" || mode == "downgrade" {
        assert_eq!(result.err(), Some(PublishError::Rejected));
        return;
    }
    let mut socket = result.expect("SRT connection");
    let origin = Instant::now();
    let duration = Duration::from_secs(2);
    for (i, chunk) in media.chunks(1316).enumerate() {
        socket.send_ts(chunk).expect("publish");
        let due = duration.mul_f64((i * 1316) as f64 / media.len() as f64);
        thread::sleep(due.saturating_sub(origin.elapsed()));
    }
    for _ in 0..60 {
        socket.poll().expect("final acknowledgments");
        thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, Ordering::Release);
    assert_eq!(socket.send_ts(&media), Err(PublishError::Cancelled));
    assert_eq!(socket.poll(), Err(PublishError::Cancelled));
}
