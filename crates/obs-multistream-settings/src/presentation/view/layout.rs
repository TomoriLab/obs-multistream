use super::super::theme::{RowIndicator, TabIndicator};
use super::*;
use components::{control, dot};
use gpui::{Toggled, linear_color_stop, linear_gradient, rgb};
use obs_multistream_i18n::{tr, trf};

impl Settings {
    fn sidebar(&self, window: &Window, theme: Theme, cx: &mut Context<Self>) -> Div {
        let demo = matches!(&self.backend, Backend::Demo);
        let narrow = window.viewport_size().width < px(885.);
        let rail = theme.metrics.row_indicator == RowIndicator::LeftBar;
        let live = self
            .editor
            .snapshot
            .rows
            .iter()
            .filter(|r| r.state == "live")
            .count();
        let title = row()
            .flex_nowrap()
            .gap(px(10.))
            .px(px(6.))
            .h(px(46.))
            .child(
                div()
                    .size(px(35.))
                    .flex_none()
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0x369dff), 0.),
                        linear_color_stop(rgb(0x154eca), 1.),
                    ))
                    .child(Icon::Split.glyph(24., rgb(0xffffff).into())),
            )
            .child(
                div()
                    .text_size(px(if narrow { 16. } else { 18. }))
                    .font_weight(FontWeight::BOLD)
                    .child("Multistream"),
            );

        let mut nav = div()
            .id("destinations")
            .overflow_y_scroll()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap(px(5.));
        for target in &self.editor.draft.targets {
            let selected = self.editor.selected.as_ref() == Some(&target.id);
            let checked = self.editor.checked.contains(&target.id);
            let info = self.editor.snapshot.rows.iter().find(|r| r.id == target.id);
            let status = info.map_or(tr("settings.sidebar.new"), components::state);
            let color = match info.map(|item| item.state.as_str()) {
                Some("live") => theme.good,
                Some("failed") => theme.danger,
                Some("starting" | "stopping" | "retry") => theme.warn,
                _ => theme.muted.opacity(0.6),
            };
            let highlight = if theme.light {
                rgb(0xd4e6fe).into()
            } else {
                rgb(0x2d4463).into()
            };
            let side = if selected {
                highlight
            } else {
                theme.sidebar.opacity(0.)
            };
            let entry = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_none()
                .relative()
                .gap(px(5.))
                .px(px(if narrow { 6. } else { 10. }))
                .h(px(if narrow { 60. } else { 64. }))
                .rounded(px(if rail { 6. } else { 10. }))
                .bg(side)
                .when(!selected, |e| {
                    e.hover(move |s| s.bg(theme.segment_thumb.opacity(0.52)))
                })
                .when(selected && rail, |e| {
                    e.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(18.))
                            .h(px(28.))
                            .w(px(theme.metrics.left_bar_width_px))
                            .rounded(px(2.))
                            .bg(theme.accent),
                    )
                })
                .child(
                    control(
                        cx,
                        theme,
                        Action::Select(target.id.clone()),
                        target.name.clone(),
                        true,
                    )
                    .aria_selected(selected)
                    .h_full()
                    .min_w(px(0.))
                    .flex_1()
                    .justify_start()
                    .gap(px(if narrow { 6. } else { 10. }))
                    .child(icons::mark(target.protocol, if narrow { 28. } else { 34. }))
                    .child(
                        stack()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(1.))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .overflow_hidden()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(target.name.clone()),
                            )
                            .child(
                                row()
                                    .gap(px(5.))
                                    .flex_nowrap()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(theme.muted)
                                    .child(dot(color))
                                    .child(
                                        div()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(format!(
                                                "{} · {status}",
                                                components::protocol_name(target.protocol)
                                            )),
                                    ),
                            ),
                    ),
                )
                .child(
                    control(
                        cx,
                        theme,
                        Action::Toggle(target.id.clone()),
                        trf("settings.sidebar.select", &[("name", &target.name)]),
                        true,
                    )
                    .size(px(24.))
                    .role(Role::CheckBox)
                    .aria_toggled(if checked {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .child(
                        div()
                            .size(px(17.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(if checked {
                                theme.accent
                            } else {
                                theme.muted.opacity(0.60)
                            })
                            .bg(if checked {
                                theme.accent
                            } else {
                                theme.panel.opacity(0.52)
                            })
                            .when(checked, |d| {
                                d.child(Icon::Checked.glyph(14., theme.on_accent))
                            }),
                    ),
                );
            nav = nav.child(entry);
        }
        let add = control(cx, theme, Action::Add, tr("settings.sidebar.add"), true)
            .h(px(39.))
            .w_full()
            .justify_start()
            .gap(px(9.))
            .px(px(11.))
            .text_color(theme.accent)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |s| s.bg(theme.accent.opacity(0.1)))
            .child(Icon::Plus.glyph(19., theme.accent))
            .child(tr("settings.sidebar.add"));
        nav = nav.child(add);
        let count = self.editor.checked.len();
        let label = trf("settings.sidebar.inspect", &[("count", &count)]);
        let inspect = control(cx, theme, Action::ReviewSelection, label.clone(), true)
            .px(px(12.))
            .w_full()
            .h(px(39.))
            .justify_between()
            .rounded(px(8.))
            .text_color(theme.text)
            .bg(theme.panel.opacity(0.65))
            .border_1()
            .border_color(theme.panel_border)
            .hover(move |s| s.bg(theme.segment_thumb))
            .child(Icon::Review.glyph(18., theme.accent))
            .child(div().flex_1().child(label))
            .child(Icon::Arrow.glyph(14., theme.muted));
        let bottom: gpui::Hsla = if theme.light {
            rgb(0xe5e9f6).into()
        } else {
            rgb(0x202230).into()
        };
        let tint = if theme.backdrop == gpui::WindowBackgroundAppearance::Opaque {
            1.
        } else {
            0.69
        };
        stack()
            .w(px(if narrow { 192. } else { 242. }))
            .h_full()
            .overflow_hidden()
            .px(px(if narrow { 9. } else { 14. }))
            .pt(px(18.))
            .pb(px(14.))
            .gap(px(12.))
            .border_r_1()
            .border_color(theme.line)
            .bg(linear_gradient(
                158.,
                linear_color_stop(theme.sidebar, 0.),
                linear_color_stop(bottom.opacity(tint), 1.),
            ))
            .child(title)
            .child(
                row()
                    .justify_between()
                    .px(px(6.))
                    .mt(px(10.))
                    .child(
                        caption(theme, tr("settings.sidebar.heading"))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        caption(
                            theme,
                            trf("settings.sidebar.live_count", &[("count", &live)]),
                        )
                        .text_size(px(12.))
                        .text_color(if live > 0 {
                            theme.good
                        } else {
                            theme.muted
                        }),
                    ),
            )
            .child(nav)
            .child(inspect)
            .child(self.file_actions(window, theme, cx))
            .child(line(theme))
            .child(self.appearance(theme, cx))
            .child(
                row()
                    .px(px(4.))
                    .gap(px(6.))
                    .flex_nowrap()
                    .child(dot(if self.editor.snapshot.main_live && !demo {
                        theme.good
                    } else {
                        theme.muted.opacity(0.65)
                    }))
                    .child(
                        caption(
                            theme,
                            if demo {
                                tr("settings.sidebar.demo")
                            } else if self.editor.snapshot.delayed {
                                tr("settings.sidebar.delayed")
                            } else if self.editor.snapshot.main_live {
                                tr("settings.sidebar.online")
                            } else {
                                tr("settings.sidebar.offline")
                            },
                        )
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .flex_1(),
                    ),
            )
    }

    pub(super) fn appearance(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let mode = AppearanceMode::get(cx);
        let mut choices = components::track(theme)
            .flex_none()
            .bg(theme.muted.opacity(0.12));
        for choice in AppearanceMode::ALL {
            let (icon, label) = match choice {
                AppearanceMode::System => (Icon::System, tr("settings.theme.system")),
                AppearanceMode::Light => (Icon::Sun, tr("settings.theme.light")),
                AppearanceMode::Dark => (Icon::Moon, tr("settings.theme.dark")),
            };
            let selected = mode == choice;
            choices = choices.child(
                control(cx, theme, Action::Appearance(choice), label, true)
                    .h(px(26.))
                    .w(px(33.))
                    .aria_selected(selected)
                    .rounded(px(theme.metrics.segment_radius))
                    .when(selected, |el| {
                        el.bg(theme.segment_thumb).shadow(theme.segment_shadows())
                    })
                    .when(!selected, |el| {
                        el.hover(move |style| style.bg(theme.segment_thumb.opacity(0.5)))
                    })
                    .child(icon.glyph(16., if selected { theme.accent } else { theme.muted })),
            );
        }
        row()
            .gap(px(4.))
            .px(px(3.))
            .justify_between()
            .child(caption(theme, tr("settings.theme.label")).text_size(px(12.)))
            .child(choices)
    }

    fn title_bar(
        &self,
        selected: Option<&Target>,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let review = self.page == Page::Review;
        let narrow = window.viewport_size().width < px(885.);
        let title = if review {
            tr("settings.preflight.heading").to_owned()
        } else {
            selected.map_or_else(
                || tr("settings.window.heading").into(),
                |target| target.name.clone(),
            )
        };
        let mut head = row().flex_nowrap().w_full().gap(px(12.)).child(
            div()
                .id("page-title")
                .role(Role::Heading)
                .aria_level(1)
                .text_size(px(if narrow { 22. } else { 26. }))
                .line_height(px(34.))
                .font_weight(FontWeight::BOLD)
                .whitespace_nowrap()
                .text_ellipsis()
                .overflow_hidden()
                .min_w(px(0.))
                .child(title),
        );
        if let Some(target) = selected
            && !review
        {
            let control_mode = if target.control == Control::Linked {
                tr("settings.connection.linked")
            } else {
                tr("settings.connection.independent")
            };
            let busy = self.editor.active(&target.id);
            head = head
                .when(!narrow, |el| {
                    el.child(
                        row()
                            .flex_none()
                            .flex_nowrap()
                            .gap(px(5.))
                            .child(Icon::Link.glyph(15., theme.muted))
                            .child(caption(theme, control_mode)),
                    )
                })
                .child(div().flex_1())
                .child(
                    button(
                        cx,
                        theme,
                        Action::Copy,
                        tr("settings.action.duplicate"),
                        Style::Quiet,
                    )
                    .px(px(8.)),
                )
                .child(
                    button(
                        cx,
                        theme,
                        Action::Ask(Confirm::Delete),
                        tr("settings.action.remove_target"),
                        if busy { Style::Disabled } else { Style::Danger },
                    )
                    .px(px(8.)),
                );
        }
        let segment = theme.metrics.tab_indicator == TabIndicator::GroupSelector;
        let mut bar = if segment {
            components::track(theme)
        } else {
            row().flex_nowrap().gap(px(16.))
        };
        let tabs = [
            (
                Page::Server,
                Icon::Connection,
                tr("settings.tab.connection"),
            ),
            (Page::Encoding, Icon::Video, tr("settings.tab.encoding")),
            (Page::Platforms, Icon::Tune, tr("settings.tab.recommend")),
            (Page::Review, Icon::Review, tr("settings.tab.review")),
        ];
        for (page, icon, label) in tabs {
            let current = self.page == page;
            let enabled = page == Page::Review || selected.is_some();
            let ink = if !enabled {
                theme.muted.opacity(0.55)
            } else if current {
                theme.text
            } else {
                theme.muted
            };
            bar = bar.child(
                control(cx, theme, Action::Switch(page), label, enabled)
                    .role(Role::Tab)
                    .aria_selected(current)
                    .relative()
                    .h(px(32.))
                    .gap(px(7.))
                    .text_color(ink)
                    .px(px(if narrow { 9. } else { 15. }))
                    .rounded(px(theme.metrics.segment_radius))
                    .when(current, |el| el.font_weight(FontWeight::SEMIBOLD))
                    .when(segment && current, |el| {
                        el.shadow(theme.segment_shadows()).bg(theme.segment_thumb)
                    })
                    .when(enabled && !current, |el| {
                        el.hover(move |s| s.bg(theme.segment_thumb.opacity(0.6)))
                    })
                    .when(!narrow, |el| {
                        el.child(icon.glyph(17., if current { theme.accent } else { ink }))
                    })
                    .child(label)
                    .when(!segment && current, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(9.))
                                .right(px(9.))
                                .h(px(theme.metrics.pivot_underline_px))
                                .rounded(px(2.))
                                .bg(theme.accent),
                        )
                    }),
            );
        }
        stack()
            .px(px(if narrow { 17. } else { 28. }))
            .pt(px(if narrow { 14. } else { 22. }))
            .pb(px(14.))
            .gap(px(14.))
            .child(head)
            .child(row().child(bar.id("section-tabs").role(Role::TabList)))
    }

    fn confirmation(&self, mut right: Div, theme: Theme, cx: &mut Context<Self>) -> Div {
        if let Some(question) = &self.confirm {
            let (description, title) = match question {
                Confirm::Delete => (
                    tr("settings.confirm.delete").into(),
                    tr("settings.action.remove_target"),
                ),
                Confirm::Forget => (
                    tr("settings.confirm.forget").into(),
                    tr("settings.action.forget"),
                ),
                Confirm::RemovePreset(_) => (
                    tr("settings.confirm.preset_remove").into(),
                    tr("settings.action.preset_remove"),
                ),
                Confirm::UpdatePreset(id) => {
                    let count = self
                        .editor
                        .draft
                        .targets
                        .iter()
                        .filter(|t| t.preset_id.as_ref() == Some(id))
                        .count();
                    (
                        trf("settings.confirm.preset_update", &[("count", &count)]),
                        tr("settings.action.preset_update"),
                    )
                }
                Confirm::Start(ticket) => (
                    trf(
                        "settings.confirm.start",
                        &[
                            ("start", &ticket.ids.len()),
                            (
                                "excluded",
                                &self.editor.checked.len().saturating_sub(ticket.ids.len()),
                            ),
                        ],
                    ),
                    tr("settings.action.start_selected"),
                ),
                Confirm::Revert => (
                    tr("settings.confirm.revert").into(),
                    tr("settings.action.revert"),
                ),
                Confirm::Close if self.editor.pending() => (
                    tr("settings.confirm.close_pending").into(),
                    tr("settings.action.close_pending"),
                ),
                Confirm::Close => (
                    tr("settings.confirm.close").into(),
                    tr("settings.action.close"),
                ),
                Confirm::SharedPlan(_) => (
                    tr("settings.confirm.shared").into(),
                    tr("settings.action.use_shared"),
                ),
            };
            let destructive = matches!(
                question,
                Confirm::Delete
                    | Confirm::Forget
                    | Confirm::RemovePreset(_)
                    | Confirm::Close
                    | Confirm::Revert
            );
            let symbol = if destructive { Icon::Alert } else { Icon::Info };
            let ink = if destructive {
                theme.danger
            } else {
                theme.accent
            };
            let cancel = button(
                cx,
                theme,
                Action::Cancel,
                tr("settings.action.cancel"),
                Style::Normal,
            )
            .track_focus(&self.dismiss)
            .min_w(px(90.));
            let accept = button(
                cx,
                theme,
                Action::Confirm,
                title,
                if destructive {
                    Style::Destructive
                } else {
                    Style::Primary
                },
            )
            .track_focus(&self.accept_dialog)
            .min_w(px(104.));
            let actions = if cfg!(target_os = "windows") {
                row().child(accept).child(cancel)
            } else {
                row().child(cancel).child(accept)
            };
            let tint = if self.backdrop == gpui::WindowBackgroundAppearance::Opaque {
                1.
            } else {
                0.97
            };
            let dialog = stack()
                .id("confirm")
                .role(Role::AlertDialog)
                .aria_label(title)
                .w(px(414.))
                .rounded(px(theme.metrics.panel_radius + 4.))
                .bg(theme.panel.opacity(tint))
                .border_1()
                .border_color(theme.panel_border)
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(14.), gpui::rgba(0x09162747).into())
                        .blur_radius(px(44.)),
                ])
                .p(px(24.))
                .gap(px(14.))
                .child(
                    row()
                        .gap(px(13.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(38.))
                                .rounded(px(19.))
                                .bg(ink.opacity(0.12))
                                .child(symbol.glyph(23., ink)),
                        )
                        .child(heading(title).flex_1()),
                )
                .child(div().text_color(theme.muted).child(description))
                .child(actions.mt(px(9.)).justify_end());
            right = right.child(
                div()
                    .id("dialog-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::rgba(0x07142564))
                    .child(dialog),
            );
        }
        right
    }

    fn footer(&self, right: Div, dirty: bool, theme: Theme, cx: &mut Context<Self>) -> Div {
        let pending = self.editor.pending();
        let validation = {
            if !self.invalid.is_empty() {
                Some(tr("settings.error.check_input").into())
            } else {
                self.editor.draft.validate().err().map(|_| {
                    if let Some(target) = self
                        .editor
                        .draft
                        .targets
                        .iter()
                        .find(|target| target.is_plaintext() && !target.allow_plaintext)
                    {
                        trf("settings.transfer.approve", &[("name", &target.name)])
                    } else if self
                        .editor
                        .draft
                        .targets
                        .iter()
                        .any(|target| target.server_url().is_err())
                    {
                        tr("settings.error.check_endpoint").to_owned()
                    } else {
                        tr("settings.error.check_fields").to_owned()
                    }
                })
            }
        };
        let problem = self.error.as_ref().or(validation.as_ref());
        let message = problem.map(String::as_str).unwrap_or_else(|| {
            if pending {
                tr("settings.footer.pending")
            } else if !self.editor.status.is_empty() {
                &self.editor.status
            } else if dirty {
                tr("settings.footer.unsaved")
            } else {
                tr("settings.footer.saved")
            }
        });
        let apply = button(
            cx,
            theme,
            Action::Save,
            tr("settings.action.save"),
            if !pending && dirty && validation.is_none() {
                Style::Primary
            } else {
                Style::Disabled
            },
        );
        let revert = button(
            cx,
            theme,
            Action::Ask(Confirm::Revert),
            tr("settings.action.undo"),
            if dirty && !pending {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        let buttons = if cfg!(target_os = "windows") {
            row().child(apply).child(revert)
        } else {
            row().child(revert).child(apply)
        };
        right.child(line(theme)).child(
            row()
                .px(px(24.))
                .py(px(14.))
                .child(if problem.is_some() {
                    Icon::Alert.glyph(16., theme.warn)
                } else {
                    Icon::Info.glyph(16., theme.muted)
                })
                .bg(theme.panel.opacity(0.83))
                .flex_none()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.))
                        .child(caption(theme, message).text_color(if problem.is_some() {
                            theme.warn
                        } else {
                            theme.muted
                        })),
                )
                .child(buttons),
        )
    }

    fn editor_body(
        &mut self,
        window: &Window,
        theme: Theme,
        dirty: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let sidebar = self.sidebar(window, theme, cx);
        let selected = self.editor.current().cloned();
        let title = self.title_bar(selected.as_ref(), theme, window, cx);
        let wide = window.viewport_size().width >= px(1010.);
        let content = match (&selected, self.page) {
            (_, Page::Review) => self.review_page(theme, cx),
            (Some(t), Page::Server) => self.server_page(t, theme, cx),
            (Some(t), Page::Encoding) => self.encoding_page(t, theme, cx),
            (Some(t), Page::Platforms) => self.platforms_page(t, theme, wide, cx),
            _ => stack()
                .py(px(42.))
                .child(heading(tr("settings.empty.heading")))
                .child(caption(theme, tr("settings.empty.key")))
                .child(caption(theme, tr("settings.empty.control"))),
        };
        let scroll_id = format!(
            "page:{:?}:{}",
            self.page,
            self.editor.selected.as_deref().unwrap_or("")
        );
        let right = div()
            .flex()
            .flex_col()
            .min_w(px(0.))
            .h_full()
            .flex_1()
            .bg(theme.canvas)
            .child(title)
            .child(
                div()
                    .id(scroll_id)
                    .overflow_y_scroll()
                    .min_h(px(0.))
                    .flex_1()
                    .child(
                        div()
                            .w_full()
                            .child(content)
                            .px(px(if window.viewport_size().width < px(885.) {
                                16.
                            } else {
                                28.
                            }))
                            .pt(px(5.))
                            .pb(px(24.)),
                    ),
            );
        let right = self.footer(right, dirty, theme, cx);
        div()
            .flex()
            .flex_row()
            .size_full()
            .child(sidebar)
            .child(right)
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let context = SurfaceContext {
            transient: self.confirm.is_some() || self.transfer.is_some() || self.devices.is_open(),
            streaming: self.editor.snapshot.main_live
                || self
                    .editor
                    .snapshot
                    .rows
                    .iter()
                    .any(|row| !matches!(row.state.as_str(), "idle" | "failed")),
        };
        let theme = Theme::current(window, AppearanceMode::get(cx), context);
        let dirty = self.editor.dirty() || !self.invalid.is_empty();
        if dirty != self.edited {
            window.set_window_edited(dirty);
            self.edited = dirty;
        }
        if self.backdrop != theme.backdrop {
            self.backdrop = theme.backdrop;
            window.set_background_appearance(self.backdrop);
        }
        self.restore_device_focus(window, cx);
        let body = match &self.transfer {
            Some(view) => view.render(theme, cx),
            None if self.editor.draft.targets.is_empty()
                && self.editor.draft.presets.is_empty()
                && !dirty =>
            {
                self.welcome(theme, cx)
            }
            None => self.editor_body(window, theme, dirty, cx),
        };
        if self.confirm.is_some()
            && !self.dismiss.is_focused(window)
            && !self.accept_dialog.is_focused(window)
        {
            self.dismiss.focus(window, cx);
        }
        let body = self.device_overlay(body.relative(), window, theme, cx);
        let body = self.confirmation(body, theme, cx);
        let font = if cfg!(target_os = "windows") {
            "Segoe UI"
        } else if cfg!(target_os = "macos") {
            ".SystemUIFont"
        } else if obs_multistream_i18n::locale() == "ja" {
            "Noto Sans CJK JP"
        } else {
            "Noto Sans CJK KR"
        };
        div()
            .id("settings")
            .role(Role::Application)
            .aria_label(tr("settings.window.accessible"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .font_family(font)
            .text_size(px(14.))
            .line_height(px(21.))
            .size_full()
            .flex()
            .flex_row()
            .when(
                self.backdrop == gpui::WindowBackgroundAppearance::Opaque,
                |el| el.bg(theme.panel),
            )
            .text_color(theme.text)
            .child(body)
    }
}
