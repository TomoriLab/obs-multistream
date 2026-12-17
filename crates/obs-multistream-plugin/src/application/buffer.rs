//! Per-destination and shared limits include encoded packets in flight to the socket.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::{Duration, Instant};

pub const MAX_AGE: Duration = Duration::from_secs(2);
pub const PER_OUTPUT: usize = 16 * 1024 * 1024;
pub const GLOBAL: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full;

struct Counter {
    bytes: AtomicUsize,
    capacity: usize,
}

#[derive(Clone)]
pub struct Budget(Arc<Counter>);

impl Budget {
    pub fn new(capacity: usize) -> Self {
        Self(Arc::new(Counter {
            capacity,
            bytes: AtomicUsize::new(0),
        }))
    }
    pub fn bytes(&self) -> usize {
        self.0.bytes.load(Ordering::Relaxed)
    }
    fn reserve(&self, len: usize) -> Result<Reservation, Full> {
        self.0
            .bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(len).filter(|&sum| sum <= self.0.capacity)
            })
            .map_err(|_| Full)?;
        Ok(Reservation(self.clone(), len))
    }
    pub fn queue<T>(&self, count: usize, bytes: usize) -> (Queue<T>, Receiver<Packet<T>>) {
        let (tx, rx) = sync_channel(count);
        (
            Queue {
                tx,
                shared: self.clone(),
                local: Self::new(bytes),
            },
            rx,
        )
    }
}

struct Reservation(Budget, usize);
impl Drop for Reservation {
    fn drop(&mut self) {
        self.0.0.bytes.fetch_sub(self.1, Ordering::Relaxed);
    }
}

pub struct Packet<T> {
    pub value: T,
    queued: Instant,
    _local: Reservation,
    _shared: Reservation,
}

impl<T> Packet<T> {
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.queued) >= MAX_AGE
    }
}

pub struct Queue<T> {
    tx: SyncSender<Packet<T>>,
    shared: Budget,
    local: Budget,
}

impl<T> Queue<T> {
    pub fn bytes(&self) -> usize {
        self.local.bytes()
    }

    /// Never wait for buffer space on the libobs encoder thread.
    pub fn push(&self, now: Instant, len: usize, value: T) -> Result<(), Full> {
        self.tx
            .try_send(Packet {
                value,
                queued: now,
                _local: self.local.reserve(len)?,
                _shared: self.shared.reserve(len)?,
            })
            .map_err(|_| Full)
    }
}
