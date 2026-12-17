//! Nonblocking TCP/TLS transport driven by the output's existing worker.
//! Waking the poller interrupts an incomplete TCP connect; shutting down the
//! established socket interrupts the handshake or a congested media transfer.

use crate::{PublishError, domain::Endpoint, tls};
use PublishError::{Cancelled, Connection, Disconnected, Security};
use mio::{Events, Interest, Poll, Token, Waker, net::TcpStream};
use rustls::ClientConnection;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, Shutdown, SocketAddr, ToSocketAddrs},
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, PublishError>;

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    waker: OnceLock<Weak<Waker>>,
    socket: OnceLock<Weak<TcpStream>>,
}

/// One-shot stop signal. Clones never keep the socket or poller alive.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<Shared>);

impl Cancellation {
    /// This method can run on the OBS control thread. It does not lock the worker.
    pub fn cancel(&self) {
        self.0.stopped.store(true, Ordering::Release);
        if let Some(socket) = self.0.socket.get().and_then(Weak::upgrade) {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some(waker) = self.0.waker.get().and_then(Weak::upgrade) {
            let _ = waker.wake();
        }
    }
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.stopped.load(Ordering::Acquire)
    }
    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

struct Reactor {
    poller: Poll,
    events: Events,
    _wake: Arc<Waker>,
    cancel: Cancellation,
}

impl Reactor {
    fn new(cancel: Cancellation) -> Result<Self> {
        cancel.check()?;
        let poller = Poll::new().map_err(|_| Connection)?;
        let wake = Arc::new(Waker::new(poller.registry(), Token(0)).map_err(|_| Connection)?);
        cancel
            .0
            .waker
            .set(Arc::downgrade(&wake))
            .map_err(|_| Cancelled)?;
        Ok(Self {
            poller,
            events: Events::with_capacity(4),
            _wake: wake,
            cancel,
        })
    }

    fn remaining(&self, deadline: Instant, timeout: PublishError) -> Result<Duration> {
        self.cancel.check()?;
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(timeout)
    }

    fn wait(&mut self, deadline: Instant, timeout: PublishError) -> Result<()> {
        let remaining = self.remaining(deadline, timeout)?;
        // Recheck the deadline even if only part of a TLS record became ready.
        match self.poller.poll(
            &mut self.events,
            Some(remaining.min(Duration::from_millis(100))),
        ) {
            Err(error) if error.kind() != ErrorKind::Interrupted => return Err(timeout),
            _ => {}
        }
        self.cancel.check()
    }

    fn dial(&mut self, addr: SocketAddr, token: Token, deadline: Instant) -> Result<TcpStream> {
        self.cancel.check()?;
        let mut socket = TcpStream::connect(addr).map_err(|_| Connection)?;
        self.poller
            .registry()
            .register(
                &mut socket,
                token,
                Interest::READABLE.add(Interest::WRITABLE),
            )
            .map_err(|_| Connection)?;
        loop {
            self.wait(deadline, Connection)?;
            if self.events.iter().any(|e| e.token() == token) {
                if socket.take_error().map_err(|_| Connection)?.is_some() {
                    return Err(Connection);
                }
                if socket.peer_addr().is_ok() {
                    socket.set_nodelay(true).map_err(|_| Connection)?;
                    return Ok(socket);
                }
            }
        }
    }
}

pub(crate) struct Link {
    socket: Arc<TcpStream>,
    reactor: Reactor,
    cipher: Option<Box<ClientConnection>>,
}

fn nonblocking<T>(io: io::Result<T>, error: PublishError) -> Result<Option<T>> {
    match io {
        Ok(value) => Ok(Some(value)),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(None),
        Err(_) => Err(error),
    }
}

fn addresses(endpoint: &Endpoint, resolved: Option<&[IpAddr]>) -> Result<Vec<SocketAddr>> {
    // Never substitute an externally supplied address for a different IP literal.
    // Retain the original DNS name in both TLS and the RTMP connect object.
    let literal = endpoint.host.parse::<IpAddr>().ok();
    let mut unique = Vec::with_capacity(8);
    let mut collect = |addr: SocketAddr| {
        if literal.is_none_or(|ip| ip == addr.ip()) && !unique.contains(&addr) {
            unique.push(addr);
        }
        unique.len() == 8
    };
    if let Some(ips) = resolved {
        for &ip in ips.iter().take(64) {
            if collect(SocketAddr::new(ip, endpoint.port)) {
                break;
            }
        }
    } else {
        // Only the explicit convenience API can call the synchronous OS resolver.
        for addr in (endpoint.host.as_str(), endpoint.port)
            .to_socket_addrs()
            .map_err(|_| Connection)?
            .take(64)
        {
            if collect(addr) {
                break;
            }
        }
    }
    if unique.is_empty() {
        Err(Connection)
    } else {
        Ok(unique)
    }
}

impl Link {
    pub fn connect(
        endpoint: &Endpoint,
        cancel: Cancellation,
        deadline: Instant,
        resolved: Option<&[IpAddr]>,
    ) -> Result<Self> {
        let mut reactor = Reactor::new(cancel.clone())?;
        let cipher = if endpoint.secure {
            Some(tls::client(&endpoint.host)?)
        } else {
            None
        };
        reactor.remaining(deadline, Connection)?;
        let addresses = addresses(endpoint, resolved)?;
        for (i, addr) in addresses.into_iter().enumerate() {
            reactor.remaining(deadline, Connection)?;
            let attempt = deadline.min(Instant::now() + Duration::from_secs(3));
            let socket = match reactor.dial(addr, Token(i + 1), attempt) {
                Ok(socket) => Arc::new(socket),
                Err(Connection) => continue,
                Err(err) => return Err(err),
            };
            cancel
                .0
                .socket
                .set(Arc::downgrade(&socket))
                .map_err(|_| Cancelled)?;
            cancel.check()?;
            let mut link = Self {
                socket,
                reactor,
                cipher,
            };
            link.handshake(deadline)?;
            return Ok(link);
        }
        Err(Connection)
    }

