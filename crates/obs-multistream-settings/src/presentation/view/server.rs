use super::*;
use components::{choice, input_box, labelled, protocol_name, source};
use obs_multistream_i18n::tr;

impl Settings {
    pub(super) fn server_page(&mut self, t: &Target, theme: Theme, cx: &mut Context<Self>) -> Div {
        let active = self.editor.active(&t.id);
        let twitch = t.platform == Platform::Twitch;
        let unsupported = (twitch || t.platform == Platform::Cime) && t.protocol == Protocol::Srt;
        let row_info = self
            .editor
            .snapshot
            .rows
            .iter()
            .find(|r| r.id == t.id)
            .cloned();
        let saved_key = row_info.as_ref().is_some_and(|r| r.has_key);
        let has_key = saved_key
            && (!twitch
                || self.editor.snapshot.config.targets.iter().any(|old| {
                    old.id == t.id
                        && old.protocol == t.protocol
                        && old.endpoint == t.endpoint
                        && old.allow_plaintext == t.allow_plaintext
                        && old.srt_encrypted == t.srt_encrypted
                }));
        let mut page = components::panel(theme).child(components::group_title(
            Icon::Connection,
            tr("settings.connection.heading"),
            theme,
        ));
        page = page.child(labelled(
            tr("settings.connection.name"),
            self.input(
                Input::Target(FieldKey::Name),
                tr("settings.connection.name_accessible"),
                &t.name,
                cx,
            ),
        ));
        if active {
            page = page
                .child(caption(theme, tr("settings.connection.locked")))
                .child(labelled(
                    tr("settings.connection.server"),
                    div().child(t.endpoint.clone()),
                ))
                .child(labelled(
                    tr("settings.connection.mode"),
                    div().child(format!(
                        "{}  ·  {}  ·  {}",
                        protocol_name(t.protocol),
                        source(t.platform),
                        if t.control == Control::Linked {
                            tr("settings.connection.linked")
                        } else {
                            tr("settings.connection.independent")
                        }
                    )),
                ));
        } else {
            let platforms = [
                Platform::Custom,
                Platform::Chzzk,
                Platform::YouTube,
                Platform::Cime,
                Platform::Twitch,
            ]
            .into_iter()
            .fold(components::track(theme).max_w(px(530.)), |choices, p| {
                // Reserve a little extra width for longer localized labels at 700 px.
                let extra = match p {
                    Platform::Custom => 16.,
                    Platform::YouTube => 7.,
                    _ => 0.,
                };
                choices.child(
                    components::segment(cx, theme, Action::Platform(p), source(p), p == t.platform)
                        .px(px(2.))
                        .flex_basis(px(extra)),
                )
            });
            let protocols = [Protocol::Rtmps, Protocol::Rtmp, Protocol::Srt]
                .into_iter()
                .fold(components::track(theme).max_w(px(430.)), |choices, p| {
                    choices.child(components::segment(
                        cx,
                        theme,
                        Action::Protocol(p),
                        protocol_name(p),
                        p == t.protocol,
                    ))
                });
            page = page
                .child(labelled(tr("settings.connection.platform"), platforms))
                .child(labelled(tr("settings.connection.protocol"), protocols))
                .child(labelled(
                    tr("settings.connection.endpoint"),
                    self.input(
                        Input::Target(FieldKey::Endpoint),
                        tr("settings.connection.endpoint_accessible"),
                        &t.endpoint,
                        cx,
                    ),
                ));
            if twitch {
                let official = t.protocol == Protocol::Rtmps
                    && t.endpoint.trim_suffix('/') == recommend::TWITCH_RTMPS_SERVER;
                let snapshot = &self.editor.snapshot;
                let action = Action::UseTwitchServer {
                    target: t.id.clone(),
                    epoch: snapshot.epoch,
                    serial: snapshot.serial,
                    revision: snapshot.config.revision,
                };
                page = page.child(
                    row()
                        .child(button(
                            cx,
                            theme,
                            action,
                            tr("settings.twitch.official"),
                            if official || self.editor.pending() {
                                Style::Disabled
                            } else {
                                Style::Normal
                            },
                        ))
                        .child(
                            caption(theme, recommend::TWITCH_RTMPS_SERVER)
                                .min_w(px(175.))
                                .flex_1(),
                        ),
                );
                if saved_key && (!official || !has_key) {
                    page = page
                        .child(caption(theme, tr("settings.twitch.rekey")).text_color(theme.warn));
                }
            }
            page = page.child(
                caption(
                    theme,
                    match (t.platform, t.protocol) {
                        (Platform::Twitch, Protocol::Srt) => tr("settings.twitch.protocol"),
                        (Platform::Twitch, _) => tr("settings.twitch.server"),
                        (Platform::Cime, Protocol::Srt) => tr("settings.cime.protocol"),
                        (Platform::Cime, _) => tr("settings.cime.studio"),
                        (_, Protocol::Rtmp) => tr("settings.connection.rtmp_hint"),
                        (_, Protocol::Rtmps) => tr("settings.connection.rtmps_hint"),
                        (_, Protocol::Srt) => tr("settings.connection.srt_hint"),
                    },
                )
                .when(
                    unsupported || (twitch && !t.endpoint.is_empty() && t.server_url().is_err()),
                    |hint| hint.text_color(theme.warn),
                ),
            );
            if t.protocol == Protocol::Srt && !unsupported {
                page = page.child(labelled(
                    "SRT",
                    row()
                        .child(button(
                            cx,
                            theme,
                            Action::Secure,
                            if t.srt_encrypted {
                                tr("settings.connection.encrypted")
                            } else {
                                tr("settings.connection.unencrypted")
                            },
                            choice(t.srt_encrypted),
                        ))
                        .child(input_box(
                            self.input(
                                Input::Target(FieldKey::Latency),
                                tr("settings.connection.latency"),
                                t.srt_latency_ms,
                                cx,
                            ),
                            theme,
                            tr("settings.connection.latency_ms"),
                        ))
                        .child(input_box(
                            self.input(
                                Input::Target(FieldKey::Timeout),
                                tr("settings.connection.timeout"),
                                t.srt_connect_timeout_ms,
                                cx,
                            ),
                            theme,
                            tr("settings.connection.timeout_ms"),
                        )),
                ));
            }
            if t.is_plaintext() && !unsupported {
                page = page
                    .child(
                        caption(theme, tr("settings.connection.plaintext_warning"))
                            .text_color(theme.warn),
                    )
                    .child(button(
                        cx,
                        theme,
                        Action::Plaintext,
                        if t.allow_plaintext {
                            tr("settings.connection.withdraw")
                        } else {
                            tr("settings.connection.approve")
                        },
                        choice(t.allow_plaintext),
                    ));
            }
        }

        let allow_secret =
            !active && !self.editor.dirty() && row_info.is_some() && !self.editor.pending();
        let common = match t.platform {
            Platform::Cime => page
                .child(line(theme))
                .child(components::cime_policy(theme)),
            Platform::Twitch => page
                .child(line(theme))
                .child(components::twitch_policy(theme)),
            _ => page,
        };
        let mut page = components::panel(theme)
            .child(labelled(
                tr("settings.connection.credentials"),
                row()
                    .child(button(
                        cx,
                        theme,
                        Action::Credential,
                        if has_key {
                            tr("settings.connection.replace_key")
                        } else {
                            tr("settings.connection.register_key")
                        },
                        if allow_secret {
                            Style::Normal
                        } else {
                            Style::Disabled
                        },
                    ))
                    .when(has_key, |item| {
                        item.child(button(
                            cx,
                            theme,
                            Action::Ask(Confirm::Forget),
                            tr("settings.connection.forget"),
                            if allow_secret {
                                Style::Danger
                            } else {
                                Style::Disabled
                            },
                        ))
                    })
                    .child(
                        row()
                            .gap(px(5.))
                            .flex_nowrap()
                            .when(has_key, |el| {
                                el.child(Icon::CheckCircle.glyph(16., theme.good))
                            })
                            .child(
                                caption(
                                    theme,
                                    if has_key {
                                        tr("settings.connection.key_ref")
                                    } else {
                                        tr("settings.connection.missing")
                                    },
                                )
                                .text_color(if has_key {
                                    theme.good
                                } else {
                                    theme.muted
                                }),
                            ),
                    ),
            ))
            .child(caption(
                theme,
                if t.protocol == Protocol::Srt && !unsupported {
                    tr("settings.connection.srt_key_hint")
                } else {
                    tr("settings.connection.key_hint")
                },
            ));
        if !active {
            page = page
                .child(line(theme))
                .child(labelled(
                    tr("settings.connection.control"),
                    components::track(theme)
                        .max_w(px(360.))
                        .child(components::segment(
                            cx,
                            theme,
                            Action::Control(Control::Independent),
                            tr("settings.connection.independent"),
                            t.control == Control::Independent,
                        ))
                        .child(components::segment(
                            cx,
                            theme,
                            Action::Control(Control::Linked),
                            tr("settings.connection.linked"),
                            t.control == Control::Linked,
                        )),
                ))
                .child(if t.control == Control::Linked {
                    labelled(
                        tr("settings.connection.automatic"),
                        row()
                            .child(components::toggle(
                                cx,
                                theme,
                                Action::Auto,
                                if t.auto_start {
                                    tr("settings.connection.enabled")
                                } else {
                                    tr("settings.connection.disabled")
                                },
                                t.auto_start,
                            ))
                            .child(caption(theme, tr("settings.connection.link_hint"))),
                    )
                } else {
                    caption(theme, tr("settings.connection.independent_hint"))
                })
                .child(labelled(
                    tr("settings.connection.retries"),
                    row()
                        .child(div().w(px(75.)).child(self.input(
                            Input::Target(FieldKey::Retry),
                            tr("settings.connection.retry_limit"),
                            t.retry_limit,
                            cx,
                        )))
                        .child(caption(theme, tr("settings.connection.retry_hint"))),
                ));
        }
        stack().gap(px(16.)).child(common).child(page)
    }
}
