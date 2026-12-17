use obs_multistream_i18n::tr;
use std::collections::BTreeSet;

use obs_multistream_destinations::wire::{Command, Message, Request, Row, Snapshot};
use obs_multistream_destinations::{Config, Control, Platform, Protocol, Target};

/// Preflight start result computed from checked targets against committed state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    pub eligible: Vec<String>,
    pub excluded: Vec<(String, String)>,
}

struct InFlight {
    id: u64,
    // Retained until the matching higher-revision status arrives so Save
    // completion works regardless of Reply/Status arrival order.
    save: Option<Config>,
}

/// Pure state machine for the settings UI without I/O or wall-clock access.
pub struct Editor {
    pub snapshot: Snapshot,
    pub draft: Config,
    pub selected: Option<String>,
    pub checked: BTreeSet<String>,
    pub status: String,
    next_command_id: u64,
    in_flight: Option<InFlight>,
    accepted_save: Option<Config>,
    conflict: bool,
}

impl Editor {
    /// Creates an editor initialized from the first committed snapshot.
    #[must_use]
    pub fn new(snapshot: Snapshot) -> Self {
        let selected = snapshot
            .config
            .targets
            .first()
            .map(|target| target.id.clone());
        let draft = snapshot.config.clone();
        Self {
            snapshot,
            draft,
            selected,
            checked: BTreeSet::new(),
            status: String::new(),
            next_command_id: 1,
            in_flight: None,
            accepted_save: None,
            conflict: false,
        }
    }

