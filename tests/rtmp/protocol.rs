#![allow(clippy::expect_used)]
use broadcast_core::Profile;
use obs_multistream_rtmp::{Cancellation, PublishError, Publisher};
use rtmp_runtime::{
    chunk::ChunkWriter,
    ertmp::ReconnectRequest,
    message::UserControl,
    server::{RtmpServerConfig, ServerEvent, ServerSession},
};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

const KEY: &str = "synthetic-publication";
const TIMEOUT: Duration = Duration::from_secs(3);

fn peer(
    task: impl FnOnce(TcpStream, ServerSession) + Send + 'static,
) -> (String, thread::JoinHandle<()>) {
    peer_with_notice(&[], task)
}

fn peer_with_notice(
    notice: &'static [u8],
    task: impl FnOnce(TcpStream, ServerSession) + Send + 'static,
) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let endpoint = format!("rtmp://{}/live", listener.local_addr().expect("addr"));
    let handle = thread::spawn(move || {
        // A failed address may consume a full dial timeout before this listener is tried.
        let accept_by = Instant::now() + TIMEOUT * 2;
        listener.set_nonblocking(true).expect("nonblocking");
        let (mut socket, _) = loop {
            if let Ok(pair) = listener.accept() {
                break pair;
            }
            assert!(Instant::now() < accept_by, "client did not connect");
            thread::sleep(Duration::from_millis(4));
        };
        let publish_by = Instant::now() + TIMEOUT;
        // Some platforms inherit the listener's nonblocking flag on accept. The peer below
        // uses blocking reads and writes with deadlines, including for fragmented handshakes.
        socket
            .set_nonblocking(false)
            .expect("blocking protocol peer");
        socket
            .set_read_timeout(Some(TIMEOUT))
            .expect("read timeout");
        socket
            .set_write_timeout(Some(TIMEOUT))
            .expect("write timeout");
        let mut session = ServerSession::new(
            RtmpServerConfig::for_profile(Profile::Device)
                .with_expected_stream_key(Some(KEY.to_owned())),
        );
        let mut input = [0u8; 4096];
        let mut send_notice = false;
        loop {
            let Ok(n) = socket.read(&mut input) else {
                return;
            };
            if n == 0 {
                return;
            }
            let (reply, events) = session
                .handle_data(input.get(..n).expect("slice"))
                .expect("client protocol");
            if send_notice && !notice.is_empty() {
                for part in notice.chunks(3) {
                    if socket.write_all(part).is_err() {
                        return;
                    }
                }
                send_notice = false;
            }
            if events
                .iter()
                .any(|event| matches!(event, ServerEvent::Connected { .. }))
            {
                send_notice = true;
            }
            // Exercise partial TCP reads throughout the handshake.
            for fragment in reply.chunks(127) {
                if socket.write_all(fragment).is_err() {
                    return;
                }
            }
            if events
                .iter()
                .any(|evt| matches!(evt, ServerEvent::Publish { .. }))
            {
                break;
            }
            assert!(Instant::now() < publish_by, "publish deadline");
        }
        task(socket, session);
    });
    (endpoint, handle)
}

#[test]
fn idle_poll_answers_ping_then_detects_peer_shutdown() {
    let (endpoint, task) = peer(|mut socket, _| {
        let mut writer = ChunkWriter::new();
        let request = UserControl::PingRequest(0x01020304)
            .to_message()
            .expect("ping");
        socket
            .write_all(&writer.write(&request).expect("wire"))
            .expect("ping write");
        let mut buf = [0u8; 1024];
        let mut data = Vec::new();
        while data.len() < 4096 {
            let n = socket.read(&mut buf).expect("pong");
            if n == 0 {
                break;
            }
            data.extend_from_slice(buf.get(..n).expect("read"));
            if data.windows(6).any(|b| b == [0, 7, 1, 2, 3, 4]) {
                return;
            }
        }
        assert!(
            data.windows(6).any(|b| b == [0, 7, 1, 2, 3, 4]),
            "no pong returned"
        );
    });
    let mut writer = Publisher::connect(&endpoint, KEY, Cancellation::default()).expect("publish");
    let deadline = Instant::now() + TIMEOUT;
    let issue = loop {
        let start = Instant::now();
        if let Err(error) = writer.poll() {
            break error;
        }
        assert!(start.elapsed() < Duration::from_millis(50), "poll blocked");
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(issue, PublishError::Disconnected);
    task.join().expect("server");
}

#[test]
fn rejects_server_requested_redirect_and_never_echoes_destination() {
    let (endpoint, task) = peer(|mut socket, mut session| {
        let redirect = ReconnectRequest::new()
            .with_tc_url("rtmp://127.0.0.1:1/private".into())
            .with_description("sensitive server response".into());
        socket
            .write_all(&session.reconnect_request(&redirect).expect("message"))
            .expect("write");
        thread::sleep(Duration::from_millis(100));
    });
    let error = match Publisher::connect(&endpoint, KEY, Cancellation::default()) {
        Ok(mut stream) => {
            let deadline = Instant::now() + TIMEOUT;
            loop {
                if let Err(error) = stream.poll() {
                    break error;
                }
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(2));
            }
        }
        Err(error) => error,
    };
    assert_eq!(error, PublishError::Rejected);
    assert!(!format!("{error:?}").contains("sensitive"));
    task.join().expect("server");
}

