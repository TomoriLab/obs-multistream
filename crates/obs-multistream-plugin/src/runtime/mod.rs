//! Connects domain decisions to OBS, the host UI, keychain worker and settings child.
use obs_multistream_i18n::{tr, trf};
mod access;
mod admission;
mod commands;
mod devices;
mod outputs;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::application::{Approval, valid_secret};
use crate::ipc::SettingsProcess;
use crate::keychain::{Answer, Task, Worker};
use crate::obs::{encoders::Main, handles::MediaError, media::Media};
use crate::presentation::{self, Frontend, Prompt};
use obs_multistream_credentials::{Secret, VaultError};
use obs_multistream_destinations::wire::{Command, Message, Request, Row, Snapshot};
use obs_multistream_destinations::{Config, Control, Encoder, Platform, Protocol, Target};
use obs_multistream_profiles::{Profile, Reference};
use obs_multistream_streaming::{Effect, Failure, Group, Report, State, Ticket};

pub enum Input {
    Main(Main),
    EndMain,
    Suspend,
    Reload(PathBuf),
    Shutdown,
    Show,
    Program(Option<obs_multistream_destinations::wire::ProgramFormat>),
    StopAll,
    Individual {
        approval: Approval,
        id: String,
        start: bool,
    },
    Prompt(u64, i32, Secret),
    Vault(Answer),
}

