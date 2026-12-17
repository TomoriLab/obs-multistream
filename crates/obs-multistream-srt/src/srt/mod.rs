//! SRT caller handshake and the single peer's live, message-oriented transport.
use crate::{Options, PublishError};
use broadcast_core::{Profile, stage::Instant};
use srt_runtime::arq::{ArqBounds, ReceiverBounds, SenderBounds};
use srt_runtime::handshake_sm::{
    CONNECTION_NONCE_LEN, ConnectionNonce, CryptoConfig, HandshakeOutput, KeySeed,
};
use srt_runtime::link::{
    CallerParams, Delivered, DeliveredItem, KEY_LEN, Link, LinkCadence, LinkEnd, LinkSetup,
    LinkTimers,
};
use srt_runtime::packet::{ControlPacket, EncryptionField, EncryptionKeyField, SrtPacket};
use srt_runtime::{CallerHandshake, HandshakeConfig};
use std::num::NonZeroU32;
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

pub const WINDOW: usize = 1024;
pub const PAYLOAD: usize = 7 * 188;
const STEP: Duration = Duration::from_millis(250);
const PROFILE: Profile = Profile::Embedded;

type Result<T> = std::result::Result<T, PublishError>;

fn seed() -> Result<Vec<u8>> {
    let mut seed = Zeroizing::new(vec![0; KEY_LEN]);
    getrandom::fill(&mut seed).map_err(|_| PublishError::Security)?;
    Ok(std::mem::take(&mut *seed))
}

/// One handshake, including fresh entropy for all three independent key inputs.
pub struct Handshake {
    params: CallerParams,
    state: CallerHandshake,
}

impl Handshake {
    pub fn new(options: &Options<'_>, timeout: Duration) -> Result<Self> {
        let own_id = (getrandom::u32().map_err(|_| PublishError::Security)? & 0x3fff_ffff).max(1);
        let sequence = getrandom::u32().map_err(|_| PublishError::Security)? & 0x7fff_ffff;
        let mut nonce = [0; CONNECTION_NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| PublishError::Security)?;

        let mut config = HandshakeConfig::for_profile(PROFILE)
            .with_latency(Duration::from_millis(options.latency_ms.into()))
            .with_max_flow_window_size(WINDOW as u32)
            .with_mtu(1500)
            .with_initial_seq_number(sequence)
            .with_stream_id((!options.stream_id.is_empty()).then(|| options.stream_id.to_owned()))
            .with_retransmit_after(STEP)
            .with_max_retries(60);
        if let Some(password) = options.passphrase {
            let key = KeySeed::new(seed()?).map_err(|_| PublishError::Security)?;
            let crypto = CryptoConfig::new(password.as_bytes().to_vec(), key)
                .map_err(|_| PublishError::Security)?;
            config = config
                .with_encryption_field(EncryptionField::Aes256)
                .with_crypto(Some(crypto));
        }
        let state = CallerHandshake::new(own_id, config.clone(), ConnectionNonce::new(nonce));
        let limits = ArqBounds::for_profile(PROFILE)
            .with_sender(
                SenderBounds::for_profile(PROFILE)
                    .with_max_nak_seqs_per_packet(64)
                    .with_min_retransmit_interval(Duration::from_millis(10))
                    .with_pacing_burst_packets(32),
            )
            .with_receiver(
                ReceiverBounds::for_profile(PROFILE)
                    .with_max_tracked_window(WINDOW as u32)
                    .with_max_outstanding_acks(128)
                    .with_max_pending_skips(64),
            );
        let timers = LinkTimers {
            cadence: LinkCadence {
                handshake_retransmit: STEP,
                keepalive: Duration::from_secs(1),
                km_resend: Duration::from_millis(500),
                kmreq_min_interval: Duration::from_millis(100),
            },
            handshake_timeout: timeout,
            read_idle: Duration::from_secs(5),
        };
        // Preserve SRT's burst pacing. A shared media-rate ceiling can let stale repairs
        // consume every send slot, so the socket worker limits only retransmissions.
        let params = CallerParams::new(
            config,
            own_id,
            sequence,
            timers,
            limits,
            seed()?,
            NonZeroU32::new(128).unwrap_or(NonZeroU32::MIN),
        );
        let params = if options.passphrase.is_some() {
            params.with_cleartext_refused()
        } else {
            params
        };
        Ok(Self { params, state })
    }

    pub fn start(&mut self) -> Result<Vec<u8>> {
        self.state.start().map_err(|_| PublishError::Protocol)
    }

    pub fn advance(
        &mut self,
        now: Duration,
        delta: Duration,
        data: Option<&[u8]>,
        out: &mut Vec<Vec<u8>>,
    ) -> Result<Option<Link>> {
        self.state.set_elapsed(now);
        let mut actions = self.state.tick(delta);
        if let Some(bytes) = data {
            actions.extend(
                self.state
                    .feed_bytes(bytes)
                    .map_err(|_| PublishError::Rejected)?,
            );
        }
        for action in actions {
            match action {
                HandshakeOutput::Rejected(_) => return Err(PublishError::Rejected),
                HandshakeOutput::TimedOut => return Err(PublishError::Connection),
                HandshakeOutput::Send(datagram) => out.push(datagram),
                HandshakeOutput::Connected(negotiated) => {
                    let Ok(SrtPacket::Control(ControlPacket::Handshake(header))) =
                        SrtPacket::parse(data.ok_or(PublishError::Protocol)?)
                    else {
                        return Err(PublishError::Protocol);
                    };
                    let secure = self.params.handshake.crypto.is_some();
                    if negotiated.sek.is_some() != secure || negotiated.salt.is_some() != secure {
                        return Err(PublishError::Security);
                    }
                    if negotiated.mtu < (PAYLOAD + 64) as u32
                        || negotiated.max_flow_window_size == 0
                    {
                        return Err(PublishError::Protocol);
                    }
                    let setup = LinkSetup::new(negotiated, header.initial_seq_number, 0)
                        .with_arrival(now, header.timestamp.value());
                    let mut link = Link::new(Instant::from_micros(0), &setup, &self.params);
                    link.start_idle_clock(moment(now));
                    // A timer tick may have scheduled a retransmission just before this reply.
                    for packet in &mut *out {
                        packet.zeroize();
                    }
                    out.clear();
                    return Ok(Some(link));
                }
                _ => return Err(PublishError::Protocol),
            }
        }
        Ok(None)
    }
}

pub fn moment(elapsed: Duration) -> Instant {
    Instant::from_micros(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX))
}

/// Classify retransmissions only after checking each DATA packet's encryption flag.
pub fn checked_retry(bytes: &[u8], secure: bool) -> Result<bool> {
    if bytes.first().is_some_and(|b| b & 0x80 != 0) {
        return Ok(false);
    }
    let Ok(SrtPacket::Data(data)) = SrtPacket::parse(bytes) else {
        return Err(PublishError::Protocol);
    };
    match (secure, data.key_flag) {
        (true, EncryptionKeyField::Even | EncryptionKeyField::Odd)
        | (false, EncryptionKeyField::NotEncrypted) => Ok(data.retransmitted),
        _ => Err(PublishError::Security),
    }
}

pub fn check_state(delivered: Delivered) -> Result<()> {
    for event in delivered.into_items() {
        match event {
            DeliveredItem::Ended(LinkEnd::PeerIdle | LinkEnd::PeerShutdown) => {
                return Err(PublishError::Disconnected);
            }
            DeliveredItem::Ended(_) => return Err(PublishError::Security),
            DeliveredItem::Damage(_) => {}
            _ => return Err(PublishError::Protocol),
        }
    }
    Ok(())
}
