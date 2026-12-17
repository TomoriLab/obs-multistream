use crate::{Cancellation, PublishError, domain::Endpoint, network::Link};
use broadcast_core::{Profile, damage::DamageKind};
use rtmp_runtime::{
    amf0::Amf0Limits,
    chunk::ChunkLimits,
    client::{ClientEvent, ClientLimits, ClientSession, RtmpClientConfig},
    ids::Timestamp,
};
use std::{
    fmt,
    net::IpAddr,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod metadata;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_MEDIA_BYTES: usize = 0xff_ffff;
const MAX_CONTROL_REPLY: usize = 64 * 1024;
const MAX_CONTROL_INPUT: usize = 4096;

type Result<T> = std::result::Result<T, PublishError>;

// Publish-only peers send control messages, not remote media. Bound every
// parser allocation independently of the caller's maximum video frame.
fn session(endpoint: Endpoint, key: &str) -> ClientSession {
    let limits = ClientLimits::for_profile(Profile::Embedded)
        .with_chunk(
            ChunkLimits::for_profile(Profile::Embedded)
                .with_max_chunk_size(1024 * 1024)
                .with_max_message_len(64 * 1024)
                .with_max_csids(32)
                .with_max_in_progress_bytes(256 * 1024),
        )
        .with_amf0(
            Amf0Limits::for_profile(Profile::Embedded)
                .with_max_depth(12)
                .with_max_values(512),
        );
    let mut config = RtmpClientConfig::for_profile(Profile::Embedded)
        .with_limits(limits)
        .with_chunk_size(4096)
        .with_window_ack_size(2_500_000);
    config.app = endpoint.app;
    config.tc_url = Some(endpoint.url);
    config.stream_key = key.to_owned();
    ClientSession::new(config)
}

#[derive(PartialEq, Eq)]
enum Progress {
    Handshake,
    Connected,
    Stream,
    Live,
}

impl Progress {
    fn handle(&mut self, events: Vec<ClientEvent>) -> Result<()> {
        for event in events {
            match event {
                ClientEvent::Connected { .. } if *self == Self::Handshake => {
                    *self = Self::Connected
                }
                ClientEvent::StreamCreated { stream_id }
                    if *self == Self::Connected && stream_id != 0 =>
                {
                    *self = Self::Stream
                }
                ClientEvent::Publishing if *self == Self::Stream => *self = Self::Live,
                ClientEvent::Error { .. } | ClientEvent::ReconnectRequest(_) => {
                    return Err(PublishError::Rejected);
                }
                ClientEvent::StreamEnded | ClientEvent::Closed => {
                    return Err(PublishError::Disconnected);
                }
                // Unknown optional status commands are common on FMLE-compatible servers.
                ClientEvent::Damage(d) if d.kind() == DamageKind::MetadataUninterpreted => {}
                _ => return Err(PublishError::Protocol),
            }
        }
        Ok(())
    }
}

/// FFmpeg 9.1's listen mode replies to FCPublish with just the AMF0 string
/// "onFCPublish" and omits the transaction ID. The parser consumes the chunk
/// before reporting the absent value. Only this exact reply can be skipped,
/// once, while waiting for createStream. Feed bytes individually during that
/// short phase so a coalesced refusal or createStream result is never lost.
#[derive(Default)]
struct Preamble {
    matched: usize,
    seen: bool,
}

impl Preamble {
    fn read(
        &mut self,
        session: &mut ClientSession,
        phase: &mut Progress,
        input: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>> {
        const ACK: &[u8] = b"\x43\0\0\0\0\0\x0e\x14\x02\0\x0bonFCPublish";
        if *phase != Progress::Connected || self.seen {
            let (reply, events) = session
                .handle_data(input)
                .map_err(|_| PublishError::Protocol)?;
            let output = Zeroizing::new(reply);
            phase.handle(events)?;
            return Ok(output);
        }
        let mut output = Zeroizing::new(Vec::new());
        for byte in input {
            self.matched = if ACK.get(self.matched) == Some(byte) {
                self.matched + 1
            } else {
                usize::from(ACK.first() == Some(byte))
            };
            match session.handle_data(std::slice::from_ref(byte)) {
                Ok((reply, events)) => {
                    let reply = Zeroizing::new(reply);
                    phase.handle(events)?;
                    output.extend_from_slice(&reply);
                }
                Err(rtmp_runtime::RtmpError::BufferTooShort(detail))
                    if detail.what == "amf0 value marker"
                        && detail.need == 1
                        && detail.have == 0
                        && !self.seen
                        && self.matched == ACK.len()
                        && *phase == Progress::Connected
                        && session.pending_len() == 0 =>
                {
                    self.seen = true;
                }
                Err(_) => return Err(PublishError::Protocol),
            }
        }
        Ok(output)
    }
}

struct Reply {
    bytes: Zeroizing<Vec<u8>>,
    offset: usize,
    deadline: Instant,
}

/// A single use, non-reconnecting publisher. Drop on any error.
/// Neither the endpoint, stream key, server response nor wire payload is formatted.
pub struct Publisher {
    link: Link,
    session: ClientSession,
    pending: Option<Reply>,
    failed: Option<PublishError>,
}

impl fmt::Debug for Publisher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Publisher").finish_non_exhaustive()
    }
}

impl Publisher {
    /// Connect, complete TLS when requested and wait for NetStream.Publish.Start.
    /// Native DNS resolution and OS trust-store access are synchronous operations.
    pub fn connect(endpoint: &str, key: &str, cancel: Cancellation) -> Result<Self> {
        Self::begin(endpoint, key, cancel, None)
    }

