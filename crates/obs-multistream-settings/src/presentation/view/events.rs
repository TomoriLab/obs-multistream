use super::*;
use obs_multistream_i18n::tr;

impl Settings {
    fn submit(&mut self, command: Command) -> Result<(), String> {
        let id = command.id;
        match &self.backend {
            Backend::Ipc(commands) => {
                if commands.try_send(command).is_err() {
                    self.editor.receive(Message::Reply {
                        id,
                        ok: false,
                        detail: tr("settings.error.send").into(),
                    });
                    return Err(tr("settings.error.connection").into());
                }
            }
            Backend::Demo => {
                for msg in ipc::simulate(&self.editor.snapshot, command) {
                    self.receive(msg);
                }
            }
        }
        Ok(())
    }

    fn request(&mut self, request: Request) -> Result<(), String> {
        let command = self.editor.issue(request)?;
        self.submit(command)
    }

    fn current_id(&self) -> Result<String, String> {
        self.editor
            .selected
            .clone()
            .ok_or_else(|| tr("settings.event.select_target").into())
    }

    fn ask_confirm(&mut self, choice: Confirm) {
        self.confirm = Some(choice);
    }

    fn accept(&mut self, window: &mut Window) -> Result<(), String> {
        match self.confirm.take().ok_or(tr("settings.error.expired"))? {
            Confirm::Delete => {
                self.editor.delete()?;
                self.page = Page::Server;
                self.clear_fields();
            }
            Confirm::RemovePreset(id) => self.editor.remove_preset(&id)?,
            Confirm::UpdatePreset(id) => {
                let encoding = self.editor.effective()?;
                let p = self
                    .editor
                    .draft
                    .presets
                    .iter_mut()
                    .find(|p| p.id == id)
                    .ok_or(tr("settings.error.preset_missing"))?;
                p.encoding = encoding;
                self.editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_target"))?
                    .preset_id = Some(id);
                self.clear_fields();
            }
            Confirm::Forget => self.request(Request::Forget(self.current_id()?))?,
            Confirm::Start(ticket) => {
                let cmd = self.editor.confirm(ticket)?;
                self.submit(cmd)?;
            }
            Confirm::Revert => {
                self.editor.revert();
                self.clear_fields();
            }
            Confirm::Close => window.remove_window(),
            Confirm::SharedPlan(preview) => {
                self.recommend(Selection::Dual(Plan::Shared1080), preview, true)?
            }
        }
        Ok(())
    }

    fn recommend(
        &mut self,
        selection: Selection,
        preview: Rc<Recommendation>,
        confirmed: bool,
    ) -> Result<(), String> {
        if self.page != Page::Platforms || !self.invalid.is_empty() {
            return Err(tr("settings.error.no_recommendation").into());
        }
        let twitch = self
            .editor
            .current()
            .is_some_and(|t| t.platform == Platform::Twitch);
        if self.invalid_budget() {
            return Err(tr("settings.recommend.invalid_budget").into());
        }
        let encoding = preview
            .resolve(&self.editor, self.measured_budget(), selection)
            .ok_or(tr("settings.error.no_recommendation"))?;
        if selection == Selection::Dual(Plan::Shared1080) && !confirmed {
            self.ask_confirm(Confirm::SharedPlan(preview));
            return Ok(());
        }
        self.editor.assign(encoding)?;
        self.editor.status = match selection {
            Selection::Dual(_) => tr("settings.notice.profile_applied"),
            Selection::Single(_, _) if twitch => tr("settings.twitch.applied"),
            Selection::Single(_, _) => tr("settings.notice.single_applied"),
            Selection::Cime(_) => tr("settings.cime.applied"),
        }
        .into();
        self.clear_fields();
        Ok(())
    }

