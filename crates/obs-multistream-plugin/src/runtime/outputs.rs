use super::*;

impl Session {
    pub(super) fn apply(&mut self, effects: Vec<Effect>, now: Duration, worker: &Worker) {
        self.dirty |= !effects.is_empty();
        let mut effects = effects.into_iter();
        while let Some(effect) = effects.next() {
            match effect {
                Effect::Begin(ticket, target) => {
                    self.reasons.remove(&ticket.id);
                    self.metrics.remove(&ticket.id);
                    if let Err(reason) = self.admit(&target, effects.as_slice()) {
                        self.fail(&ticket, Failure::Capacity, reason, now, worker);
                    } else if self.writing.contains_key(&ticket.id) {
                        self.fail(
                            &ticket,
                            Failure::InvalidStream,
                            tr("plugin.keychain_saving_in_progress"),
                            now,
                            worker,
                        );
                    } else if target.encoding.device.is_some() {
                        if let Err(error) = self.refresh_devices() {
                            self.fail(&ticket, Failure::Encoder, error, now, worker);
                        } else {
                            self.probing_starts.insert(ticket, target);
                        }
                    } else {
                        self.authorize(ticket, target, now, worker);
                    }
                }
                Effect::Stop(ticket) | Effect::Drain(ticket) => {
                    self.probing_starts.remove(&ticket);
                    self.attempts.remove(&ticket);
                    if self.media.retire(&ticket) {
                        self.receive_report(&ticket, Report::Drained, now, worker);
                    }
                }
            }
        }
    }

    pub(super) fn authorize(
        &mut self,
        ticket: Ticket,
        target: Box<Target>,
        now: Duration,
        worker: &Worker,
    ) {
        if self.secrets.contains_key(&ticket.id) {
            self.launch(&ticket, &target, now, worker);
        } else if let Some(item) = self.profile.reference(&ticket.id) {
            if worker.submit(Task::Read(ticket.clone(), item.clone())) {
                self.attempts.insert(ticket, target);
            } else {
                self.fail(
                    &ticket,
                    Failure::InvalidStream,
                    tr("plugin.keychain_queue_full"),
                    now,
                    worker,
                );
            }
        } else if target.protocol == Protocol::Srt && !target.srt_encrypted {
            self.launch(&ticket, &target, now, worker)
        } else {
            self.fail(
                &ticket,
                Failure::InvalidStream,
                tr("plugin.register_credentials"),
                now,
                worker,
            );
        }
    }

    pub(super) fn launch(
        &mut self,
        ticket: &Ticket,
        target: &Target,
        now: Duration,
        worker: &Worker,
    ) {
        let blank = Secret {
            key: Default::default(),
            password: Default::default(),
        };
        let secret = self.secrets.get(&ticket.id).unwrap_or(&blank);
        if let Err(error) = self.media.begin(ticket, target, secret) {
            let (failure, notice) = match error {
                MediaError::Hardware => {
                    (Failure::Encoder, tr("plugin.check_available_hw_encoders"))
                }
                MediaError::Main => (
                    Failure::Encoder,
                    tr("plugin.check_main_stream_hw_video_audio"),
                ),
                MediaError::Incompatible => (
                    Failure::Encoder,
                    tr("plugin.output_format_differs_from_main_stream"),
                ),
                MediaError::Encoder => (
                    Failure::Encoder,
                    tr("plugin.encoder_init_failed_check_device_sessions"),
                ),
                MediaError::Protocol => (
                    Failure::InvalidStream,
                    tr("plugin.no_supported_obs_stream_module"),
                ),
                MediaError::Setup => (
                    Failure::InvalidStream,
                    tr("plugin.check_output_and_auth_settings"),
                ),
            };
            self.fail(ticket, failure, notice, now, worker);
        }
    }

    pub(super) fn fail(
        &mut self,
        ticket: &Ticket,
        error: Failure,
        reason: &'static str,
        now: Duration,
        worker: &Worker,
    ) {
        self.receive_report(ticket, Report::Ended(error), now, worker);
        self.reasons.insert(ticket.id.clone(), reason);
    }

    fn receive_report(&mut self, ticket: &Ticket, report: Report, now: Duration, worker: &Worker) {
        if self.group.ticket(&ticket.id) != Some(ticket) {
            return;
        }
        self.dirty = true;
        let actions = self.group.report(ticket, report, now);
        if let Report::Ended(failure) = report {
            self.reasons.insert(
                ticket.id.clone(),
                match failure {
                    Failure::Disconnected => tr("plugin.server_disconnected"),
                    Failure::Congested => tr("plugin.slow_output"),
                    Failure::Stalled => tr("plugin.transport_stalled"),
                    Failure::ConnectFailed => tr("plugin.connection_failed_check_server_security"),
                    Failure::Encoder => tr("plugin.encoder_stopped"),
                    _ => tr("plugin.check_output_format_and_auth_settings"),
                },
            );
        }
        if report == Report::Drained {
            self.metrics.remove(&ticket.id);
            if !self.group.busy(&ticket.id) {
                self.secrets.remove(&ticket.id);
            }
        }
        self.apply(actions, now, worker);
    }

    pub(super) fn pump(&mut self, now: Duration, worker: &Worker) {
        self.poll_devices(now, worker);
        for (ticket, report) in self.media.poll() {
            self.receive_report(&ticket, report, now, worker);
        }
        let actions = self.group.tick(now);
        self.apply(actions, now, worker);
        if now >= self.next_sample && (self.media.busy() || self.waiting()) {
            self.next_sample = now.saturating_add(Duration::from_secs(1));
            for t in &self.profile.config().targets {
                if let Some(ticket) = self.group.ticket(&t.id) {
                    self.metrics
                        .insert(t.id.clone(), self.media.metrics(ticket, now));
                }
            }
            self.dirty = true;
        }
    }
}
