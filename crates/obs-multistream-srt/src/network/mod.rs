//! This worker owns one connected UDP socket. A cancelled attempt cannot be reused.
mod recovery;

use crate::{
    Options, PublishError,
    srt::{self, Handshake, PAYLOAD, WINDOW, moment},
};
use recovery::Recovery;
use srt_runtime::link::Link;
use std::{
    io::ErrorKind,
    net::{SocketAddr, UdpSocket},
    thread,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

const START_POLL: Duration = Duration::from_millis(5);
const SEND_LIMIT: Duration = Duration::from_secs(2);
const MAX_PENDING: usize = 128;
const MAX_DATAGRAM: usize = 2048;
const MAX_INCOMING: usize = 32;
const TS: usize = 188;

type Result<T> = std::result::Result<T, PublishError>;

#[derive(Default)]
struct SenderProgress {
    since: Option<Instant>,
}

impl SenderProgress {
    fn observe(&mut self, before: usize, after: usize, now: Instant) -> Result<()> {
        if after == 0 {
            self.since = None;
            return Ok(());
        }
        if after < before {
            self.since = Some(now);
            return Ok(());
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) >= SEND_LIMIT {
            return Err(PublishError::Congested);
        }
        Ok(())
    }
}

pub struct Publisher<C: Fn() -> bool> {
    peer: UdpSocket,
    cancelled: C,
    link: Link,
    secure: bool,
    origin: Instant,
    progress: SenderProgress,
    recovery: Recovery,
    outgoing: Vec<Vec<u8>>,
    failure: Option<PublishError>,
}

fn check(cancelled: &impl Fn() -> bool) -> Result<()> {
    if cancelled() {
        Err(PublishError::Cancelled)
    } else {
        Ok(())
    }
}

fn receive(socket: &UdpSocket, data: &mut [u8]) -> Result<Option<usize>> {
    // Discard short and truncated datagrams without hiding valid control replies behind them.
    for _ in 0..8 {
        match socket.recv(data) {
            Ok(count) if count >= 16 && count < data.len() => return Ok(Some(count)),
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(_) => return Err(PublishError::Disconnected),
        }
    }
    Ok(None)
}

fn send_until(
    size: usize,
    cancel: &impl Fn() -> bool,
    until: Instant,
    mut send: impl FnMut() -> std::io::Result<usize>,
) -> Result<()> {
    loop {
        check(cancel)?;
        if Instant::now() >= until {
            return Err(PublishError::Congested);
        }
        match send() {
            Ok(sent) if sent == size => return Ok(()),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                thread::sleep(Duration::from_millis(1));
            }
            _ => return Err(PublishError::Disconnected),
        }
    }
}

fn emit(
    peer: &UdpSocket,
    cancel: &impl Fn() -> bool,
    data: &[u8],
    secure: bool,
    until: Instant,
    recovery: Option<&mut Recovery>,
) -> Result<()> {
    if srt::checked_retry(data, secure)?
        && !recovery
            .ok_or(PublishError::Protocol)?
            .allow(data.len(), Instant::now())
    {
        // A skipped repair still observes cancellation. Fresh DATA always follows send_until.
        return check(cancel);
    }
    send_until(data.len(), cancel, until, || peer.send(data))
}

