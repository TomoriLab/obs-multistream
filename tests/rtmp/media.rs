#![allow(clippy::expect_used)]

use std::env;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use obs_multistream_rtmp::{Cancellation, PublishError, Publisher};

const MAX_TAG_BYTES: usize = 1024 * 1024;
const CASE_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_STEP: Duration = Duration::from_millis(5);

// Restrict tests to local loopback endpoints to prevent accidental external publishing.
fn is_valid_loopback_endpoint(url: &str) -> bool {
    let rest = url
        .strip_prefix("rtmp://127.0.0.1:")
        .or_else(|| url.strip_prefix("rtmps://127.0.0.1:"));
    let Some((port, path)) = rest.and_then(|s| s.split_once('/')) else {
        return false;
    };
    port.parse::<u16>().is_ok_and(|p| p > 0) && path == "live"
}

// Watch for the external harness marker created after TLS ClientHello, then trigger cancel.
fn spawn_cancel_watcher(marker: PathBuf, cancel: Cancellation) -> JoinHandle<()> {
    thread::spawn(move || {
        let deadline = Instant::now() + CASE_TIMEOUT;
        while Instant::now() < deadline {
            if marker.exists() {
                cancel.cancel();
                return;
            }
            thread::sleep(POLL_STEP);
        }
        cancel.cancel();
    })
}

// Parse a synthetic local FLV stream with a single bounded buffer and publish audio/video tags.
fn stream_flv(path: &Path, publisher: &mut Publisher, deadline: Instant) -> Result<(), String> {
    let mut reader = BufReader::new(File::open(path).map_err(|_| "failed to open FLV".to_owned())?);
    let mut header = [0u8; 9];
    reader
        .read_exact(&mut header)
        .map_err(|_| "truncated FLV header".to_owned())?;
    let [b'F', b'L', b'V', _, _, o0, o1, o2, o3] = header else {
        return Err("invalid FLV signature".to_owned());
    };
    let offset = u32::from_be_bytes([o0, o1, o2, o3]);
    let skip = offset
        .checked_sub(9)
        .ok_or_else(|| "invalid FLV data offset".to_owned())?;
    let skip_bytes = u64::from(skip) + 4;
    io::copy(&mut reader.by_ref().take(skip_bytes), &mut io::sink())
        .map_err(|_| "failed to skip FLV header".to_owned())?;

    let mut body = Vec::new();
    let mut first = [0u8; 1];
    let mut rest = [0u8; 10];
    let mut trailer = [0u8; 4];

    loop {
        if Instant::now() >= deadline {
            return Err("FLV streaming timed out".to_owned());
        }
        if reader
            .read(&mut first)
            .map_err(|_| "FLV read error".to_owned())?
            == 0
        {
            return Ok(());
        }
        reader
            .read_exact(&mut rest)
            .map_err(|_| "truncated FLV tag header".to_owned())?;
        let [tag_type] = first;
        let [s0, s1, s2, t0, t1, t2, t3, _, _, _] = rest;
        let size = usize::try_from(u32::from_be_bytes([0, s0, s1, s2]))
            .map_err(|_| "tag size overflow".to_owned())?;
        if size > MAX_TAG_BYTES {
            return Err("FLV tag exceeds memory bound".to_owned());
        }
        let timestamp_ms = u32::from_be_bytes([t3, t0, t1, t2]);
        body.resize(size, 0);
        reader
            .read_exact(&mut body)
            .map_err(|_| "truncated FLV tag body".to_owned())?;
        reader
            .read_exact(&mut trailer)
            .map_err(|_| "truncated FLV tag trailer".to_owned())?;

        match tag_type {
            8 => publisher
                .send_audio(timestamp_ms, &body)
                .map_err(|e| format!("audio: {e:?}"))?,
            9 => publisher
                .send_video(timestamp_ms, &body)
                .map_err(|e| format!("video: {e:?}"))?,
            _ => {}
        }
        publisher.poll().map_err(|e| format!("poll: {e:?}"))?;
    }
}

#[test]
#[ignore = "requires external loopback RTMP harness via TEST_RTMP_URL and TEST_RTMP_FLV"]
fn rtmp_synthetic_media() {
    let url = env::var("TEST_RTMP_URL").expect("TEST_RTMP_URL must be set");
    assert!(
        is_valid_loopback_endpoint(&url),
        "endpoint must be loopback /live"
    );
    let flv_path = PathBuf::from(env::var("TEST_RTMP_FLV").expect("TEST_RTMP_FLV must be set"));
    let case = env::var("TEST_RTMP_CASE").unwrap_or_else(|_| "ok".to_owned());
    let cancel = Cancellation::default();
    let deadline = Instant::now() + CASE_TIMEOUT;

    let connect = |signal| {
        let host = match case.as_str() {
            "dns" => url.replace("127.0.0.1", "mismatch.invalid"),
            "bad-host" => url.replace("127.0.0.1", "wrong.invalid"),
            _ => url.clone(),
        };
        Publisher::connect_resolved(
            &host,
            "test",
            signal,
            &[std::net::Ipv4Addr::LOCALHOST.into()],
        )
    };
    match case.as_str() {
        "ok" | "dns" => {
            let mut publisher = connect(cancel).expect("connect ok");
            publisher
                .metadata(320, 180, 30.0, 256, 64)
                .expect("metadata ok");
            stream_flv(&flv_path, &mut publisher, deadline).expect("stream ok");
            publisher.poll().expect("final poll ok");
        }
        "security" | "bad-host" => {
            let err = connect(cancel).expect_err("expected failure");
            assert_eq!(err, PublishError::Security);
        }
        "cancel" => {
            let marker = PathBuf::from(
                env::var("TEST_RTMP_CANCEL_FILE").expect("TEST_RTMP_CANCEL_FILE must be set"),
            );
            let watcher = spawn_cancel_watcher(marker, cancel.clone());
            let err = connect(cancel).expect_err("expected cancel");
            watcher.join().expect("cancel watcher joined");
            assert_eq!(err, PublishError::Cancelled);
        }
        _ => assert!(
            matches!(case.as_str(), "ok" | "security" | "cancel"),
            "unsupported TEST_RTMP_CASE"
        ),
    }
}
