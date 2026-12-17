use super::*;

impl Session {
    pub(super) fn needs_key(&self, id: &str) -> bool {
        self.target(id).is_some_and(|t| {
            (t.protocol != Protocol::Srt || t.srt_encrypted)
                && !self.secrets.contains_key(id)
                && self.profile.reference(id).is_none()
        })
    }
    pub(super) fn end_linked_session(&mut self, ui: &Frontend) {
        // An idle linked destination can have a session key before it has a running recipe.
        for target in &self.profile.config().targets {
            if target.control == Control::Linked {
                self.secrets.remove(&target.id);
            }
        }
        self.cancel_prompt(ui);
    }

    pub(super) fn cancel_prompt(&mut self, ui: &Frontend) {
        if self.prompt.take().is_some()
            && let Ok(mut queue) = ui.lock()
        {
            queue.prompt = Some(Prompt::Cancel)
        }
    }
    pub(super) fn prompt(&mut self, id: &str, forget: bool, ui: &Frontend) -> Outcome {
        if self.group.busy(id) || self.writing.contains_key(id) || self.group.stopping() {
            return Err(tr("plugin.stop_target_wait_keychain"));
        }
        let target = self.target(id).ok_or(tr("plugin.destination_not_found"))?;
        let token = getrandom::u64().map_err(|_| tr("plugin.secure_input_open_failed"))?;
        let prompt = Prompt::Open {
            token,
            title: target.name.clone(),
            endpoint: target.endpoint.clone(),
            srt: target.protocol == Protocol::Srt,
            encrypted: target.srt_encrypted,
            has_saved_key: self.profile.reference(id).is_some(),
            forget,
        };
        ui.lock()
            .map_err(|_| tr("plugin.input_window_closed"))?
            .prompt = Some(prompt);
        self.prompt = Some(PendingPrompt {
            token,
            id: id.to_owned(),
            approval: self.approval(),
            forget,
        });
        Ok(tr("plugin.check_credentials_in_obs"))
    }

    pub(super) fn submit_secret(
        &mut self,
        token: u64,
        mode: i32,
        secret: Secret,
        worker: &Worker,
    ) -> Outcome {
        if !self.prompt.as_ref().is_some_and(|p| p.token == token) {
            return Err(tr("plugin.input_expired"));
        }
        let p = self.prompt.take().ok_or(tr("plugin.request_not_found"))?;
        let id = p.id;
        if mode == 0 {
            return Ok("");
        }
        if self.approval() != p.approval || self.group.busy(&id) || self.writing.contains_key(&id) {
            return Err(tr("plugin.stream_state_changed_reenter"));
        }
        self.reasons.remove(&id);
        if p.forget {
            if mode != 3 {
                return Err(tr("plugin.delete_confirmation_required"));
            }
            self.profile
                .forget(&id)
                .map_err(|_| tr("plugin.unbind_existing_key_failed"))?;
            self.secrets.remove(&id);
            self.clean_retired(worker);
            return Ok(tr("plugin.saved_credentials_unlinked"));
        }
        let target = self.target(&id).ok_or(tr("plugin.no_destinations"))?;
        if !valid_secret(target, &secret) {
            return Err(tr("plugin.check_credential_format_length"));
        }
        match mode {
            1 => {
                let reference = self
                    .profile
                    .prepare_key(&id)
                    .map_err(|_| tr("plugin.keychain_prepare_save_failed"))?;
                if !worker.submit(Task::Write(id.clone(), reference.clone(), secret)) {
                    let _ = self.profile.confirm_deleted(&reference);
                    return Err(tr("plugin.keychain_busy_retry_later"));
                }
                self.writing.insert(id, reference);
                Ok(tr("plugin.saving_to_keychain"))
            }
            2 => {
                // A volatile replacement would silently restore the saved key after a stop.
                if self.profile.reference(&id).is_some() {
                    return Err(tr("plugin.forget_before_session"));
                }
                self.secrets.insert(id, secret);
                // The idle row owns its hint. A global notice would survive the next start.
                Ok("")
            }
            _ => Err(tr("plugin.unknown_storage_mode")),
        }
    }

    pub(super) fn on_vault(&mut self, answer: Answer, now: Duration, worker: &Worker) {
        self.finish_vault(answer, now, worker);
        // Any worker result can free space after an earlier queue-full response.
        self.clean_retired(worker);
    }

    fn finish_vault(&mut self, answer: Answer, now: Duration, worker: &Worker) {
        match answer {
            Answer::Read(ticket, result) => {
                let Some(target) = self.attempts.remove(&ticket) else {
                    return;
                };
                if self.group.ticket(&ticket.id) != Some(&ticket)
                    || self.group.state(&ticket.id) != Some(State::Starting)
                {
                    return;
                }
                match result {
                    Ok(secret) => {
                        self.secrets.insert(ticket.id.clone(), secret);
                        self.launch(&ticket, &target, now, worker)
                    }
                    Err(_) => self.fail(
                        &ticket,
                        Failure::InvalidStream,
                        tr("plugin.keychain_access_unavailable"),
                        now,
                        worker,
                    ),
                }
            }
            Answer::Write(id, reference, result) => {
                if self.writing.get(&id) != Some(&reference) {
                    return;
                }
                self.writing.remove(&id);
                self.notice = match result {
                    Ok(()) if self.profile.activate_key(&id, &reference).is_ok() => {
                        self.secrets.remove(&id);
                        tr("plugin.credentials_saved")
                    }
                    Err(
                        VaultError::AlreadyExists
                        | VaultError::VerificationFailed
                        | VaultError::InvalidInput
                        | VaultError::InvalidReference
                        | VaultError::TooLarge,
                    ) => {
                        // No owned item remains after validation, a collision or verified rollback.
                        if self.profile.confirm_deleted(&reference).is_err() {
                            self.deferred.insert(reference.reference().to_owned());
                        }
                        tr("plugin.keychain_save_failed_check_permissions")
                    }
                    _ => tr("plugin.keychain_save_failed_check_permissions"),
                };
            }
            Answer::Delete(reference, result) => {
                if self.deleting.as_ref() != Some(&reference) {
                    return;
                }
                self.deleting = None;
                if matches!(result, Ok(()) | Err(VaultError::NotFound)) {
                    if self.profile.confirm_deleted(&reference).is_ok() {
                        return;
                    }
                    self.notice = tr("plugin.key_cleanup_record_update_failed");
                } else {
                    self.notice = tr("plugin.remaining_keychain_items_cleanup_next_launch");
                }
                // Leave failed items for the next profile open instead of retrying in a tight loop.
                self.deferred.insert(reference.reference().to_owned());
            }
        }
    }

    pub(super) fn clean_retired(&mut self, worker: &Worker) {
        // Reserve queue capacity for interactive requests by retiring one item at a time.
        if self.deleting.is_none()
            && let Some(item) = self.profile.retired().iter().find(|item| {
                !self.writing.values().any(|pending| pending == *item)
                    && !self.deferred.contains(item.reference())
            })
            && worker.submit(Task::Delete(item.clone()))
        {
            self.deleting = Some(item.clone());
        }
    }
}