fn dial(
    addr: SocketAddr,
    options: &Options<'_>,
    cancel: &impl Fn() -> bool,
    timeout: Duration,
) -> Result<(UdpSocket, Link, Instant)> {
    let origin = Instant::now();
    let socket = UdpSocket::bind(if addr.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .map_err(|_| PublishError::Connection)?;
    socket.connect(addr).map_err(|_| PublishError::Connection)?;
    socket
        .set_nonblocking(true)
        .map_err(|_| PublishError::Connection)?;
    let mut hello = Handshake::new(options, timeout)?;
    let secure = options.passphrase.is_some();
    let initial = hello.start()?;
    emit(&socket, cancel, &initial, secure, origin + timeout, None)?;
    let mut last = Duration::ZERO;
    let mut replies = Zeroizing::new(Vec::new());
    let mut data = Zeroizing::new([0; MAX_DATAGRAM]);
    loop {
        check(cancel)?;
        let elapsed = origin.elapsed();
        if elapsed >= timeout {
            return Err(PublishError::Connection);
        }
        let received =
            receive(&socket, data.as_mut_slice()).map_err(|_| PublishError::Connection)?;
        let link = hello.advance(
            elapsed,
            elapsed.saturating_sub(last),
            received.and_then(|n| data.get(..n)),
            &mut replies,
        )?;
        last = elapsed;
        // Keep every queued handshake buffer protected if cancellation interrupts this batch.
        for reply in replies.iter() {
            emit(&socket, cancel, reply, secure, origin + timeout, None)?;
        }
        replies.zeroize();
        if let Some(link) = link {
            check(cancel)?;
            return Ok((socket, link, origin));
        }
        if received.is_none() {
            thread::sleep(START_POLL.min(timeout.saturating_sub(elapsed)));
        }
    }
}

impl<C: Fn() -> bool> Publisher<C> {
    /// DNS is resolved by the host's interruptible resolver before this call.
    pub fn connect(addresses: &[SocketAddr], options: Options<'_>, cancelled: C) -> Result<Self> {
        check(&cancelled)?;
        options.validate()?;
        let timeout = Duration::from_millis(u64::from(options.connect_timeout_ms));
        let started = Instant::now();
        let mut addresses = addresses.iter().copied().take(8).peekable();
        while let Some(address) = addresses.next() {
            check(&cancelled)?;
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            let slice = if addresses.peek().is_some() {
                left / 2
            } else {
                left
            };
            let (peer, link, origin) = match dial(address, &options, &cancelled, slice) {
                Ok(result) => result,
                Err(PublishError::Connection) => continue,
                Err(error) => return Err(error),
            };
            return Ok(Self {
                peer,
                cancelled,
                link,
                origin,
                secure: options.passphrase.is_some(),
                progress: SenderProgress::default(),
                recovery: Recovery::new(options.media_kbps, Instant::now()),
                outgoing: Vec::with_capacity(32),
                failure: None,
            });
        }
        Err(PublishError::Connection)
    }

    fn check(&self) -> Result<()> {
        check(&self.cancelled)?;
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(())
    }

    pub fn poll(&mut self) -> Result<()> {
        self.check()?;
        let result = self.pump(Instant::now() + SEND_LIMIT);
        self.failure = result.err();
        result
    }

    fn pump(&mut self, until: Instant) -> Result<()> {
        // Link::ack_point tracks incoming media. Only feedback can retire outbound packets
        // during this pass because new DATA is submitted exclusively by send_batch.
        let before = self.link.buffered_count();
        let mut data = [0; MAX_DATAGRAM];
        for _ in 0..MAX_INCOMING {
            check(&self.cancelled)?;
            let Some(n) = receive(&self.peer, &mut data)? else {
                break;
            };
            // A publisher never accepts remote media or allocates a playback buffer.
            if data.first().is_some_and(|byte| byte & 0x80 != 0) {
                let message = data.get(..n).ok_or(PublishError::Protocol)?;
                srt::check_state(
                    self.link
                        .on_datagram(message, moment(self.origin.elapsed())),
                )?;
            }
            if self.link.queued_len() >= MAX_PENDING {
                break;
            }
        }
        self.progress
            .observe(before, self.link.buffered_count(), Instant::now())?;
        let now = moment(self.origin.elapsed());
        srt::check_state(self.link.poll(now))?;
        let counts = self.link.counts();
        if counts.key_refresh_failed != 0 || counts.key_refresh_unconfirmed != 0 {
            return Err(PublishError::Security);
        }
        if self.link.is_ended() {
            return Err(PublishError::Disconnected);
        }
        self.link.flush(now, &mut self.outgoing);
        for datagram in self.outgoing.drain(..) {
            emit(
                &self.peer,
                &self.cancelled,
                &datagram,
                self.secure,
                until,
                Some(&mut self.recovery),
            )?;
        }
        Ok(())
    }

    /// Reject partial TS packets before emitting anything from this access unit.
    pub fn send_ts(&mut self, media: &[u8]) -> Result<()> {
        self.check()?;
        let result = self.send_batch(media);
        self.failure = result.err();
        result
    }

    fn send_batch(&mut self, media: &[u8]) -> Result<()> {
        if media.is_empty()
            || !media.len().is_multiple_of(TS)
            || media
                .as_chunks::<TS>()
                .0
                .iter()
                .any(|p| !matches!(p, [0x47, ..]))
        {
            return Err(PublishError::Protocol);
        }
        let start = Instant::now();
        for payload in media.chunks(PAYLOAD) {
            while !self.link.send_window_open()
                || self.link.buffered_count() >= WINDOW
                || self.link.queued_len() >= MAX_PENDING
            {
                self.wait_progress(start)?;
            }
            self.check()?;
            let previous = self.link.next_send_seq();
            self.link.send(payload, moment(self.origin.elapsed()));
            if previous == self.link.next_send_seq() {
                return Err(PublishError::Protocol);
            }
        }
        self.pump(start + SEND_LIMIT)?;
        while self.link.queued_len() != 0 {
            self.wait_progress(start)?;
        }
        Ok(())
    }

    fn wait_progress(&mut self, start: Instant) -> Result<()> {
        self.check()?;
        if start.elapsed() >= SEND_LIMIT {
            return Err(PublishError::Congested);
        }
        let delay = self
            .link
            .next_paced_send_wait(moment(self.origin.elapsed()))
            .unwrap_or(Duration::from_millis(1))
            .clamp(Duration::from_micros(50), Duration::from_millis(2))
            .min(SEND_LIMIT.saturating_sub(start.elapsed()));
        thread::sleep(delay);
        self.pump(start + SEND_LIMIT)
    }
}

impl<C: Fn() -> bool> Drop for Publisher<C> {
    fn drop(&mut self) {
        // A single control datagram closes an established peer. Never flush stale media on stop.
        if let Some(message) = self.link.shutdown_datagram(moment(self.origin.elapsed())) {
            let _ = self.peer.send(&message);
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/srt/network.rs"]
mod tests;
