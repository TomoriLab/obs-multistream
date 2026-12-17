use super::{
    input::{Edited, Field},
    theme::{AppearanceMode, RADIUS, SurfaceContext, Theme},
};
use crate::ipc::{self, Backend, Session};
use gpui::{
    Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, Role, Window, div, prelude::*, px,
};
use obs_multistream_destinations::{
    Control, Encoder, Platform, Protocol, Target,
    wire::{Command, Message, Request, Row},
};
use obs_multistream_settings::{
    editor::Editor,
    recommend::{self, Plan, Recommendation, Selection},
    workflow::{FieldKey, StartTicket},
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

mod components;
mod devices;
mod encoding;
mod events;
mod icons;
mod layout;
mod platforms;
mod review;
mod server;
mod transfer;
mod welcome;
use components::{Style, button, caption, heading, line, row, stack};
use icons::Icon;
use transfer::{Direction, FileView};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Page {
    Server,
    Encoding,
    Platforms,
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Input {
    Target(FieldKey),
    PresetName,
    Upload,
    Reserved,
    Sessions,
}

#[derive(Clone, Debug)]
enum Confirm {
    Delete,
    RemovePreset(String),
    UpdatePreset(String),
    Forget,
    Start(StartTicket),
    Revert,
    Close,
    SharedPlan(Rc<Recommendation>),
}

#[derive(Clone, Debug)]
enum Action {
    Select(String),
    Toggle(String),
    Switch(Page),
    Add,
    Copy,
    Ask(Confirm),
    Confirm,
    Cancel,
    Control(Control),
    Protocol(Protocol),
    Platform(Platform),
    UseTwitchServer {
        target: String,
        epoch: u64,
        serial: u64,
        revision: u64,
    },
    Backend(Encoder),
    Tuning(obs_multistream_destinations::NvencTuning),
    OpenDevices,
    RefreshDevices,
    Auto,
    Plaintext,
    Secure,
    LinkPreset(String),
    DetachPreset,
    NewPreset,
    Fps(u8),
    UpdateLimits,
    ClearLimits,
    Recommend(Selection, Option<Rc<Recommendation>>),
    Credential,
    Save,
    InspectStart,
    ReviewSelection,
    File(Direction),
    AcceptFile,
    Appearance(AppearanceMode),
}

pub(crate) struct Settings {
    editor: Editor,
    backend: Backend,
    focus: FocusHandle,
    dismiss: FocusHandle,
    accept_dialog: FocusHandle,
    devices: devices::DevicePicker,
    page: Page,
    inputs: HashMap<Input, Entity<Field>>,
    invalid: HashSet<Input>,
    confirm: Option<Confirm>,
    transfer: Option<FileView>,
    preset_name: String,
    upload: String,
    reserved: String,
    sessions: String,
    error: Option<String>,
    edited: bool,
    backdrop: gpui::WindowBackgroundAppearance,
}

impl Settings {
    pub fn new(session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.devices.is_open() {
                this.dismiss_devices(window, cx);
            }
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            if this.devices.is_open() {
                this.dismiss_devices(window, cx);
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |view, cx| view.allow_close(cx))
                .unwrap_or(true)
        });
        if let Some(updates) = session.updates {
            // Quitting this process must not wait for the writer or stop any stream.
            cx.spawn_in(window, async move |weak, cx| {
                while let Ok(message) = updates.recv().await {
                    if cx
                        .update(|window, cx| {
                            if matches!(message, Message::Focus) {
                                window.activate_window();
                                cx.activate(true);
                            }
                            let _ = weak.update(cx, |this, cx| {
                                // A committed revision can drop the focused input. Restore the
                                // window shortcut context without stealing focus from other controls.
                                let editing = this
                                    .inputs
                                    .values()
                                    .any(|field| field.read(cx).is_focused(window));
                                let selecting = this.devices.is_open();
                                let transferring = this.transfer.is_some();
                                let sharing = matches!(this.confirm, Some(Confirm::SharedPlan(_)));
                                this.receive(message);
                                if (editing && this.inputs.is_empty())
                                    || (selecting && !this.devices.is_open())
                                    || (transferring && this.transfer.is_none())
                                    || (sharing && this.confirm.is_none())
                                {
                                    this.focus.focus(window, cx);
                                }
                                cx.notify();
                            });
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = cx.update(|window, cx| {
                    let _ = weak.update(cx, |this, _| this.abandon_transfer());
                    window.remove_window();
                });
            })
            .detach();
        }
        let demo = matches!(session.backend, Backend::Demo);
        let mut editor = Editor::new(session.initial);
        if demo {
            editor.selected = Some("youtube".into());
        }
        Self {
            editor,
            backend: session.backend,
            focus,
            dismiss: cx.focus_handle(),
            accept_dialog: cx.focus_handle(),
            devices: devices::DevicePicker::new(cx),
            page: if demo { Page::Platforms } else { Page::Server },
            inputs: HashMap::new(),
            invalid: HashSet::new(),
            confirm: None,
            transfer: None,
            preset_name: String::new(),
            upload: if demo { "40".into() } else { String::new() },
            reserved: if demo { "6.16".into() } else { String::new() },
            sessions: if demo { "2".into() } else { String::new() },
            error: None,
            edited: false,
            backdrop: gpui::WindowBackgroundAppearance::Opaque,
        }
    }

    fn allow_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.devices.clear();
        self.abandon_transfer();
        if self.editor.dirty() || !self.invalid.is_empty() || self.editor.pending() {
            self.confirm = Some(Confirm::Close);
            cx.notify();
            false
        } else {
            true
        }
    }

    fn clear_fields(&mut self) {
        self.inputs.clear();
        self.invalid.clear();
    }

    fn receive(&mut self, msg: Message) {
        let epoch = self.editor.snapshot.epoch;
        let serial = self.editor.snapshot.serial;
        let revision = self.editor.snapshot.config.revision;
        let program = self.editor.snapshot.program;
        self.editor.receive(msg);
        self.check_transfer();
        self.check_devices();
        if epoch != self.editor.snapshot.epoch {
            self.page = Page::Server;
            self.clear_fields();
            self.preset_name.clear();
            self.confirm = None;
            self.error = None;
            self.upload.clear();
            self.reserved.clear();
            self.sessions.clear();
        } else if revision != self.editor.snapshot.config.revision {
            self.confirm = None;
            if !self.editor.dirty() {
                self.clear_fields();
            }
        } else if serial != self.editor.snapshot.serial {
            self.confirm = None;
        } else if program != self.editor.snapshot.program
            && matches!(self.confirm, Some(Confirm::SharedPlan(_)))
        {
            self.confirm = None;
            self.error = Some(obs_multistream_i18n::tr("settings.error.no_recommendation").into());
        }
    }

    fn input(
        &mut self,
        key: Input,
        label: &'static str,
        value: impl ToString,
        cx: &mut Context<Self>,
    ) -> Entity<Field> {
        if let Some(field) = self.inputs.get(&key) {
            return field.clone();
        }
        let field = cx.new(|cx| Field::new(label, &value.to_string(), cx));
        cx.subscribe(&field, move |this, entity, change: &Edited, cx| {
            if this
                .inputs
                .get(&key)
                .is_none_or(|e| e.entity_id() != entity.entity_id())
            {
                return;
            }
            if this.editor.pending() {
                this.clear_fields();
                cx.notify();
                return;
            }
            this.confirm = None;
            this.error = None;
            this.editor.status.clear();
            match key {
                Input::Target(k) => match this.editor.change_field(k, &change.0) {
                    Ok(()) => {
                        this.invalid.remove(&key);
                    }
                    Err(error) => {
                        this.invalid.insert(key);
                        this.error = Some(error);
                    }
                },
                Input::Upload => this.upload = change.0.clone(),
                Input::Reserved => this.reserved = change.0.clone(),
                Input::Sessions => this.sessions = change.0.clone(),
                Input::PresetName => this.preset_name = change.0.clone(),
            }
            cx.notify();
        })
        .detach();
        self.inputs.insert(key, field.clone());
        field
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if self.device_key(event, window, cx) || event.prefer_character_input {
            return;
        }
        if self.confirm.is_some() {
            match stroke.key.as_str() {
                "escape" => self.dispatch(Action::Cancel, window, cx),
                "tab" => {
                    if self.dismiss.is_focused(window) {
                        self.accept_dialog.focus(window, cx);
                    } else {
                        self.dismiss.focus(window, cx);
                    }
                }
                "enter" | "space" => return,
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        match stroke.key.as_str() {
            "l" | "L"
                if stroke.modifiers.secondary(cx) && stroke.modifiers.shift && !event.is_held =>
            {
                let mode = if AppearanceMode::get(cx).is_light(window.appearance()) {
                    AppearanceMode::Dark
                } else {
                    AppearanceMode::Light
                };
                self.dispatch(Action::Appearance(mode), window, cx);
            }
            "n" if stroke.modifiers.secondary(cx) && !event.is_held => {
                self.dispatch(Action::Add, window, cx)
            }
            "1" | "2" | "3" | "4" if stroke.modifiers.secondary(cx) && !event.is_held => {
                let page = match stroke.key.as_str() {
                    "1" => Page::Server,
                    "2" => Page::Encoding,
                    "3" => Page::Platforms,
                    _ => Page::Review,
                };
                self.dispatch(Action::Switch(page), window, cx);
            }
            "tab" if stroke.modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "escape" if self.confirm.is_some() || self.transfer.is_some() => {
                self.dispatch(Action::Cancel, window, cx)
            }
            "s" if stroke.modifiers.secondary(cx) && !event.is_held && self.editor.dirty() => {
                self.dispatch(Action::Save, window, cx)
            }
            "w" if stroke.modifiers.secondary(cx) && !event.is_held => {
                if self.allow_close(cx) {
                    window.remove_window()
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
