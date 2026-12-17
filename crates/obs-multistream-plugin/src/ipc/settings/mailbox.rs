use std::collections::VecDeque;
use std::io;
use std::sync::{Condvar, Mutex, MutexGuard};

use obs_multistream_destinations::wire::{Command, Message};

const MAX_REPLIES: usize = 16;
const MAX_INBOUND: usize = 16;

type Drained = (VecDeque<Message>, Option<Message>, VecDeque<Command>);

#[derive(Clone, Copy)]
enum Failure {
    Closed,
    OutboundOverflow,
    InboundOverflow,
    StaleCommandId,
}

impl Failure {
    fn into_io_error(self) -> io::Error {
        let (kind, msg) = match self {
            Self::Closed => (
                io::ErrorKind::BrokenPipe,
                "settings process channel is closed",
            ),
            Self::OutboundOverflow => (io::ErrorKind::Other, "settings outbound queue overflowed"),
            Self::InboundOverflow => (io::ErrorKind::Other, "settings inbound queue overflowed"),
            Self::StaleCommandId => (io::ErrorKind::InvalidData, "settings command id is invalid"),
        };
        io::Error::new(kind, msg)
    }
}

fn poison_error() -> io::Error {
    io::Error::other("settings mailbox lock is poisoned")
}

#[derive(Default)]
struct State {
    replies: VecDeque<Message>,
    focus: bool,
    latest_status: Option<Message>,
    inbound: VecDeque<Command>,
    last_command_id: u64,
    failure: Option<Failure>,
}

impl State {
    fn pop_outbound(&mut self) -> Option<Message> {
        if let Some(reply) = self.replies.pop_front() {
            return Some(reply);
        }
        if self.focus {
            self.focus = false;
            return Some(Message::Focus);
        }
        // Keep the latest status behind other queued messages so replies and focus stay ordered.
        self.latest_status.take()
    }

    fn invalidate(&mut self, failure: Failure) -> Drained {
        // Preserve the earliest failure so follow-up cleanup does not mask the root cause.
        let _ = self.failure.get_or_insert(failure);
        self.focus = false;
        (
            std::mem::take(&mut self.replies),
            self.latest_status.take(),
            std::mem::take(&mut self.inbound),
        )
    }
}

#[derive(Default)]
pub(super) struct Mailbox {
    state: Mutex<State>,
    outbound_ready: Condvar,
}

impl Mailbox {
    fn lock(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| poison_error())
    }

    pub(super) fn push(&self, message: Message) -> io::Result<()> {
        let mut superseded = None;
        let mut drained = None;
        let result = {
            let mut state = self.lock()?;
            if let Some(failure) = state.failure {
                Err(failure.into_io_error())
            } else {
                match message {
                    Message::Status(_) => {
                        superseded = state.latest_status.replace(message);
                        Ok(())
                    }
                    Message::Focus => {
                        state.focus = true;
                        Ok(())
                    }
                    Message::Reply { .. } if state.replies.len() >= MAX_REPLIES => {
                        drained = Some(state.invalidate(Failure::OutboundOverflow));
                        Err(Failure::OutboundOverflow.into_io_error())
                    }
                    Message::Reply { .. } => {
                        state.replies.push_back(message);
                        Ok(())
                    }
                }
            }
        };
        if result.is_ok() {
            self.outbound_ready.notify_one();
        } else if drained.is_some() {
            self.outbound_ready.notify_all();
        }
        // Drop displaced payloads outside the mutex to keep the critical section short.
        drop((superseded, drained));
        result
    }

    pub(super) fn next(&self) -> io::Result<Message> {
        let mut state = self.lock()?;
        loop {
            if let Some(failure) = state.failure {
                return Err(failure.into_io_error());
            }
            if let Some(message) = state.pop_outbound() {
                return Ok(message);
            }
            state = self
                .outbound_ready
                .wait(state)
                .map_err(|_| poison_error())?;
        }
    }

    pub(super) fn receive(&self, command: Command) -> io::Result<()> {
        let mut drained = None;
        let result = {
            let mut state = self.lock()?;
            if let Some(failure) = state.failure {
                Err(failure.into_io_error())
            } else if command.id <= state.last_command_id {
                drained = Some(state.invalidate(Failure::StaleCommandId));
                Err(Failure::StaleCommandId.into_io_error())
            } else if state.inbound.len() >= MAX_INBOUND {
                drained = Some(state.invalidate(Failure::InboundOverflow));
                Err(Failure::InboundOverflow.into_io_error())
            } else {
                state.last_command_id = command.id;
                state.inbound.push_back(command);
                Ok(())
            }
        };
        if drained.is_some() {
            self.outbound_ready.notify_all();
        }
        drop(drained);
        result
    }

    pub(super) fn poll(&self) -> io::Result<Option<Command>> {
        let mut state = self.lock()?;
        if let Some(failure) = state.failure {
            return Err(failure.into_io_error());
        }
        Ok(state.inbound.pop_front())
    }

    pub(super) fn close(&self) {
        let drained = self
            .state
            .lock()
            .ok()
            .map(|mut state| state.invalidate(Failure::Closed));
        // Wake the writer unconditionally so shutdown never blocks on an empty outbound queue.
        self.outbound_ready.notify_all();
        drop(drained);
    }
}
