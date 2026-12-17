//! One native output per destination. OBS owns the encoded packet path.
use crate::application::{Pressure, Progress, Rate, valid_secret};
use obs_multistream_credentials::Secret;
use obs_multistream_destinations::{Encoder, Protocol, Target};
use obs_multistream_streaming::{Failure, Report, Ticket};
use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::encoders::{Main, Pair, Pool};
use super::handles::{MediaError, NativeResult, Output};
use super::publish::Link;
use super::sys;
use crate::application::buffer::{Budget, GLOBAL};

const NO_STOP: i32 = i32::MAX;

struct Flags {
    started: AtomicBool,
    ended: AtomicI32,
}

unsafe extern "C" fn started(user: *mut c_void, _: *mut sys::Call) {
    // SAFETY: The signal owns no storage. Transport disconnects outside the callback before
    // dropping the allocation, and only atomics in that allocation are accessed here.
    let flags = unsafe { &*user.cast::<Flags>() };
    flags.started.store(true, Ordering::Release)
}

unsafe extern "C" fn ended(user: *mut c_void, data: *mut sys::Call) {
    let mut code = -4_i64;
    // SAFETY: Both callbacks are installed together on a live output. OBS stop codes use
    // calldata's signed 64-bit integer representation, not Rust enum discriminants.
    unsafe {
        if !data.is_null() {
            sys::calldata_get_data(
                data,
                c"code".as_ptr(),
                (&raw mut code).cast(),
                size_of::<i64>(),
            );
        }
        let flags = &*user.cast::<Flags>();
        let status = i32::try_from(code)
            .ok()
            .filter(|v| *v != NO_STOP)
            .unwrap_or(-4);
        let _ = flags
            .ended
            .compare_exchange(NO_STOP, status, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// The sender joins before the last output reference is released.
struct Transport {
    publisher: Link,
    output: Output,
    flags: Box<Flags>,
    accepted: bool,
}

// SAFETY: The sole owner may hand the output and sender to a shutdown thread. No Qt objects
// travel with them. Once transferred, the control thread never dereferences these pointers.
unsafe impl Send for Transport {}

impl Transport {
    fn connect(output: Output, publisher: Link) -> NativeResult<Self> {
        let mut link = Self {
            publisher,
            output,
            flags: Box::new(Flags {
                started: AtomicBool::new(false),
                ended: AtomicI32::new(NO_STOP),
            }),
            accepted: false,
        };
        // SAFETY: Box keeps the userdata at a stable address while the signal handler exists.
        unsafe {
            let ptr = link.output.ptr();
            let handler = sys::obs_output_get_signal_handler(ptr);
            if handler.is_null() {
                return Err(MediaError::Setup);
            }
            sys::signal_handler_connect(handler, c"start".as_ptr(), started, link.user());
            sys::signal_handler_connect(handler, c"stop".as_ptr(), ended, link.user());
            link.accepted = sys::obs_output_start(ptr);
        }
        if link.accepted {
            Ok(link)
        } else {
            Err(MediaError::Encoder)
        }
    }
    fn user(&self) -> *mut c_void {
        std::ptr::from_ref(self.flags.as_ref()).cast_mut().cast()
    }
    fn code(&self) -> i32 {
        self.flags.ended.load(Ordering::Acquire)
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        // SAFETY: This exclusive teardown is never executed on an encoder callback. A successful
        // start may still be connecting; normal obs_output_stop ignores that state. The signal
        // handler serializes disconnect with in-flight callbacks. The owned output survives both.
        unsafe {
            self.publisher.cancel();
            let ptr = self.output.ptr();
            if self.accepted && self.code() == NO_STOP {
                sys::obs_output_force_stop(ptr);
            }
            while self.accepted
                && (self.code() == NO_STOP
                    || sys::obs_output_active(ptr)
                    || sys::obs_output_reconnecting(ptr))
            {
                thread::sleep(Duration::from_millis(10));
            }
            let handler = sys::obs_output_get_signal_handler(ptr);
            if !handler.is_null() {
                sys::signal_handler_disconnect(handler, c"start".as_ptr(), started, self.user());
                sys::signal_handler_disconnect(handler, c"stop".as_ptr(), ended, self.user());
            }
        }
    }
}

struct Running {
    link: Transport,
    pair: Pair,
    started: bool,
    srt: bool,
    borrowed: bool,
    rate: Rate,
    since: Instant,
    progress: Progress,
}

struct Closing {
    since: Instant,
    task: JoinHandle<()>,
    pair: Pair,
}

pub struct Media {
    budget: Budget,
    pub main: Main,
    pool: Pool,
    running: HashMap<Ticket, Running>,
    closing: HashMap<Ticket, Closing>,
    pub encoders: Vec<Encoder>,
    pub inventory: crate::application::devices::Inventory,
}

impl Media {
    pub fn new(encoders: Vec<Encoder>) -> Self {
        Self {
            budget: Budget::new(GLOBAL),
            encoders,
            inventory: Default::default(),
            main: Main::default(),
            pool: Pool::default(),
            running: HashMap::new(),
            closing: HashMap::new(),
        }
    }

    pub fn begin(&mut self, ticket: &Ticket, target: &Target, key: &Secret) -> NativeResult<()> {
        if !valid_secret(target, key)
            || self.running.contains_key(ticket)
            || self.closing.contains_key(ticket)
        {
            return Err(MediaError::Setup);
        }
        let name = CString::new(format!("oms-output-{}-{}", ticket.epoch(), ticket.nonce()))
            .map_err(|_| MediaError::Setup)?;
        let pair =
            self.pool
                .acquire(ticket, target, &self.main, &self.encoders, &self.inventory)?;
        let output = Output::new(&name, &pair.0, &pair.1)?;
        let publisher = Link::attach(&output, &self.budget)?;
        let mut link = Transport::connect(output, publisher)?;
        link.publisher.connect(&link.output, target, key)?;
        self.running.insert(
            ticket.clone(),
            Running {
                link,
                pair,
                started: false,
                srt: target.protocol == Protocol::Srt,
                borrowed: target.encoding.encoder == Encoder::Main,
                rate: Rate::default(),
                since: Instant::now(),
                progress: Progress::default(),
            },
        );
        Ok(())
    }

    /// Returns true if no native lifetime remains for the given ticket.
    pub fn retire(&mut self, ticket: &Ticket) -> bool {
        if self.closing.contains_key(ticket) {
            return false;
        }
        let Some(running) = self.running.remove(ticket) else {
            return true;
        };
        let Running { link, pair, .. } = running;
        // Stop the connection before scheduling the potentially blocking native cleanup.
        link.publisher.cancel();
        // Closing can wait on a connect thread. No other destination waits behind this one.
        match thread::Builder::new()
            .name("oms-close".into())
            .spawn(move || drop(link))
        {
            Ok(task) => {
                self.closing.insert(
                    ticket.clone(),
                    Closing {
                        task,
                        pair,
                        since: Instant::now(),
                    },
                );
                false
            }
            // Failed thread creation drops the closure and its RAII transport synchronously.
            Err(_) => true,
        }
    }

    pub fn delayed(&self, ticket: &Ticket) -> bool {
        self.closing
            .get(ticket)
            .is_some_and(|c| c.since.elapsed() >= Duration::from_secs(5))
    }
    pub fn poll(&mut self) -> Vec<(Ticket, Report)> {
        let mut events = Vec::new();
        // Finish every ready handoff before signalling failures. A concurrent stop can remove
        // the final consumer and destroy a shared encoder's native context between these steps.
        for out in self.running.values() {
            if out.link.publisher.ready()
                && out.link.code() == NO_STOP
                && !self
                    .closing
                    .values()
                    .any(|closing| closing.pair.overlaps(&out.pair))
            {
                out.link
                    .publisher
                    .begin(&out.link.output, &out.pair, out.borrowed);
            }
        }
        for (ticket, out) in &mut self.running {
            out.link.publisher.check_failure(&out.link.output);
            let code = out.link.code();
            // SAFETY: The controller owns the output until retire moves it into a close task.
            let sent = unsafe { sys::obs_output_get_total_bytes(out.link.output.ptr()) };
            let submitted = Some(sent.saturating_add(out.link.publisher.queued_bytes()));
            if code == NO_STOP
                && let Some(pressure) = out.progress.check(out.since.elapsed(), sent, submitted)
            {
                let failure = match pressure {
                    Pressure::Backlog => Failure::Congested,
                    Pressure::Startup | Pressure::Stall => Failure::Stalled,
                };
                events.push((ticket.clone(), Report::Ended(failure)));
                continue;
            }
            if code != NO_STOP {
                let failure = match code {
                    -2 => Failure::ConnectFailed,
                    -3 => Failure::InvalidStream,
                    -5 => Failure::Disconnected,
                    -8 => Failure::Encoder,
                    -10 => Failure::Congested,
                    value => Failure::Unknown(value),
                };
                events.push((ticket.clone(), Report::Ended(failure)));
            } else if !out.started
                && out.link.flags.started.load(Ordering::Acquire)
                && out.link.publisher.has_video()
            {
                // A late join can wait an entire GOP. An accepted socket is not live video.
                out.started = true;
                events.push((ticket.clone(), Report::Started));
            }
        }
        for (ticket, finished) in self.closing.extract_if(|_, v| v.task.is_finished()) {
            let _ = finished.task.join();
            drop(finished.pair);
            events.push((ticket, Report::Drained));
        }
        events
    }

    pub fn metrics(&mut self, ticket: &Ticket, now: Duration) -> (Option<u64>, Option<i32>) {
        let Some(running) = self.running.get_mut(ticket).filter(|out| out.started) else {
            return (None, None);
        };
        let ptr = running.link.output.ptr();
        // SAFETY: This map holds the only transport owner until the close handoff.
        unsafe {
            let kbps = running
                .rate
                .sample(now, sys::obs_output_get_total_bytes(ptr));
            let drops = (!running.srt).then(|| sys::obs_output_get_frames_dropped(ptr));
            (kbps, drops)
        }
    }
    pub fn busy(&self) -> bool {
        !self.running.is_empty() || !self.closing.is_empty()
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        for ticket in self.running.keys().cloned().collect::<Vec<_>>() {
            self.retire(&ticket);
        }
        // No native thread may execute our code after OBS unloads the module.
        for (_, entry) in self.closing.drain() {
            let _ = entry.task.join();
        }
    }
}
