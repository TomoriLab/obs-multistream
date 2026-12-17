//! Exercise the real keychain queue without contacting any operating system credential store.
use super::*;

impl Worker {
    pub(crate) fn buffered(capacity: usize) -> (Self, mpsc::Receiver<Task>) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        (
            Self {
                tx: Some(tx),
                closing: Arc::new(AtomicBool::new(false)),
                handle: None,
            },
            rx,
        )
    }
}
