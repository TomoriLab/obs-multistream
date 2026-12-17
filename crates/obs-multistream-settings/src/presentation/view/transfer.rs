//! The native picker chooses one path. The GPUI process never asks the host for credentials.
use super::*;
use gpui::{AsyncWindowContext, PathPromptOptions};
use obs_multistream_destinations::{Encoding, Preset, domain::transfer::TransferError};
use obs_multistream_i18n::{tr, trf};
use obs_multistream_settings::{
    application::transfer::{Preview, Transfer},
    storage::{self, FileError},
};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug)]
pub(super) enum Direction {
    Import,
    Export,
}

pub(super) enum FileView {
    Export(Transfer),
    Pending(Transfer),
    Import(Preview),
}

impl FileView {
    fn request(&self) -> &Transfer {
        match self {
            Self::Import(review) => review.request(),
            Self::Export(ticket) | Self::Pending(ticket) => ticket,
        }
    }

    pub(super) fn render(&self, theme: Theme, cx: &mut Context<Settings>) -> Div {
        let (title, explanation, action) = match self {
            Self::Export(_) => (
                tr("settings.transfer.export_title"),
                tr("settings.transfer.export_notice"),
                Some(tr("settings.transfer.choose")),
            ),
            Self::Import(_) => (
                tr("settings.transfer.import_title"),
                tr("settings.transfer.import_notice"),
                Some(tr("settings.transfer.append")),
            ),
            Self::Pending(_) => (
                tr("settings.transfer.pending"),
                tr("settings.transfer.pending_note"),
                None,
            ),
        };
        let mut list = stack()
            .w_full()
            .p(px(24.))
            .child(caption(theme, explanation));
        match self {
            Self::Export(ticket) => {
                list = summary(list, &ticket.base().targets, &ticket.base().presets, theme);
            }
            Self::Import(review) => {
                let count = review.plaintext();
                if count > 0 {
                    list = list.child(
                        div()
                            .text_color(theme.warn)
                            .child(trf("settings.transfer.plaintext", &[("count", &count)])),
                    );
                }
                list = summary(list, review.targets(), review.presets(), theme);
            }
            Self::Pending(_) => {}
        }
        let mut actions = row()
            .flex_none()
            .justify_end()
            .px(px(24.))
            .py(px(20.))
            .child(button(
                cx,
                theme,
                Action::Cancel,
                tr("settings.action.cancel"),
                Style::Normal,
            ));
        if let Some(label) = action {
            actions = actions.child(button(cx, theme, Action::AcceptFile, label, Style::Primary));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.panel)
            .child(
                div()
                    .p(px(24.))
                    .text_size(px(23.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(line(theme))
            .child(
                div()
                    .id("settings-transfer")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(line(theme))
            .child(actions)
    }
}

fn video(encoding: &Encoding) -> String {
    let engine = components::encoder_name(encoding.encoder);
    if encoding.encoder == Encoder::Main {
        return engine.into();
    }
    format!(
        "{engine} · {} × {} · {} kbps",
        encoding.width, encoding.height, encoding.video_kbps
    )
}

fn summary(mut list: Div, targets: &[Target], presets: &[Preset], theme: Theme) -> Div {
    list = list.child(heading(trf(
        "settings.transfer.counts",
        &[("targets", &targets.len()), ("presets", &presets.len())],
    )));
    for target in targets {
        let encoding = presets
            .iter()
            .find(|p| target.preset_id.as_ref() == Some(&p.id))
            .map_or_else(
                || video(&target.encoding),
                |p| format!("{} · {}", p.name, video(&p.encoding)),
            );
        let mut card = stack()
            .w_full()
            .p(px(14.))
            .gap(px(4.))
            .bg(theme.canvas)
            .rounded(px(RADIUS))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(target.name.clone()),
            )
            .child(
                div()
                    .text_color(theme.accent)
                    .child(target.endpoint.clone()),
            )
            .child(caption(
                theme,
                format!(
                    "{} · {encoding}",
                    components::protocol_name(target.protocol)
                ),
            ));
        if target.is_plaintext() {
            card = card
                .child(caption(theme, tr("settings.transfer.unencrypted")).text_color(theme.warn));
        }
        list = list.child(card);
    }
    if !presets.is_empty() {
        list = list.child(heading(tr("settings.preset.heading")));
        for preset in presets {
            list =
                list.child(div().child(format!("{} · {}", preset.name, video(&preset.encoding))));
        }
    }
    list
}

impl Settings {
    pub(super) fn file_actions(
        &self,
        window: &Window,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let ready = !self.editor.dirty() && !self.editor.pending() && self.invalid.is_empty();
        let config = &self.editor.snapshot.config;
        let populated = !config.targets.is_empty() || !config.presets.is_empty();
        let narrow = window.viewport_size().width < px(850.);
        let mut group = row().w_full().flex_none().flex_nowrap().gap(px(5.));
        for (direction, label, enabled) in [
            (Direction::Import, tr("settings.transfer.import"), ready),
            (
                Direction::Export,
                tr("settings.transfer.export"),
                ready && populated,
            ),
        ] {
            group = group.child(
                button(
                    cx,
                    theme,
                    Action::File(direction),
                    label,
                    if enabled {
                        Style::Quiet
                    } else {
                        Style::Disabled
                    },
                )
                .min_w(px(0.))
                .flex_1()
                .px(px(2.))
                .text_size(px(if narrow { 11. } else { 13. })),
            );
        }
        group
    }

    pub(super) fn begin_file(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let request = Transfer::begin(&self.editor).ok_or(tr("settings.transfer.unavailable"))?;
        self.clear_fields();
        self.focus.focus(window, cx);
        match direction {
            Direction::Import => self.choose_file(direction, request, window, cx),
            Direction::Export => self.transfer = Some(FileView::Export(request)),
        }
        Ok(())
    }

    pub(super) fn abandon_transfer(&mut self) {
        if let Some(view) = self.transfer.take() {
            view.request().cancel();
        }
    }

    pub(super) fn check_transfer(&mut self) {
        if self
            .transfer
            .as_ref()
            .is_some_and(|view| !view.request().matches_profile(&self.editor))
        {
            self.abandon_transfer();
            self.editor.status = tr("settings.transfer.stale").into();
        }
    }

    pub(super) fn transfer_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(view) = self.transfer.take() else {
            return Ok(());
        };
        self.focus.focus(window, cx);
        match (action, view) {
            (Action::Cancel, view) if view.request().cancel() => {}
            (Action::AcceptFile, FileView::Export(request)) if request.current(&self.editor) => {
                self.choose_file(Direction::Export, request, window, cx);
            }
            (Action::AcceptFile, FileView::Import(review)) => {
                if !review.append(&mut self.editor) {
                    return Err(tr("settings.transfer.stale").into());
                }
                self.editor.status = tr("settings.transfer.appended").into();
                self.page = Page::Server;
                self.clear_fields();
            }
            (_, view) => self.transfer = Some(view),
        }
        Ok(())
    }

    fn choose_file(
        &mut self,
        direction: Direction,
        request: Transfer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transfer = Some(FileView::Pending(request.clone()));
        cx.spawn_in(window, async move |weak, cx| {
            let result = match pick(direction, cx).await {
                Ok(Some(path)) => {
                    let worker = request.clone();
                    cx.background_spawn(async move {
                        match direction {
                            Direction::Import => storage::import(&path, &worker, || events::fresh_id().ok()).map(Some),
                            Direction::Export => storage::export(&path, &worker, || {
                                let mut bytes = [0u8; 16];
                                getrandom::fill(&mut bytes).ok()?;
                                Some(u128::from_be_bytes(bytes))
                            }).map(|()| None),
                        }
                    }).await
                }
                Ok(None) => Err(FileError::Cancelled),
                Err(()) => Err(FileError::Io),
            };
            let _ = cx.update(|window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if !matches!(&this.transfer, Some(FileView::Pending(active)) if active.same_request(&request)) {
                        return;
                    }
                    this.transfer = None;
                    this.focus.focus(window, cx);
                    match result {
                        Ok(Some(review)) if request.current(&this.editor) => {
                            this.transfer = Some(FileView::Import(review));
                        }
                        Ok(Some(_)) => this.error = Some(tr("settings.transfer.stale").into()),
                        Ok(None) => this.editor.status = tr("settings.transfer.saved").into(),
                        Err(FileError::Cancelled) => {}
                        Err(error) => this.error = Some(message(error).into()),
                    }
                    cx.notify();
                });
            });
        }).detach();
    }
}