    fn apply(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.transfer.is_some() {
            return self.transfer_action(action, window, cx);
        }
        if matches!(action, Action::Cancel) {
            self.confirm = None;
            return Ok(());
        }
        if matches!(action, Action::Confirm) && matches!(self.confirm, Some(Confirm::Close)) {
            return self.accept(window);
        }
        if self.editor.pending() {
            return Err(tr("settings.notice.pending").into());
        }
        if !self.invalid.is_empty()
            && !matches!(
                action,
                Action::Ask(Confirm::Revert) | Action::Confirm | Action::Ask(Confirm::Close)
            )
        {
            return Err(tr("settings.error.numeric_undo").into());
        }
        if !matches!(action, Action::Confirm) {
            self.confirm = None
        }
        self.editor.status.clear();
        match action {
            Action::Cancel => {}
            Action::Appearance(mode) => {
                cx.set_global(mode);
                cx.refresh_windows();
            }
            Action::File(direction) => self.begin_file(direction, window, cx)?,
            Action::AcceptFile => return Err(tr("settings.error.expired").into()),
            Action::Select(id) => {
                self.editor.selected = Some(id);
                self.clear_fields();
                if self.page == Page::Review {
                    self.page = Page::Server;
                }
            }
            Action::Toggle(id) => {
                if !self.editor.checked.remove(&id) {
                    self.editor.checked.insert(id);
                }
            }
            Action::ReviewSelection => {
                self.page = Page::Review;
                self.clear_fields();
            }
            Action::Switch(page) => {
                self.page = page;
                self.clear_fields();
            }
            Action::Add => {
                self.editor.add(fresh_id()?)?;
                self.page = Page::Server;
                self.clear_fields();
            }
            Action::Copy => {
                self.editor.duplicate(fresh_id()?)?;
                self.page = Page::Server;
                self.clear_fields();
            }
            Action::Ask(q) => self.ask_confirm(q),
            Action::Confirm => self.accept(window)?,
            Action::Control(mode) => self.editor.set_control(mode)?,
            Action::Protocol(protocol) => {
                self.editor.change_protocol(protocol)?;
                self.clear_fields();
            }
            Action::Platform(platform) => {
                self.editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_destination"))?
                    .platform = platform;
            }
            Action::UseTwitchServer {
                target,
                epoch,
                serial,
                revision,
            } => {
                // Only an explicit click for this exact profile and destination may replace a URL.
                let snapshot = &self.editor.snapshot;
                if self.page != Page::Server
                    || snapshot.epoch != epoch
                    || snapshot.serial != serial
                    || snapshot.config.revision != revision
                    || self.editor.current().is_none_or(|current| {
                        current.id != target || current.platform != Platform::Twitch
                    })
                {
                    return Err(tr("settings.error.expired").into());
                }
                self.editor.change_protocol(Protocol::Rtmps)?;
                self.editor
                    .change_field(FieldKey::Endpoint, recommend::TWITCH_RTMPS_SERVER)?;
                self.clear_fields();
                self.editor.status = tr("settings.twitch.server_applied").into();
                // The button disables itself as soon as the official URL is in the draft.
                self.focus.focus(window, cx);
            }
            Action::OpenDevices => self.open_devices(window, cx)?,
            Action::RefreshDevices => {
                self.request(Request::RefreshDevices)?;
                self.focus.focus(window, cx);
            }
            Action::Backend(engine) => {
                self.editor.set_backend(engine)?;
                self.clear_fields();
            }
            Action::Tuning(tuning) => {
                self.editor.set_nvenc_tuning(tuning)?;
                self.clear_fields();
            }
            Action::Auto => {
                let target = self
                    .editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_destination"))?;
                if target.control == Control::Linked {
                    target.auto_start = !target.auto_start
                }
            }
            Action::Plaintext => {
                let target = self
                    .editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_destination"))?;
                target.allow_plaintext = !target.allow_plaintext;
            }
            Action::Secure => {
                let target = self
                    .editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_destination"))?;
                target.allow_plaintext = false;
                target.srt_encrypted = !target.srt_encrypted;
            }
            Action::LinkPreset(id) => {
                self.editor
                    .current_mut()
                    .ok_or(tr("settings.event.select_destination"))?
                    .preset_id = Some(id);
                self.clear_fields();
            }
            Action::DetachPreset => {
                self.editor.detach()?;
                self.clear_fields();
            }
            Action::NewPreset => {
                self.editor
                    .create_preset(fresh_id()?, self.preset_name.clone())?;
                self.preset_name.clear();
                self.clear_fields();
            }
            Action::Fps(divisor) => {
                let mut e = self.editor.effective()?;
                e.fps_divisor = divisor;
                self.editor.assign(e)?;
            }
            Action::UpdateLimits => {
                let limits = recommend::output_limits(&self.upload, &self.reserved, &self.sessions)
                    .ok_or(tr("settings.limits.invalid"))?;
                self.editor.draft.limits = Some(limits);
                self.editor.status = tr("settings.limits.draft").into();
            }
            Action::ClearLimits => {
                self.editor.draft.limits = None;
                self.editor.status = tr("settings.limits.draft").into();
            }
            Action::Recommend(selection, preview) => {
                let preview = preview.ok_or(tr("settings.error.check_platform"))?;
                self.recommend(selection, preview, false)?;
            }
            Action::Credential => self.request(Request::Credential(self.current_id()?))?,
            Action::Save => self.request(Request::Save(self.editor.draft.clone()))?,
            Action::InspectStart => self.ask_confirm(Confirm::Start(self.editor.start_ticket()?)),
        }
        Ok(())
    }

    pub(super) fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.devices.is_open() {
            self.dismiss_devices(window, cx);
            return;
        }
        if self.confirm.is_some() && !matches!(action, Action::Confirm | Action::Cancel) {
            return;
        }
        let added = matches!(action, Action::Add | Action::Copy);
        let shared_confirmation =
            self.confirm.is_some() && matches!(action, Action::Confirm | Action::Cancel);
        let updating_limits = matches!(action, Action::UpdateLimits | Action::ClearLimits);
        self.error = self.apply(action, window, cx).err();
        if added
            && self.error.is_none()
            && let Some(name) = self.editor.current().map(|item| item.name.clone())
        {
            self.input(
                Input::Target(FieldKey::Name),
                tr("settings.connection.name_accessible"),
                name,
                cx,
            )
            .update(cx, |field, cx| field.edit_name(window, cx));
        }
        if (shared_confirmation && self.confirm.is_none())
            || (updating_limits && self.error.is_none())
        {
            // A disabled or removed button cannot continue to receive keyboard shortcuts.
            self.focus.focus(window, cx);
        }
        cx.notify();
    }
}
pub(super) fn fresh_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| tr("settings.error.random_id"))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}