pub struct Connection {
    pub tx: Sender<Input>,
    pub ui: Frontend,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Connection {
    pub fn new(root: PathBuf, path: PathBuf, helper: PathBuf) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let ui = Frontend::default();
        let updates = ui.clone();
        let worker = Worker::start(tx.clone())?;
        let thread = std::thread::Builder::new()
            .name("oms-control".to_owned())
            .spawn(move || {
                let mut app = App::new(root, helper, worker, updates);
                app.load(path);
                app.run(rx)
            })?;
        Ok(Self {
            tx,
            ui,
            thread: Some(thread),
        })
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.tx.send(Input::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct PendingPrompt {
    token: u64,
    id: String,
    approval: Approval,
    forget: bool,
}
type Outcome = Result<&'static str, &'static str>;

struct App {
    clock: Instant,
    root: PathBuf,
    helper: PathBuf,
    ui: Frontend,
    epoch: u64,
    worker: Worker,
    settings: Option<SettingsProcess>,
    session: Option<Session>,
}

struct Session {
    profile: Profile,
    program: Option<obs_multistream_destinations::wire::ProgramFormat>,
    group: Group,
    media: Media,
    probe: crate::obs::devices::Probe,
    probing_starts: HashMap<Ticket, Box<Target>>,
    secrets: HashMap<String, Secret>,
    attempts: HashMap<Ticket, Box<Target>>,
    writing: HashMap<String, Reference>,
    deleting: Option<Reference>,
    deferred: HashSet<String>,
    prompt: Option<PendingPrompt>,
    metrics: BTreeMap<String, (Option<u64>, Option<i32>)>,
    reasons: BTreeMap<String, &'static str>,
    notice: &'static str,
    dirty: bool,
    next_sample: Duration,
}

impl App {
    fn new(root: PathBuf, helper: PathBuf, worker: Worker, ui: Frontend) -> Self {
        Self {
            clock: Instant::now(),
            root,
            helper,
            worker,
            ui,
            epoch: 0,
            settings: None,
            session: None,
        }
    }

    fn load(&mut self, path: PathBuf) {
        self.suspend();
        let Some(epoch) = self.epoch.checked_add(1) else {
            return;
        };
        self.epoch = epoch;
        match Session::open(
            &self.root,
            &path,
            epoch,
            Media::new(crate::obs::encoders::hardware()),
        ) {
            Ok(mut session) => {
                session.clean_retired(&self.worker);
                self.session = Some(session);
            }
            Err(()) => {
                if let Ok(mut ui) = self.ui.lock() {
                    ui.status=Some(serde_json::json!({"epoch":"0","serial":"0","revision":"0","items":[], "notice":tr("plugin.profile_open_failed_check_files_and_instances")}).to_string());
                }
            }
        }
    }

    fn suspend(&mut self) {
        if let Ok(mut ui) = self.ui.lock() {
            ui.settings_open = false;
            ui.prompt = Some(Prompt::Cancel)
        }
        if let Some(mut s) = self.session.take() {
            let effects = s.group.stop_all(self.clock.elapsed());
            s.apply(effects, self.clock.elapsed(), &self.worker);
            // The media owner waits for outstanding teardown before dropping the old profile.
            drop(s)
        }
        self.settings.take();
    }

    fn run(&mut self, rx: Receiver<Input>) {
        'work: loop {
            // Process queued frontend controls before reading a child command or firing a retry.
            while let Ok(input) = rx.try_recv() {
                if matches!(input, Input::Shutdown) {
                    break 'work;
                }
                self.receive(input);
            }
            let now = self.clock.elapsed();
            let mut wait = None;
            if let Some(session) = &mut self.session {
                if let Some(settings) = &mut self.settings
                    && session
                        .process_one(settings, now, &self.worker, &self.ui)
                        .is_err()
                {
                    self.settings.take();
                    session.dirty = true;
                    session.cancel_prompt(&self.ui);
                }
                session.pump(now, &self.worker);
                if session.dirty {
                    let snapshot = session.snapshot();
                    if let Ok(mut ui) = self.ui.lock() {
                        ui.settings_open = self.settings.is_some();
                        ui.status = presentation::json(&snapshot, session.notice);
                    }
                    if let Some(settings) = &mut self.settings
                        && settings.send(Message::Status(snapshot)).is_err()
                    {
                        self.settings.take();
                        if let Ok(mut ui) = self.ui.lock() {
                            ui.settings_open = false;
                        }
                        session.cancel_prompt(&self.ui);
                    }
                    session.dirty = false;
                }
                if session.media.busy() || self.settings.is_some() || session.waiting() {
                    wait = Some(Duration::from_millis(50));
                }
            }
            let event = match wait {
                Some(timeout) => match rx.recv_timeout(timeout) {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                },
                None => match rx.recv() {
                    Ok(event) => event,
                    Err(_) => break,
                },
            };
            if matches!(event, Input::Shutdown) {
                break;
            }
            self.receive(event);
        }
        self.suspend();
    }

    fn receive(&mut self, event: Input) {
        match event {
            Input::Reload(path) => {
                self.load(path);
                return;
            }
            Input::Suspend => {
                self.suspend();
                return;
            }
            _ => {}
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let now = self.clock.elapsed();
        session.dirty = true;
        match event {
            Input::Main(main) => {
                if !main.stamp.live || main.stamp.delayed {
                    session.end_linked_session(&self.ui);
                }
                session.on_main(main, now, &self.worker)
            }
            Input::EndMain => {
                session.end_linked_session(&self.ui);
                session.media.main = Main::default();
                let effects = session.group.main_stopped(now);
                session.apply(effects, now, &self.worker);
            }
            Input::StopAll => {
                session.cancel_prompt(&self.ui);
                let effects = session.group.stop_all(now);
                session.apply(effects, now, &self.worker);
                session.secrets.clear();
                session.notice = tr("plugin.plugin_stop_all_requested");
            }
            Input::Program(next) => session.program = next,
            Input::Show => {
                if let Err(reason) = session.refresh_devices() {
                    session.notice = reason;
                }
                if let Some(settings) = &mut self.settings
                    && settings.send(Message::Focus).is_ok()
                {
                    return;
                }
                self.settings.take();
                match SettingsProcess::launch(&self.helper, session.snapshot()) {
                    Ok(process) => {
                        self.settings = Some(process);
                        session.notice = "";
                    }
                    Err(_) => session.notice = tr("plugin.check_advanced_settings_executable"),
                }
            }
            Input::Individual {
                approval,
                id,
                start,
            } => {
                if session.approval() != approval {
                    session.notice = tr("plugin.stream_state_changed_recheck");
                    return;
                }
                if start {
                    if session.needs_key(&id) {
                        session.notice = session.prompt(&id, false, &self.ui).unwrap_or_else(|e| e);
                    } else {
                        session.notice = session
                            .start(&[id], now, &self.worker)
                            .unwrap_or_else(|e| e);
                    }
                } else {
                    session.cancel_prompt(&self.ui);
                    session.secrets.remove(&id);
                    let effects = session.group.stop(&id, now);
                    session.apply(effects, now, &self.worker);
                    session.notice = "";
                }
            }
            Input::Prompt(token, mode, key) => {
                session.notice = session
                    .submit_secret(token, mode, key, &self.worker)
                    .unwrap_or_else(|e| e)
            }
            Input::Vault(answer) => session.on_vault(answer, now, &self.worker),
            _ => {}
        }
    }
}

impl Session {
    fn open(
        root: &std::path::Path,
        path: &std::path::Path,
        epoch: u64,
        media: Media,
    ) -> Result<Self, ()> {
        let profile = Profile::open(root, path).map_err(|_| ())?;
        let group = Group::new(epoch, profile.config().clone()).map_err(|_| ())?;
        Ok(Self {
            profile,
            program: None,
            group,
            media,
            probe: Default::default(),
            probing_starts: HashMap::new(),
            secrets: HashMap::new(),
            attempts: HashMap::new(),
            writing: HashMap::new(),
            deleting: None,
            deferred: HashSet::new(),
            prompt: None,
            metrics: BTreeMap::new(),
            reasons: BTreeMap::new(),
            notice: "",
            dirty: true,
            next_sample: Duration::ZERO,
        })
    }
    fn approval(&self) -> Approval {
        Approval {
            epoch: self.group.epoch(),
            serial: self.group.serial(),
            revision: self.profile.config().revision,
        }
    }
    fn target(&self, id: &str) -> Option<&Target> {
        self.profile.config().targets.iter().find(|t| t.id == id)
    }

    fn waiting(&self) -> bool {
        self.probe.busy()
            || self
                .profile
                .config()
                .targets
                .iter()
                .any(|t| matches!(self.group.state(&t.id), Some(State::RetryWait { .. })))
    }

    fn snapshot(&self) -> Snapshot {
        let config = self.profile.config();
        let rows = config
            .targets
            .iter()
            .map(|t| {
                let id = t.id.as_str();
                let (state, info) = match self.group.state(id).unwrap_or(State::Idle) {
                    State::Idle => (
                        "idle",
                        if t.control == Control::Linked && !self.group.main_live() {
                            tr("plugin.waiting_for_main_stream")
                        } else if t.control == Control::Linked && self.group.delayed() {
                            tr("plugin.blocked_by_stream_delay")
                        } else if self.secrets.contains_key(id)
                            && self.profile.reference(id).is_none()
                        {
                            tr("plugin.session_only_press_start")
                        } else {
                            ""
                        },
                    ),
                    State::Starting => ("starting", ""),
                    State::Live => ("live", ""),
                    State::Stopping => ("stopping", ""),
                    State::RetryWait { .. } => ("retry", ""),
                    State::Failed(_) => ("failed", tr("plugin.check_output_settings")),
                };
                let detail = if self
                    .group
                    .ticket(id)
                    .is_some_and(|ticket| self.media.delayed(ticket))
                {
                    tr("plugin.cleanup_delayed").to_owned()
                } else if self.writing.contains_key(id) {
                    tr("plugin.keychain_saving_status").to_owned()
                } else if let Some(State::RetryWait { due }) = self.group.state(id) {
                    trf(
                        "plugin.retry",
                        &[
                            (
                                "attempt",
                                &self.group.attempts_used(id).unwrap_or(0).saturating_add(1),
                            ),
                            ("limit", &t.retry_limit),
                            (
                                "seconds",
                                &due.saturating_sub(
                                    self.next_sample.saturating_sub(Duration::from_secs(1)),
                                )
                                .as_secs(),
                            ),
                        ],
                    )
                } else {
                    self.reasons.get(id).copied().unwrap_or(info).to_owned()
                };
                let (kbps, drops) = self.metrics.get(id).copied().unwrap_or_default();
                Row {
                    id: id.to_owned(),
                    state: state.into(),
                    detail,
                    kbps,
                    drops,
                    has_key: self.secrets.contains_key(id) || self.profile.reference(id).is_some(),
                    pending: self.group.pending(id),
                    running_encoding: self
                        .group
                        .current(id)
                        .filter(|_| self.group.pending(id))
                        .map(|target| target.encoding.clone()),
                }
            })
            .collect();
        Snapshot {
            epoch: self.group.epoch(),
            serial: self.group.serial(),
            config: config.clone(),
            rows,
            main_live: self.group.main_live(),
            main_kbps: self.media.main.configured_kbps(),
            program: self.program,
            delayed: self.group.delayed(),
            encoders: self.media.encoders.clone(),
            devices: self.media.inventory.public(),
            probing: self.probe.busy(),
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/plugin/runtime.rs"]
mod tests;
