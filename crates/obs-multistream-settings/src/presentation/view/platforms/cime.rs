//! CI.ME Standard belongs to the main OBS service. Only Studio's fixed-rate modes edit a draft.
use super::*;
use recommend::{CimeMode, CimeStandard};

fn mode_label(mode: CimeMode) -> &'static str {
    match mode {
        CimeMode::Premium => tr("settings.cime.apply_premium"),
        CimeMode::UhdStable => tr("settings.cime.stable"),
        CimeMode::UhdBalanced => tr("settings.cime.balanced"),
        CimeMode::UhdQuality => tr("settings.cime.quality"),
        CimeMode::UhdMax => tr("settings.cime.maximum"),
    }
}

fn profile_line(mode: CimeMode, program: Option<ProgramFormat>) -> String {
    let r = mode.rendition();
    let fps = recommend::divisor(program, r.width, r.height, r.fps)
        .map_or_else(|| r.fps.to_string(), |d| frame_rate(program, u32::from(d)));
    trf(
        "settings.cime.video",
        &[
            ("width", &r.width),
            ("height", &r.height),
            ("fps", &fps),
            ("seconds", &r.keyframe_sec),
        ],
    )
}

fn standard(theme: Theme) -> Div {
    let guidance = CimeStandard::OFFICIAL;
    components::panel(theme)
        .gap(px(8.))
        .child(components::group_title(
            Icon::Radio,
            tr("settings.cime.standard"),
            theme,
        ))
        .child(caption(
            theme,
            trf(
                "settings.cime.adaptive",
                &[
                    ("height", &guidance.max_height),
                    ("fps", &guidance.max_fps),
                    ("keyframe", &guidance.keyframe_sec),
                    ("audio", &guidance.max_audio_kbps),
                ],
            ),
        ))
        .child(div().text_size(px(13.)).child(tr("settings.cime.ivs")))
}

impl Settings {
    pub(super) fn cime_modes(
        &self,
        preview: Option<Rc<Recommendation>>,
        budget: Option<Budget>,
        theme: Theme,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let program = recommend::program_data(self.editor.snapshot.program);
        let premium = CimeMode::Premium;
        let baseline = CimeMode::UhdStable;
        // Diagnose the source separately so a tight upload budget cannot hide an incompatible GPU.
        // Actual actions still resolve against the full captured budget, including on click.
        let base = self.editor.editing_encoding().ok();
        let source_supports = |mode| {
            base.as_ref().is_some_and(|encoding| {
                recommend::project_cime(program, mode, encoding, &self.editor.snapshot.encoders)
                    .is_some()
            })
        };
        let audio = trf(
            "settings.cime.audio",
            &[
                ("kbps", &premium.rendition().audio_kbps),
                ("khz", &(CimeMode::AUDIO_SAMPLE_RATE_HZ / 1_000)),
            ],
        );
        let mut direct = components::panel(theme)
            .gap(px(8.))
            .child(components::group_title(Icon::Video, "1080p Premium", theme))
            .child(caption(theme, profile_line(premium, program)))
            .child(caption(theme, audio.clone()))
            .child(row().child(mode_button(
                &self.editor,
                premium,
                &preview,
                budget,
                theme,
                cx,
            )))
            .child(caption(theme, tr("settings.cime.premium_url")));
        if preview.is_some() {
            if !source_supports(premium) {
                direct = direct.child(
                    caption(theme, tr("settings.cime.premium_source")).text_color(theme.warn),
                );
            }
            if budget.is_some_and(|b| !b.fits_cime(premium)) {
                direct = direct
                    .child(caption(theme, tr("settings.cime.tight_budget")).text_color(theme.warn));
            }
        }

        let mut uhd = components::panel(theme)
            .gap(px(8.))
            .child(components::group_title(
                Icon::Tune,
                "4K · NVENC H.264",
                theme,
            ))
            .child(caption(theme, profile_line(baseline, program)))
            .child(caption(
                theme,
                format!("{audio} · {}", tr("settings.cime.track")),
            ))
            .child(heading(tr("settings.cime.bitrate")).text_size(px(13.)));
        for pair in [
            [CimeMode::UhdStable, CimeMode::UhdBalanced],
            [CimeMode::UhdQuality, CimeMode::UhdMax],
        ] {
            uhd = uhd.child(pair.into_iter().fold(
                row().flex_nowrap().gap(px(7.)),
                |group, mode| {
                    group.child(mode_button(&self.editor, mode, &preview, budget, theme, cx))
                },
            ));
        }
        if preview.is_some() {
            if budget.is_some_and(|b| !b.fits_cime(CimeMode::UhdMax)) {
                uhd = uhd
                    .child(caption(theme, tr("settings.cime.tight_budget")).text_color(theme.warn));
            }
            if !source_supports(baseline) {
                uhd = uhd
                    .child(caption(theme, tr("settings.cime.uhd_source")).text_color(theme.warn));
            }
        }
        uhd = uhd
            .child(
                stack()
                    .gap(px(3.))
                    .child(caption(theme, tr("settings.cime.common")))
                    .child(caption(theme, tr("settings.cime.p5")))
                    .child(caption(theme, tr("settings.cime.p6"))),
            )
            .child(line(theme))
            .child(caption(
                theme,
                trf(
                    "settings.cime.uhd_studio",
                    &[("minimum", &CimeMode::UHD_GUIDE_MIN_SYMMETRIC_MBPS)],
                ),
            ));

        let hd = stack().gap(px(14.)).child(direct).child(standard(theme));
        let modes = if wide {
            row()
                .flex_nowrap()
                .gap(px(14.))
                .items_stretch()
                .child(hd.flex_1().min_w(px(0.)))
                .child(uhd.flex_1().min_w(px(0.)))
        } else {
            stack().gap(px(14.)).child(hd).child(uhd)
        };
        let mut result = stack().gap(px(10.)).child(modes);
        if program.is_some_and(|p| p.sample_rate != CimeMode::AUDIO_SAMPLE_RATE_HZ) {
            result = result
                .child(caption(theme, tr("settings.cime.sample_warning")).text_color(theme.warn));
        }
        result.child(components::cime_policy(theme))
    }
}

