#![allow(clippy::expect_used)]

use obs_multistream_rtmp::{Cancellation, PublishError, Publisher};
use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const SECRET_KEY: &str = "live_sk_9f8e7d6c5b4a3210";
const SECRET_CRED: &str = "tok_cred_7a6b5c4d3e2f";
const CANCEL_BUDGET: Duration = Duration::from_millis(50);
const JOIN_BUDGET: Duration = Duration::from_secs(1);

/// Loopback server that reads the client's first hello byte and then
/// intentionally stalls the RTMP or RTMPS handshake without replying.
struct StallServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    captured: Arc<Mutex<(Vec<u8>, Vec<u8>)>>,
    hello_rx: mpsc::Receiver<u8>,
    handle: Option<thread::JoinHandle<()>>,
}

impl StallServer {
    fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");

        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let captured = Arc::new(Mutex::new((Vec::new(), Vec::new())));
        let (hello_tx, hello_rx) = mpsc::channel();
        let (stop_t, acc_t, cap_t) = (
            Arc::clone(&stop),
            Arc::clone(&accepted),
            Arc::clone(&captured),
        );

        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(4);
            let mut streams: Vec<(TcpStream, bool)> = Vec::new();
            let mut buf = [0u8; 2048];
            while !stop_t.load(Ordering::Acquire) && Instant::now() < deadline {
                while let Ok((stream, _)) = listener.accept() {
                    acc_t.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.set_nonblocking(true);
                    streams.push((stream, false));
                }
                streams.retain_mut(|(stream, saw_hello)| match stream.read(&mut buf) {
                    Ok(0) => false,
                    Ok(n) => {
                        if let Some(chunk) = buf.get(..n)
                            && let Ok(mut g) = cap_t.lock()
                        {
                            if !*saw_hello && let Some(&b) = chunk.first() {
                                *saw_hello = true;
                                g.0.push(b);
                                let _ = hello_tx.send(b);
                            }
                            let take = 4096usize.saturating_sub(g.1.len()).min(chunk.len());
                            if let Some(slice) = chunk.get(..take) {
                                g.1.extend_from_slice(slice);
                            }
                        }
                        true
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => true,
                    Err(_) => false,
                });
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            addr,
            stop,
            accepted,
            captured,
            hello_rx,
            handle: Some(handle),
        }
    }

    fn wait_hello(&self) -> u8 {
        self.hello_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("client hello byte")
    }

    fn snapshot(&self) -> (usize, Vec<u8>, Vec<u8>) {
        let guard = self.captured.lock().expect("lock captured");
        (
            self.accepted.load(Ordering::SeqCst),
            guard.0.clone(),
            guard.1.clone(),
        )
    }
}

impl Drop for StallServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn assert_redacted(err: PublishError, secrets: &[&str]) {
    let rendered = format!("{err:?}");
    assert!(
        secrets.iter().all(|s| !rendered.contains(s)),
        "error leaked secret"
    );
}

fn run_stalled_handshake_cancel(scheme: &str, expected_hello: u8) {
    let server = StallServer::spawn();
    let endpoint = format!("{scheme}://127.0.0.1:{}/live", server.addr.port());
    let cancel = Cancellation::default();
    let worker_cancel = cancel.clone();
    let (done_tx, done_rx) = mpsc::channel();

    let worker = thread::spawn(move || {
        let _ = done_tx.send(Publisher::connect(&endpoint, SECRET_KEY, worker_cancel).err());
    });
    assert_eq!(server.wait_hello(), expected_hello);

    // Cancellation must be nonblocking and sticky across handles.
    let started = Instant::now();
    cancel.cancel();
    assert!(started.elapsed() < CANCEL_BUDGET);
    assert!(cancel.is_cancelled());

    let err = done_rx
        .recv_timeout(JOIN_BUDGET)
        .expect("timely unblock")
        .expect("cancelled");
    worker.join().expect("worker join");

    assert_eq!(err, PublishError::Cancelled);
    assert_redacted(err, &[SECRET_KEY]);
    let (accepted, first_bytes, wire) = server.snapshot();
    assert_eq!(accepted, 1);
    assert_eq!(first_bytes, vec![expected_hello]);
    assert!(!contains_bytes(&wire, SECRET_KEY.as_bytes()));
    assert!(!contains_bytes(&wire, b"publish"));
}

#[test]
fn cancel_interrupts_rtmp_handshake() {
    run_stalled_handshake_cancel("rtmp", 0x03);
}

#[test]
fn cancel_interrupts_rtmps_handshake_without_downgrade() {
    run_stalled_handshake_cancel("rtmps", 0x16);
}

#[test]
fn precancelled_connect_never_dials() {
    let server = StallServer::spawn();
    let cancel = Cancellation::default();
    cancel.cancel();
    assert!(cancel.is_cancelled());

    for scheme in ["rtmp", "rtmps"] {
        let ep = format!("{scheme}://127.0.0.1:{}/live", server.addr.port());
        let err = Publisher::connect(&ep, SECRET_KEY, cancel.clone()).expect_err("precancelled");
        assert_eq!(err, PublishError::Cancelled);
        assert_redacted(err, &[SECRET_KEY]);
    }
    assert_eq!(server.snapshot().0, 0);
}

#[test]
fn malformed_endpoints_rejected_before_connect() {
    let server = StallServer::spawn();
    let port = server.addr.port();
    let cases = [
        format!("http://127.0.0.1:{port}/live"),
        format!("rtmp://user:{SECRET_CRED}@127.0.0.1:{port}/live"),
        format!("rtmps://127.0.0.1:{port}/live?token={SECRET_CRED}"),
    ];
    for ep in cases {
        let err =
            Publisher::connect(&ep, SECRET_KEY, Cancellation::default()).expect_err("rejected");
        assert!(matches!(
            err,
            PublishError::Rejected | PublishError::Security | PublishError::Protocol
        ));
        assert_redacted(err, &[SECRET_KEY, SECRET_CRED]);
    }
    assert_eq!(server.snapshot().0, 0);
}
