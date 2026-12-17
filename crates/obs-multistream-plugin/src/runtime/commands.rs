use super::*;

impl Session {
    /// Only one settings mutation is permitted between priority checks for the native dock.
    pub(super) fn process_one(
        &mut self,
        settings: &mut SettingsProcess,
        now: Duration,
        worker: &Worker,
        ui: &Frontend,
    ) -> std::io::Result<()> {
        let Some(cmd) = settings.poll()? else {
            return Ok(());
        };
        let id = cmd.id;
        let result = self.command(cmd, now, worker, ui);
        let ok = result.is_ok();
        let detail = result.unwrap_or_else(|message| message).to_owned();
        self.dirty = true;
        settings.send(Message::Reply { id, ok, detail })
    }

    pub(super) fn command(
        &mut self,
        cmd: Command,
        now: Duration,
        worker: &Worker,
        ui: &Frontend,
    ) -> Outcome {
        if !self.approval().matches(cmd.epoch, cmd.serial, cmd.revision) {
            return Err(tr("plugin.stream_or_settings_changed_recheck"));
        }
        match cmd.request {
            Request::Credential(id) => self.prompt(&id, false, ui),
            Request::Forget(id) => self.prompt(&id, true, ui),
            Request::Save(config) => self.save(config, worker, ui),
            Request::Start(targets) => self.start(&targets, now, worker),
            Request::RefreshDevices => self.refresh_devices(),
            Request::Activate => Err(tr("plugin.unsupported_request")),
        }
    }
    fn save(&mut self, config: Config, worker: &Worker, ui: &Frontend) -> Outcome {
        if !self.writing.is_empty() {
            return Err(tr("plugin.save_after_keychain_finishes"));
        }
        if !self.group.accepts(&config) {
            return Err(tr("plugin.check_settings_stop_changing_destination"));
        }
        for old in &self.profile.config().targets {
            if !self.group.busy(&old.id) {
                continue;
            }
            let new = config
                .targets
                .iter()
                .find(|t| t.id == old.id)
                .ok_or(tr("plugin.cannot_delete_while_streaming"))?;
            if old.platform != new.platform
                || (old.platform == Platform::Chzzk
                    && self.profile.config().effective(old) != config.effective(new))
            {
                return Err(tr("plugin.stop_stream_check_platform_and_url"));
            }
        }
        let preserved: HashSet<_> = self
            .profile
            .config()
            .targets
            .iter()
            .filter(|old| {
                config
                    .targets
                    .iter()
                    .any(|new| new.id == old.id && new.binding() == old.binding())
            })
            .map(|old| old.id.clone())
            .collect();
        self.profile
            .save(config)
            .map_err(|_| tr("plugin.save_failed_check_version_permissions"))?;
        let updated = self.profile.config();
        self.secrets.retain(|id, _| preserved.contains(id));
        self.group
            .update(updated.clone())
            .map_err(|_| tr("plugin.settings_sync_failed"))?;
        self.reasons.retain(|id, _| self.group.busy(id));
        self.cancel_prompt(ui);
        self.clean_retired(worker);
        self.notice = "";
        Ok(tr("plugin.saved"))
    }
    pub(super) fn start(&mut self, ids: &[String], now: Duration, worker: &Worker) -> Outcome {
        if ids.is_empty() || ids.len() > 32 || self.group.stopping() {
            return Err(tr("plugin.cannot_start_now"));
        }
        let mut starts = 0;
        for id in ids {
            // A rejected batch must not silently reserve a restart after drain.
            if matches!(
                self.group.state(id),
                Some(State::Starting | State::Stopping | State::Live)
            ) {
                continue;
            }
            if self.needs_key(id) || self.writing.contains_key(id) {
                if self.target(id).is_some() {
                    self.reasons
                        .insert(id.clone(), tr("plugin.register_credentials"));
                }
                continue;
            }
            let effects = self.group.start(id, now);
            let requested = !effects.is_empty();
            self.apply(effects, now, worker);
            if requested && !matches!(self.group.state(id), Some(State::Failed(_))) {
                starts += 1
            }
        }
        match starts {
            0 => Err(tr("plugin.no_startable_targets_check_main_and_credentials")),
            n if n < ids.len() => Ok(tr("plugin.requested_startable_targets_only")),
            _ => Ok(tr("plugin.stream_start_requested")),
        }
    }

    pub(super) fn on_main(&mut self, main: Main, now: Duration, worker: &Worker) {
        let previous = self.media.main.stamp;
        let latest = main.stamp;
        self.media.main = main;
        if previous.live && previous != latest {
            let stop: Vec<_> = self
                .profile
                .config()
                .targets
                .iter()
                .filter(|t| {
                    self.group
                        .current(&t.id)
                        .is_some_and(|active| active.encoding.encoder == Encoder::Main)
                        && self.group.busy(&t.id)
                })
                .map(|t| t.id.clone())
                .collect();
            for id in stop {
                let effects = self.group.stop(&id, now);
                self.apply(effects, now, worker);
                self.reasons
                    .insert(id, tr("plugin.main_encoder_changed_recheck_required"));
            }
        }
        let effects = if latest.live {
            self.group.main_started(latest.delayed, now)
        } else {
            self.group.main_stopped(now)
        };
        self.apply(effects, now, worker)
    }
}