/// Resolve the same selection again on click so an earlier card cannot bypass a source change.
fn mode_button(
    editor: &Editor,
    mode: CimeMode,
    preview: &Option<Rc<Recommendation>>,
    budget: Option<Budget>,
    theme: Theme,
    cx: &mut Context<Settings>,
) -> gpui::Stateful<Div> {
    let rendition = mode.rendition();
    let label = mode_label(mode);
    let rate = rendition.video_kbps;
    let bitrate = if rate >= 1_000 {
        format!("{},{:03}", rate / 1_000, rate % 1_000)
    } else {
        rate.to_string()
    };
    let candidate = preview
        .as_ref()
        .and_then(|p| p.resolve(editor, budget, Selection::Cime(mode)));
    let enabled = candidate.is_some();
    let selected = candidate.is_some_and(|resolved| {
        editor
            .editing_encoding()
            .ok()
            .is_some_and(|current| current == resolved)
    });

    components::control(
        cx,
        theme,
        Action::Recommend(Selection::Cime(mode), preview.clone()),
        format!("{label} · {}p · {bitrate} kbps", rendition.height),
        enabled,
    )
    .flex_1()
    .min_w(px(0.))
    .h(px(42.))
    .justify_between()
    .gap(px(4.))
    .px(px(10.))
    .rounded(px(theme.metrics.control_radius))
    .border_1()
    .border_color(if selected {
        theme.accent.opacity(0.54)
    } else {
        theme.line
    })
    .bg(if selected {
        theme.selected
    } else {
        theme.control
    })
    .aria_selected(selected)
    .when(enabled, |el| {
        el.hover(move |s| s.border_color(theme.accent))
    })
    .child(
        row()
            .flex_nowrap()
            .flex_1()
            .min_w(px(0.))
            .gap(px(4.))
            .when(selected, |el| {
                el.child(Icon::Checked.glyph(14., theme.accent))
            })
            .child(
                div()
                    .min_w(px(0.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if selected {
                        theme.accent
                    } else if enabled {
                        theme.text
                    } else {
                        theme.muted
                    })
                    .child(label),
            ),
    )
    .child(
        div()
            .flex_none()
            .text_color(if selected { theme.accent } else { theme.muted })
            .child(if mode == CimeMode::Premium {
                format!("{bitrate} kbps")
            } else {
                bitrate
            }),
    )
}