#[test]
fn cancelled_publisher_cannot_write_any_media_or_metadata() {
    let (endpoint, task) = peer(|mut stream, _| {
        let mut bytes = [0u8; 1];
        assert!(matches!(stream.read(&mut bytes), Ok(0) | Err(_)));
    });
    let cancel = Cancellation::default();
    let mut writer = Publisher::connect(&endpoint, KEY, cancel.clone()).expect("publish");
    cancel.cancel();
    assert_eq!(
        writer.send_audio(1, &[0xaf, 1, 3]),
        Err(PublishError::Cancelled)
    );
    assert_eq!(
        writer.send_video(2, &[0x17, 1, 0, 0, 0, 3]),
        Err(PublishError::Cancelled)
    );
    assert_eq!(
        writer.metadata(320, 180, 30., 256, 64),
        Err(PublishError::Cancelled)
    );
    assert_eq!(writer.poll(), Err(PublishError::Cancelled));
    task.join().expect("server");
}
#[test]
fn stop_interrupts_backpressure_without_waiting_for_the_sender_deadline() {
    use std::sync::mpsc;
    let (release, wait) = mpsc::channel();
    let (endpoint, peer) = peer(move |socket, _| {
        let _ = wait.recv_timeout(TIMEOUT);
        drop(socket);
    });
    let cancel = Cancellation::default();
    let mut stream = Publisher::connect(&endpoint, KEY, cancel.clone()).expect("publish");
    let (begun, start) = mpsc::channel();
    let (result, done) = mpsc::channel();
    let producer = thread::spawn(move || {
        let mut body = vec![0; 512 * 1024];
        if let Some(tag) = body.get_mut(..5) {
            tag.copy_from_slice(&[0x17, 1, 0, 0, 0]);
        }
        let _ = begun.send(());
        for index in 0..128 {
            if let Err(error) = stream.send_video(index, &body) {
                let _ = result.send(error);
                return;
            }
        }
    });
    start.recv_timeout(TIMEOUT).expect("producer running");
    assert_eq!(
        done.recv_timeout(Duration::from_millis(150)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    let before = Instant::now();
    cancel.cancel();
    assert!(before.elapsed() < Duration::from_millis(100));
    assert_eq!(
        done.recv_timeout(Duration::from_secs(1)),
        Ok(PublishError::Cancelled)
    );
    let _ = release.send(());
    producer.join().expect("producer");
    peer.join().expect("peer");
}

#[test]
fn idle_poll_is_nonblocking_and_metadata_rejects_non_finite_fps() {
    let (endpoint, peer) = peer(|mut socket, _| {
        let mut byte = [0];
        assert!(matches!(socket.read(&mut byte), Ok(0) | Err(_)));
    });
    let mut publisher =
        Publisher::connect(&endpoint, KEY, Cancellation::default()).expect("publish");
    let started = Instant::now();
    for _ in 0..256 {
        publisher.poll().expect("idle");
    }
    assert!(started.elapsed() < Duration::from_millis(100));
    assert_eq!(
        publisher.metadata(320, 180, f64::NAN, 256, 64),
        Err(PublishError::Protocol)
    );
    assert_eq!(publisher.poll(), Err(PublishError::Protocol));
    drop(publisher);
    peer.join().expect("peer");
}

#[test]
fn fragmented_ffmpeg_preamble_notice_preserves_create_stream() {
    // FFmpeg sends this AMF0 command on CSID 3 without a transaction number.
    let (endpoint, task) = peer_with_notice(
        b"\x43\0\0\0\0\0\x0e\x14\x02\0\x0bonFCPublish",
        |mut socket, _| {
            let mut probe = [0];
            assert!(matches!(socket.read(&mut probe), Ok(0) | Err(_)));
        },
    );
    let publisher =
        Publisher::connect(&endpoint, KEY, Cancellation::default()).expect("valid short notice");
    drop(publisher);
    task.join().expect("peer");
}

#[test]
fn no_key_or_endpoint_in_debug_output() {
    let (endpoint, task) = peer(|mut socket, _| {
        let mut probe = [0];
        assert!(matches!(socket.read(&mut probe), Ok(0) | Err(_)));
    });
    let publisher = Publisher::connect(&endpoint, KEY, Cancellation::default()).expect("publish");
    let text = format!("{publisher:?}");
    assert!(!text.contains(KEY) && !text.contains(&endpoint));
    drop(publisher);
    task.join().expect("peer");
}

#[test]
fn the_ffmpeg_exception_is_single_use_and_exactly_matched() {
    for notice in [
        b"\x43\0\0\0\0\0\x0e\x14\x02\0\x0bonFCUnknown".as_slice(),
        b"\x43\0\0\0\0\0\x0e\x14\x02\0\x0bonFCPublish\x43\0\0\0\0\0\x0e\x14\x02\0\x0bonFCPublish",
    ] {
        let (endpoint, task) = peer_with_notice(notice, |_, _| {});
        let err = Publisher::connect(&endpoint, KEY, Cancellation::default())
            .expect_err("malformed response");
        assert_eq!(err, PublishError::Protocol);
        task.join().expect("peer");
    }
}

#[test]
fn pre_resolved_host_uses_supplied_addresses_only() {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let (endpoint, task) = peer(|mut socket, _| {
        let mut probe = [0];
        assert!(matches!(socket.read(&mut probe), Ok(0) | Err(_)));
    });
    let named = endpoint.replace("127.0.0.1", "rtmp-test.invalid");
    // Use the other loopback family. Secondary 127/8 aliases need explicit setup on some hosts.
    let mut addresses = vec![Ipv6Addr::LOCALHOST.into(); 12];
    addresses.push(Ipv4Addr::LOCALHOST.into());
    let publisher = Publisher::connect_resolved(&named, KEY, Cancellation::default(), &addresses)
        .expect("duplicates do not hide the live peer");
    drop(publisher);
    task.join().expect("peer");
}

#[test]
fn pre_resolved_connection_never_falls_back_to_dns_or_changes_ip_literal() {
    use std::net::Ipv4Addr;
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let endpoint = format!("rtmp://{}/live", listener.local_addr().expect("addr"));
    assert_eq!(
        Publisher::connect_resolved(&endpoint, KEY, Cancellation::default(), &[])
            .expect_err("empty addresses"),
        PublishError::Connection
    );
    let mismatch = endpoint.replace("127.0.0.1", "127.0.0.2");
    assert_eq!(
        Publisher::connect_resolved(
            &mismatch,
            KEY,
            Cancellation::default(),
            &[Ipv4Addr::LOCALHOST.into()]
        )
        .expect_err("literal mismatch"),
        PublishError::Connection
    );
    let cancel = Cancellation::default();
    cancel.cancel();
    assert_eq!(
        Publisher::connect_resolved(&endpoint, KEY, cancel, &[Ipv4Addr::LOCALHOST.into()])
            .expect_err("stale resolution"),
        PublishError::Cancelled
    );
    assert_eq!(
        listener.accept().expect_err("no network").kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn multichunk_media_preserves_extended_timestamps_for_an_eight_hour_session() {
    // RTMP needs the extended field at 0xffffff ms, well inside an eight-hour broadcast.
    const TIMES: [u32; 7] = [
        0,
        0x00ff_fffe,
        0x00ff_ffff,
        0x0100_0000,
        28_800_000,
        u32::MAX,
        0,
    ];
    let (endpoint, task) = peer(|mut socket, mut session| {
        let mut buffer = [0; 2048];
        let mut stamps = Vec::new();
        while stamps.len() < TIMES.len() {
            let size = socket.read(&mut buffer).expect("read published data");
            assert_ne!(size, 0, "publisher closed early");
            let (_, events) = session
                .handle_data(buffer.get(..size).expect("received bytes"))
                .expect("parse RTMP chunks");
            for event in events {
                if let ServerEvent::Media { flv } = event {
                    // The first record also contains the FLV header and PreviousTagSize0.
                    let start = if flv.starts_with(b"FLV") { 13 } else { 0 };
                    let tag = flv.get(start..).expect("tag");
                    assert_eq!(tag.first(), Some(&9));
                    let [high, mid, low, extended]: [u8; 4] = tag
                        .get(4..8)
                        .expect("timestamp field")
                        .try_into()
                        .expect("four bytes");
                    stamps.push(u32::from_be_bytes([extended, high, mid, low]));
                }
            }
        }
        assert_eq!(stamps, TIMES);
    });
    let mut publisher =
        Publisher::connect(&endpoint, KEY, Cancellation::default()).expect("publish");
    let mut body = vec![0x17, 1, 0, 0, 0];
    body.resize(32 * 1024, 1);
    for time in TIMES {
        publisher
            .send_video(time, &body)
            .expect("send extended timestamp");
    }
    drop(publisher);
    task.join().expect("receiver");
}
