//! The SRT worker is the only owner of its UDP socket and transport stream muxer.
use super::*;
use obs_multistream_encoding::domain::mpeg_ts::Mux;
use obs_multistream_srt::{Options, PublishError as SrtError, Publisher as SrtPublisher};
use std::net::SocketAddr;

pub(super) struct Settings {
    port: u16,
    media_kbps: u32,
    latency_ms: u32,
    connect_timeout_ms: u32,
    stream_id: Zeroizing<String>,
    passphrase: Option<Zeroizing<String>>,
}

impl Settings {
    pub(super) fn new(
        target: &Target,
        metadata: Metadata,
        stream_id: Zeroizing<String>,
        password: Zeroizing<String>,
    ) -> NativeResult<Self> {
        // A borrowed encoder's bitrate can differ from the destination's saved preset.
        if metadata.video == 0 || metadata.audio == 0 {
            return Err(MediaError::Encoder);
        }
        Ok(Self {
            media_kbps: metadata
                .video
                .checked_add(metadata.audio)
                .ok_or(MediaError::Encoder)?,
            port: target.srt_port().map_err(|_| MediaError::Setup)?,
            latency_ms: target.srt_latency_ms,
            connect_timeout_ms: target.srt_connect_timeout_ms,
            stream_id,
            passphrase: target.srt_encrypted.then_some(password),
        })
    }
}

pub(super) fn run(pipe: Arc<Pipe>, rx: Receiver<Packet<Frame>>, host: String, settings: Settings) {
    let result = catch_unwind(AssertUnwindSafe(|| publish(&pipe, rx, &host, settings)));
    pipe.fail(match result {
        Ok(Err(SrtError::Connection | SrtError::Security)) => -2,
        Ok(Err(SrtError::Disconnected)) => -5,
        Ok(Err(SrtError::Rejected | SrtError::Protocol)) => -3,
        Ok(Err(SrtError::Congested)) => CONGESTED,
        _ => -4,
    });
}

fn publish(
    pipe: &Pipe,
    rx: Receiver<Packet<Frame>>,
    host: &str,
    settings: Settings,
) -> Result<(), SrtError> {
    let addresses: Vec<_> = resolve(host, &pipe.cancel)
        .map_err(|_| SrtError::Connection)?
        .into_iter()
        .map(|ip| SocketAddr::new(ip, settings.port))
        .collect();
    let mut socket = SrtPublisher::connect(
        &addresses,
        Options {
            media_kbps: settings.media_kbps,
            latency_ms: settings.latency_ms,
            connect_timeout_ms: settings.connect_timeout_ms,
            stream_id: &settings.stream_id,
            passphrase: settings.passphrase.as_ref().map(|p| p.as_str()),
        },
        || pipe.cancel.is_cancelled(),
    )?;
    drop(settings);
    if pipe.cancel.is_cancelled() {
        return Err(SrtError::Cancelled);
    }
    pipe.state.store(READY, Ordering::Release);
    let mut mux = Mux::default();
    let mut out = Vec::new();
    while !pipe.cancel.is_cancelled() {
        socket.poll()?;
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(mut packet) => {
                if packet.expired(Instant::now()) {
                    return Err(SrtError::Congested);
                }
                out.clear();
                let frame = &mut packet.value;
                if let Some(header) = frame.header.take() {
                    if frame.video {
                        mux.set_video_config(&header)
                    } else {
                        mux.set_audio_config(&header)
                    }
                    .map_err(|_| SrtError::Protocol)?;
                }
                let video = frame.video;
                let unit = frame.data(false).map_err(|_| SrtError::Protocol)?;
                if video {
                    let delta = (i128::from(unit.pts) - i128::from(unit.dts)) * 1_000_000
                        / i128::from(unit.den);
                    let offset = i64::try_from(delta).map_err(|_| SrtError::Protocol)?;
                    mux.video(&mut out, unit.bytes, unit.usec, offset, unit.key)
                } else {
                    mux.audio(&mut out, unit.bytes, unit.usec)
                }
                .map_err(|_| SrtError::Protocol)?;
                socket.send_ts(&out)?;
                pipe.bytes.fetch_add(out.len() as u64, Ordering::Relaxed);
                if video {
                    pipe.has_video.store(true, Ordering::Release);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