    pub fn cancel(&self) -> &Cancellation {
        &self.reactor.cancel
    }
    pub fn abort(&self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    fn handshake(&mut self, deadline: Instant) -> Result<()> {
        while self.cipher.as_ref().is_some_and(|tls| tls.is_handshaking()) {
            self.reactor.remaining(deadline, Connection)?;
            self.flush(Some(deadline), Connection)?;
            if let Some(cipher) = self.cipher.as_mut()
                && cipher.wants_read()
            {
                self.reactor.cancel.check()?;
                match nonblocking(cipher.read_tls(&mut &*self.socket), Connection)? {
                    None => self.reactor.wait(deadline, Connection)?,
                    Some(0) => return Err(Connection),
                    Some(_) => {
                        cipher.process_new_packets().map_err(|_| Security)?;
                    }
                }
            }
        }
        self.flush(Some(deadline), Connection)?;
        Ok(())
    }

    // A missing deadline means poll-only: never wait on a control response.
    fn flush(&mut self, deadline: Option<Instant>, error: PublishError) -> Result<bool> {
        if let Some(cipher) = &mut self.cipher {
            while cipher.wants_write() {
                self.reactor.cancel.check()?;
                if let Some(end) = deadline {
                    self.reactor.remaining(end, error)?;
                }
                match nonblocking(cipher.write_tls(&mut &*self.socket), error)? {
                    Some(0) => return Err(error),
                    Some(_) => {}
                    None => match deadline {
                        Some(end) => self.reactor.wait(end, error)?,
                        None => return Ok(false),
                    },
                }
            }
        }
        Ok(true)
    }

    pub fn transmit(
        &mut self,
        remaining: &mut &[u8],
        deadline: Option<Instant>,
        error: PublishError,
    ) -> Result<bool> {
        while !remaining.is_empty() {
            self.reactor.cancel.check()?;
            if let Some(end) = deadline {
                self.reactor.remaining(end, error)?;
            }
            if !self.flush(deadline, error)? {
                return Ok(false);
            }
            self.reactor.cancel.check()?;
            let written = match &mut self.cipher {
                Some(cipher) => cipher.writer().write(remaining),
                None => (&*self.socket).write(remaining),
            };
            match nonblocking(written, error)? {
                Some(0) => return Err(error),
                Some(n) => *remaining = remaining.get(n..).ok_or(error)?,
                None => match deadline {
                    Some(end) => self.reactor.wait(end, error)?,
                    None => return Ok(false),
                },
            }
        }
        self.flush(deadline, error)
    }

    pub fn receive(&mut self, buf: &mut [u8], deadline: Option<Instant>) -> Result<usize> {
        let error = if deadline.is_some() {
            Connection
        } else {
            Disconnected
        };
        loop {
            self.reactor.cancel.check()?;
            if let Some(end) = deadline {
                self.reactor.remaining(end, error)?;
            }
            let incoming = if let Some(cipher) = &mut self.cipher {
                let ready = nonblocking(cipher.reader().read(buf), error)?;
                if ready.is_some() {
                    ready
                } else {
                    match nonblocking(cipher.read_tls(&mut &*self.socket), error)? {
                        Some(0) => return Err(error),
                        Some(_) => {
                            cipher.process_new_packets().map_err(|_| Security)?;
                            if deadline.is_some() {
                                self.flush(deadline, error)?;
                                continue;
                            }
                            nonblocking(cipher.reader().read(buf), error)?
                        }
                        None => None,
                    }
                }
            } else {
                nonblocking((&*self.socket).read(buf), error)?
            };
            match incoming {
                Some(0) => return Err(error),
                Some(n) => return Ok(n),
                None => match deadline {
                    Some(end) => self.reactor.wait(end, error)?,
                    None => return Ok(0),
                },
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // On normal completion send close_notify only when the socket accepts it immediately.
        if !self.cancel().is_cancelled()
            && let Some(cipher) = &mut self.cipher
            && !cipher.is_handshaking()
            && !cipher.wants_write()
        {
            cipher.send_close_notify();
            let _ = cipher.write_tls(&mut &*self.socket);
        }
        self.abort();
    }
}