    /// Use only the trusted host resolver's candidates for this attempt. No
    /// fallback lookup is made. The original DNS name still verifies the peer.
    pub fn connect_resolved(
        endpoint: &str,
        key: &str,
        cancel: Cancellation,
        addresses: &[IpAddr],
    ) -> Result<Self> {
        Self::begin(endpoint, key, cancel, Some(addresses))
    }

    fn begin(
        endpoint: &str,
        key: &str,
        cancel: Cancellation,
        addresses: Option<&[IpAddr]>,
    ) -> Result<Self> {
        cancel.check()?;
        let result = Self::open(endpoint, key, cancel.clone(), addresses);
        cancel.check()?;
        result
    }

    fn open(
        endpoint: &str,
        key: &str,
        cancel: Cancellation,
        addresses: Option<&[IpAddr]>,
    ) -> Result<Self> {
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        let target = Endpoint::parse(endpoint, key)?;
        let mut link = Link::connect(&target, cancel, deadline, addresses)?;
        link.cancel().check()?;
        let mut session = session(target, key);
        let mut progress = Progress::Handshake;
        let mut preamble = Preamble::default();
        let mut output = Zeroizing::new(session.start());
        let mut input = [0u8; MAX_CONTROL_INPUT];
        loop {
            link.cancel().check()?;
            link.transmit(
                &mut output.as_slice(),
                Some(deadline),
                PublishError::Connection,
            )?;
            if progress == Progress::Live && session.is_publishing() {
                break;
            }
            let n = link.receive(&mut input, Some(deadline))?;
            output = preamble.read(
                &mut session,
                &mut progress,
                input.get(..n).ok_or(PublishError::Protocol)?,
            )?;
            if output.len() > MAX_CONTROL_REPLY {
                return Err(PublishError::Protocol);
            }
        }
        Ok(Self {
            link,
            session,
            pending: None,
            failed: None,
        })
    }

    /// Handle a bounded slice of control traffic without waiting for the peer.
    pub fn poll(&mut self) -> Result<()> {
        self.guarded(|this| this.process_control())
    }

    fn guarded(&mut self, work: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.link.cancel().check()?;
        if let Some(error) = self.failed {
            return Err(error);
        }
        let result = work(self);
        self.link.cancel().check()?;
        if let Err(error) = result {
            self.failed = Some(error);
            self.link.abort();
        }
        result
    }

    fn drain(&mut self, blocking: bool) -> Result<bool> {
        let Some(reply) = &mut self.pending else {
            return self
                .link
                .transmit(&mut &[][..], None, PublishError::Disconnected);
        };
        if Instant::now() >= reply.deadline {
            return Err(PublishError::Disconnected);
        }
        let mut remaining = reply
            .bytes
            .get(reply.offset..)
            .ok_or(PublishError::Protocol)?;
        let sent = self.link.transmit(
            &mut remaining,
            blocking.then_some(reply.deadline),
            PublishError::Disconnected,
        )?;
        if sent {
            self.pending = None
        } else {
            reply.offset = reply.bytes.len() - remaining.len();
        }
        Ok(sent)
    }

    fn process_control(&mut self) -> Result<()> {
        if !self.drain(false)? {
            return Ok(());
        }
        let mut input = [0u8; MAX_CONTROL_INPUT];
        let n = self.link.receive(&mut input, None)?;
        if n == 0 {
            return Ok(());
        }
        let (reply, events) = self
            .session
            .handle_data(input.get(..n).ok_or(PublishError::Protocol)?)
            .map_err(|_| PublishError::Protocol)?;
        let bytes = Zeroizing::new(reply);
        let mut phase = Progress::Live;
        phase.handle(events)?;
        if bytes.len() > MAX_CONTROL_REPLY {
            return Err(PublishError::Protocol);
        }
        if !bytes.is_empty() {
            self.pending = Some(Reply {
                bytes,
                offset: 0,
                deadline: Instant::now() + WRITE_TIMEOUT,
            });
            self.drain(false)?;
        }
        Ok(())
    }

    fn packet(&mut self, encode: impl FnOnce(&mut ClientSession) -> Result<Vec<u8>>) -> Result<()> {
        self.guarded(|this| {
            let deadline = Instant::now() + WRITE_TIMEOUT;
            this.process_control()?;
            this.drain(true)?;
            this.link.cancel().check()?;
            let packet = encode(&mut this.session)?;
            this.link.transmit(
                &mut packet.as_slice(),
                Some(deadline),
                PublishError::Disconnected,
            )?;
            Ok(())
        })
    }

    /// Send a complete FLV audio tag body at the given DTS in milliseconds.
    pub fn send_audio(&mut self, timestamp_ms: u32, body: &[u8]) -> Result<()> {
        self.packet(|session| {
            session
                .send_audio(timestamp(timestamp_ms, body)?, body)
                .map_err(|_| PublishError::Protocol)
        })
    }

    /// Send a complete FLV video tag body at the given DTS in milliseconds.
    pub fn send_video(&mut self, timestamp_ms: u32, body: &[u8]) -> Result<()> {
        self.packet(|session| {
            session
                .send_video(timestamp(timestamp_ms, body)?, body)
                .map_err(|_| PublishError::Protocol)
        })
    }

    pub fn metadata(
        &mut self,
        width: u32,
        height: u32,
        fps: f64,
        video_kbps: u32,
        audio_kbps: u32,
    ) -> Result<()> {
        self.packet(|session| metadata::encode(session, width, height, fps, video_kbps, audio_kbps))
    }
}

fn timestamp(ms: u32, body: &[u8]) -> Result<Timestamp> {
    if body.is_empty() || body.len() > MAX_MEDIA_BYTES {
        return Err(PublishError::Protocol);
    }
    Timestamp::try_new(Duration::from_millis(u64::from(ms))).map_err(|_| PublishError::Protocol)
}