async fn pick(direction: Direction, cx: &mut AsyncWindowContext) -> Result<Option<PathBuf>, ()> {
    match direction {
        Direction::Import => {
            let picker = cx
                .update(|_, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some(tr("settings.transfer.import").into()),
                    })
                })
                .map_err(|_| ())?;
            let Some(mut files) = picker.await.map_err(|_| ())?.map_err(|_| ())? else {
                return Ok(None);
            };
            if files.len() != 1 {
                return Err(());
            }
            Ok(files.pop())
        }
        Direction::Export => {
            let folder = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(std::env::temp_dir);
            let picker = cx
                .update(|_, cx| cx.prompt_for_new_path(&folder, Some("obs-multistream.json")))
                .map_err(|_| ())?;
            picker.await.map_err(|_| ())?.map_err(|_| ())
        }
    }
}

fn message(error: FileError) -> &'static str {
    match error {
        FileError::Io => tr("settings.transfer.io"),
        FileError::Path => tr("settings.transfer.path"),
        FileError::Exists => tr("settings.transfer.exists"),
        FileError::Unsupported => tr("settings.transfer.unsupported"),
        FileError::Cancelled => tr("settings.transfer.stale"),
        FileError::Data(TransferError::TooLarge) => tr("settings.transfer.too_large"),
        FileError::Data(TransferError::Version) => tr("settings.transfer.error_version"),
        FileError::Data(TransferError::Name) => tr("settings.transfer.error_name"),
        FileError::Data(TransferError::Endpoint) => tr("settings.transfer.error_endpoint"),
        FileError::Data(TransferError::Preset) => tr("settings.transfer.error_preset"),
        FileError::Data(TransferError::Srt) => tr("settings.transfer.error_srt"),
        FileError::Data(TransferError::Retry) => tr("settings.transfer.error_retry"),
        FileError::Data(TransferError::Encoding) => tr("settings.transfer.error_encoding"),
        FileError::Data(TransferError::Invalid) => tr("settings.transfer.invalid"),
        FileError::Data(TransferError::Capacity) => tr("settings.transfer.capacity"),
        FileError::Data(TransferError::Random) => tr("settings.error.random_id"),
    }
}
