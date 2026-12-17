use super::*;
use components::{encoder_name, state};
use obs_multistream_i18n::{tr, trf};

impl Settings {
    pub(super) fn review_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let plan = self.editor.plan();
        let estimate = self.editor.forecast();
        let mut page = components::panel(theme)
            .child(components::group_title(
                Icon::Review,
                tr("settings.review.heading"),
                theme,
            ))
            .child(caption(theme, tr("settings.review.description")));
        if let Some(limits) = self.editor.snapshot.config.limits {
            page = page.child(caption(
                theme,
                trf(
                    "settings.limits.profile",
                    &[
                        ("kbps", &limits.max_kbps),
                        ("sessions", &limits.max_video_sessions),
                    ],
                ),
            ));
        }
        for target in &self.editor.draft.targets {
            if !self.editor.checked.contains(&target.id) {
                continue;
            }
            let status = plan
                .excluded
                .iter()
                .find(|(id, _)| *id == target.id)
                .map(|(_, msg)| msg.as_str());
            let encoder = self.editor.draft.effective(target).ok().map_or_else(
                || tr("settings.review.verify").to_owned(),
                |e| {
                    if e.encoder == Encoder::Main {
                        tr("settings.review.main").into()
                    } else {
                        trf(
                            "settings.review.profile",
                            &[
                                ("encoder", &encoder_name(e.encoder)),
                                ("width", &e.width),
                                ("height", &e.height),
                                ("video", &e.video_kbps),
                                ("audio", &e.audio_kbps),
                                ("track", &e.track),
                            ],
                        )
                    }
                },
            );
            page = page.child(
                row()
                    .justify_between()
                    .p(px(12.))
                    .bg(theme.canvas)
                    .rounded(px(RADIUS))
                    .child(
                        stack()
                            .gap(px(4.))
                            .child(target.name.clone())
                            .child(caption(theme, encoder)),
                    )
                    .child(
                        caption(theme, status.unwrap_or(tr("settings.review.ready"))).text_color(
                            if status.is_some() {
                                theme.warn
                            } else {
                                theme.good
                            },
                        ),
                    ),
            );
        }
        page = page.child(
            caption(
                theme,
                trf(
                    "settings.review.total",
                    &[
                        ("video", &estimate.combined.video),
                        (
                            "more_video",
                            &estimate
                                .combined
                                .video
                                .saturating_sub(estimate.current.video),
                        ),
                        ("audio", &estimate.combined.audio),
                        (
                            "more_audio",
                            &estimate
                                .combined
                                .audio
                                .saturating_sub(estimate.current.audio),
                        ),
                        (
                            "rate",
                            &format_args!("{:.3}", estimate.combined.kbps as f64 / 1000.),
                        ),
                    ],
                ),
            )
            .text_color(theme.accent),
        );
        if estimate.unknown > 0 {
            page = page.child(
                caption(
                    theme,
                    trf("settings.review.unknown", &[("count", &estimate.unknown)]),
                )
                .text_color(theme.warn),
            )
        }
        if self.editor.draft.targets.iter().any(|target| {
            target.platform == Platform::Cime && self.editor.checked.contains(&target.id)
        }) {
            page = page.child(components::cime_policy(theme));
        }
        if self.editor.draft.targets.iter().any(|target| {
            target.platform == Platform::Twitch && self.editor.checked.contains(&target.id)
        }) {
            page = page.child(components::twitch_policy(theme));
        }
        page = page
            .child(caption(theme, tr("settings.review.included")))
            .child(
                row()
                    .child(button(
                        cx,
                        theme,
                        Action::InspectStart,
                        trf("settings.review.start", &[("count", &plan.eligible.len())]),
                        if !plan.eligible.is_empty() {
                            Style::Primary
                        } else {
                            Style::Disabled
                        },
                    ))
                    .child(caption(
                        theme,
                        trf(
                            "settings.review.excluded",
                            &[("count", &plan.excluded.len())],
                        ),
                    )),
            )
            .child(line(theme))
            .child(heading(tr("settings.review.status")));
        for info in &self.editor.snapshot.rows {
            let name = self
                .editor
                .snapshot
                .config
                .targets
                .iter()
                .find(|t| t.id == info.id)
                .map_or(tr("settings.review.target"), |t| &t.name);
            let rate = info.kbps.map_or_else(
                || tr("settings.review.no_rate").into(),
                |v| format!("{v} kbps"),
            );
            let drops = info.drops.map_or_else(
                || tr("settings.review.no_drops").into(),
                |v| trf("settings.review.drops", &[("count", &v)]),
            );
            page = page.child(
                row()
                    .justify_between()
                    .child(format!("{name} · {}", state(info)))
                    .child(caption(theme, format!("{rate} · {drops}")))
                    .when(!info.detail.is_empty(), |item| {
                        item.child(caption(theme, info.detail.clone()))
                    })
                    .when(info.pending, |item| {
                        item.child(
                            caption(theme, tr("settings.review.next_start")).text_color(theme.warn),
                        )
                    }),
            );
        }
        page
    }
}
