//! A serialized, bounded OS store worker. It never touches Qt, OBS or the transport.
use crate::runtime::Input;
use obs_multistream_credentials::{Secret, Vault, VaultError};
use obs_multistream_profiles::Reference;
use obs_multistream_streaming::Ticket;
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Sender, SyncSender},
};
use std::thread::{self, JoinHandle};

pub enum Task {
    Read(Ticket, Reference),
    Write(String, Reference, Secret),
    Delete(Reference),
}

pub enum Answer {
    Read(Ticket, Result<Secret, VaultError>),
    Write(String, Reference, Result<(), VaultError>),
    Delete(Reference, Result<(), VaultError>),
}

pub struct Worker {
    tx: Option<SyncSender<Task>>,
    closing: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start(parent: Sender<Input>) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(32);
        let closing = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&closing);
        let handle = thread::Builder::new()
            .name("oms-keychain".into())
            .spawn(move || {
                let vault = Vault::new();
                while let Ok(task) = rx.recv() {
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    let answer = match task {
                        Task::Read(ticket, item) => {
                            Answer::Read(ticket, vault.read(item.reference(), item.binding()))
                        }
                        Task::Write(id, item, secret) => {
                            let result = vault.write(item.reference(), item.binding(), &secret);
                            Answer::Write(id, item, result)
                        }
                        Task::Delete(item) => {
                            let result = vault.delete(item.reference(), item.binding());
                            Answer::Delete(item, result)
                        }
                    };
                    if parent.send(Input::Vault(answer)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            closing,
            handle: Some(handle),
        })
    }

    pub fn submit(&self, task: Task) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.try_send(task).is_ok())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/plugin/vault_channel.rs"]
mod test_channel;