    /// Returns whether the local draft differs from the committed snapshot config.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.draft != self.snapshot.config
    }

    /// Returns whether a command is currently in flight awaiting a reply.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.in_flight.is_some() || self.accepted_save.is_some()
    }

    /// Applies an incoming IPC message while enforcing epoch/revision ordering.
    pub fn receive(&mut self, msg: Message) {
        match msg {
            Message::Status(next) => {
                self.receive_status(next);
                self.keep_selection();
            }
            Message::Reply { id, ok, detail } => self.receive_reply(id, ok, detail),
            Message::Focus => {}
        }
    }

    /// Discards local edits and clears any remote-revision conflict.
    pub fn revert(&mut self) {
        if self.pending() {
            return;
        }
        self.draft = self.snapshot.config.clone();
        self.conflict = false;
        self.accepted_save = None;
        self.status.clear();
        self.keep_selection();
    }

    /// Validates a user request and issues a single in-flight command.
    pub fn issue(&mut self, request: Request) -> Result<Command, String> {
        if self.pending() {
            return Err(tr("settings.error.request_pending").to_owned());
        }

        self.validate_request(&request)?;

        let id = self.next_command_id;
        let next_id = id
            .checked_add(1)
            .ok_or_else(|| tr("settings.error.id_exhausted").to_owned())?;
        self.next_command_id = next_id;

        let save = match &request {
            Request::Save(config) => {
                self.accepted_save = None;
                Some(config.clone())
            }
            Request::Credential(_)
            | Request::Forget(_)
            | Request::Start(_)
            | Request::RefreshDevices
            | Request::Activate => None,
        };
        self.in_flight = Some(InFlight { id, save });

        Ok(Command {
            epoch: self.snapshot.epoch,
            serial: self.snapshot.serial,
            revision: self.snapshot.config.revision,
            id,
            request,
        })
    }

    fn receive_status(&mut self, next: Snapshot) {
        if next.epoch < self.snapshot.epoch {
            return;
        }
        if next.epoch > self.snapshot.epoch {
            // Higher epoch resets all session state except the monotonic command ID.
            self.selected = next.config.targets.first().map(|target| target.id.clone());
            self.checked.clear();
            self.draft = next.config.clone();
            self.snapshot = next;
            self.in_flight = None;
            self.accepted_save = None;
            self.conflict = false;
            self.status.clear();
            return;
        }

        if next.config.revision < self.snapshot.config.revision
            || next.serial < self.snapshot.serial
        {
            return;
        }

        if next.serial > self.snapshot.serial {
            // Emergency stops revoke all outstanding start confirmations.
            self.checked.clear();
        }
        if next.config.revision == self.snapshot.config.revision {
            let preserve_draft = self.dirty() || self.conflict;
            self.snapshot = next;
            if !preserve_draft {
                self.draft = self.snapshot.config.clone();
            }
            return;
        }

        if self.matches_pending_save(&next.config) {
            self.snapshot = next;
            self.draft = self.snapshot.config.clone();
            self.conflict = false;
            self.accepted_save = None;
            if let Some(in_flight) = &mut self.in_flight {
                in_flight.save = None;
            }
            self.status.clear();
        } else if self.dirty() || self.conflict {
            self.snapshot = next;
            self.conflict = true;
            self.accepted_save = None;
            self.status = tr("settings.error.remote_change").to_owned();
        } else {
            self.snapshot = next;
            self.draft = self.snapshot.config.clone();
            self.accepted_save = None;
        }
    }

    fn receive_reply(&mut self, id: u64, ok: bool, detail: String) {
        let matches = self
            .in_flight
            .as_ref()
            .is_some_and(|pending| pending.id == id);
        if !matches {
            return;
        }

        if let Some(pending) = self.in_flight.take() {
            if ok {
                if let Some(saved) = pending.save {
                    self.accepted_save = Some(saved);
                }
                self.status = detail;
            } else {
                self.status = if detail.is_empty() {
                    tr("settings.error.rejected").to_owned()
                } else {
                    detail
                };
            }
        }
    }

    fn matches_pending_save(&self, incoming: &Config) -> bool {
        let expected = self
            .in_flight
            .as_ref()
            .and_then(|pending| pending.save.as_ref())
            .or(self.accepted_save.as_ref());
        expected.is_some_and(|saved| {
            config_matches_without_revision(incoming, saved)
                && config_matches_without_revision(incoming, &self.draft)
        })
    }

    pub(super) fn check_start_eligibility(
        &self,
        id: &str,
    ) -> Result<obs_multistream_encoding::Plan, &'static str> {
        if self.pending() {
            return Err(tr("settings.error.previous_request"));
        }
        if self.dirty() || self.conflict {
            return Err(tr("settings.error.unsaved"));
        }

        let target = self
            .snapshot
            .config
            .targets
            .iter()
            .find(|item| item.id == id)
            .ok_or(tr("settings.error.target_missing"))?;
        let row = self
            .snapshot
            .rows
            .iter()
            .find(|item| item.id == id)
            .ok_or(tr("settings.error.state_missing"))?;

        if row.pending {
            return Err(tr("settings.error.busy"));
        }
        if !is_row_inactive(row) {
            return Err(tr("settings.error.already_running"));
        }

        if target.control == Control::Linked {
            if !self.snapshot.main_live {
                return Err(tr("settings.error.main_offline"));
            }
            if self.snapshot.delayed {
                return Err(tr("settings.error.main_delayed"));
            }
        }

        let needs_key = match target.protocol {
            Protocol::Rtmp | Protocol::Rtmps => true,
            Protocol::Srt => target.srt_encrypted,
        };
        if needs_key && !row.has_key {
            return Err(tr("settings.error.key_required"));
        }

        let encoding = self
            .snapshot
            .config
            .effective(target)
            .map_err(|_| tr("settings.error.encoding_invalid"))?;

        if let Some(id) = encoding.device.as_ref() {
            if self.snapshot.probing {
                return Err(tr("settings.error.device_busy"));
            }
            if self
                .snapshot
                .devices
                .iter()
                .filter(|card| card.valid() && card.encoder == encoding.encoder && &card.id == id)
                .count()
                != 1
            {
                return Err(tr("settings.error.device_missing"));
            }
        }
        obs_multistream_encoding::Plan::resolve(
            target,
            &encoding,
            &self.snapshot.encoders,
            self.snapshot.epoch,
        )
        .map_err(|reason| match reason {
            obs_multistream_encoding::PlanError::HardwareUnavailable => {
                tr("settings.error.hardware_missing")
            }
            obs_multistream_encoding::PlanError::BitrateOutOfRange => tr("settings.error.qsv_rate"),
            obs_multistream_encoding::PlanError::InvalidTrack => tr("settings.error.audio_track"),
            obs_multistream_encoding::PlanError::RequiresMain => {
                tr("settings.error.main_requires_link")
            }
            obs_multistream_encoding::PlanError::UnsupportedDevice => {
                tr("settings.error.unsupported_device")
            }
        })
    }

    fn validate_request(&self, request: &Request) -> Result<(), String> {
        match request {
            Request::RefreshDevices if self.snapshot.probing => {
                Err(tr("settings.error.device_busy").to_owned())
            }
            Request::RefreshDevices => Ok(()),
            Request::Activate => Err(tr("settings.error.reserved_command").to_owned()),
            Request::Start(ids) => self.validate_start(ids),
            Request::Credential(id) | Request::Forget(id) => self.validate_credential_target(id),
            Request::Save(config) => self.validate_save(config),
        }
    }

    fn validate_start(&self, ids: &[String]) -> Result<(), String> {
        if self.dirty() || self.conflict {
            return Err(tr("settings.error.save_before_start").to_owned());
        }
        if ids.is_empty() {
            return Err(tr("settings.error.select_start").to_owned());
        }
        let plan = self.plan();
        if ids != plan.eligible.as_slice() {
            return Err(tr("settings.error.stale_selection").to_owned());
        }
        Ok(())
    }

    fn validate_credential_target(&self, id: &str) -> Result<(), String> {
        if self.dirty() || self.conflict {
            return Err(tr("settings.error.save_before_key").into());
        }
        let committed = self
            .snapshot
            .config
            .targets
            .iter()
            .any(|target| target.id == id);
        if !committed {
            return Err(tr("settings.error.saved_target_required").to_owned());
        }
        let inactive = self
            .snapshot
            .rows
            .iter()
            .find(|row| row.id == id)
            .is_some_and(is_row_inactive);
        if !inactive {
            return Err(tr("settings.error.stop_before_key").to_owned());
        }
        Ok(())
    }

    fn validate_save(&self, config: &Config) -> Result<(), String> {
        if self.conflict {
            return Err(tr("settings.error.revision_conflict").to_owned());
        }
        if config != &self.draft || config.revision != self.snapshot.config.revision {
            return Err(tr("settings.error.draft_mismatch").to_owned());
        }
        config
            .validate()
            .map_err(|_| tr("settings.error.invalid_config").to_owned())?;

        // Missing status cannot prove that a previously committed target has stopped.
        for committed in &self.snapshot.config.targets {
            let row = self
                .snapshot
                .rows
                .iter()
                .find(|row| row.id == committed.id)
                .ok_or(tr("settings.error.check_status"))?;
            if is_row_inactive(row) {
                continue;
            }
            let updated = config
                .targets
                .iter()
                .find(|target| target.id == committed.id)
                .ok_or(tr("settings.error.stop_before_delete"))?;
            if committed.platform == Platform::Chzzk
                && self.snapshot.config.effective(committed) != config.effective(updated)
            {
                return Err(tr("settings.error.stop_chzzk").into());
            }
            if busy_target_has_disallowed_edit(committed, updated) {
                return Err(tr("settings.error.live_edit").to_owned());
            }
        }
        Ok(())
    }
}

fn is_row_inactive(row: &Row) -> bool {
    !row.pending && matches!(row.state.as_str(), "idle" | "failed")
}

fn config_matches_without_revision(left: &Config, right: &Config) -> bool {
    left.schema_version == right.schema_version
        && left.limits == right.limits
        && left.targets == right.targets
        && left.presets == right.presets
}

fn busy_target_has_disallowed_edit(committed: &Target, updated: &Target) -> bool {
    committed.id != updated.id
        || committed.protocol != updated.protocol
        || committed.endpoint != updated.endpoint
        || committed.control != updated.control
        || committed.auto_start != updated.auto_start
        || committed.platform != updated.platform
        || committed.retry_limit != updated.retry_limit
        || committed.allow_plaintext != updated.allow_plaintext
        || committed.srt_encrypted != updated.srt_encrypted
        || committed.srt_latency_ms != updated.srt_latency_ms
        || committed.srt_connect_timeout_ms != updated.srt_connect_timeout_ms
}
