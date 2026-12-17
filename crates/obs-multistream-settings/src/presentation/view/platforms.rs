use super::*;
use components::{input_box, source};
use obs_multistream_destinations::wire::ProgramFormat;
use obs_multistream_i18n::{tr, trf};
use recommend::{Block, Budget};

mod cime;

/// Fractional video rates are rounded only for display. The projection compares exact ratios.
fn frame_rate(program: Option<ProgramFormat>, divisor: u32) -> String {
    let Some(p) = program.filter(|p| p.fps_num > 0 && p.fps_den > 0 && divisor > 0) else {
        return "—".into();
    };
    let rate = f64::from(p.fps_num) / f64::from(p.fps_den) / f64::from(divisor);
    let rounded = format!("{rate:.2}");
    rounded.trim_end_matches('0').trim_end_matches('.').into()
}

fn program_summary(program: Option<ProgramFormat>) -> String {
    let Some(p) = program else {
        return tr("settings.recommend.unknown").into();
    };
    let video = if p.hdr { "HDR" } else { "SDR" };
    let sample_rate = f64::from(p.sample_rate) / 1000.;
    format!(
        "OBS   {} × {} · {} fps · {video} · {sample_rate} kHz · {} ch",
        p.width,
        p.height,
        frame_rate(program, 1),
        p.channels
    )
}

fn unavailable(block: Block) -> &'static str {
    match block {
        Block::Unknown => tr("settings.recommend.unknown"),
        Block::Hdr => tr("settings.recommend.hdr"),
        Block::Audio => tr("settings.recommend.stereo"),
        Block::Rate => tr("settings.recommend.cadence"),
        Block::Srt => tr("settings.recommend.srt"),
        Block::Custom => tr("settings.recommend.no_platform"),
        Block::Main => tr("settings.recommend.main"),
        Block::Active => tr("settings.recommend.stop"),
        Block::Hardware => tr("settings.recommend.hardware"),
        Block::Invalid => tr("settings.recommend.invalid"),
        Block::Pending => tr("settings.recommend.pending"),
    }
}

impl Settings {
    pub(super) fn measured_budget(&self) -> Option<Budget> {
        Budget::parse(&self.upload, &self.reserved, &self.sessions)
    }

    pub(super) fn invalid_budget(&self) -> bool {
        [&self.upload, &self.reserved, &self.sessions]
            .into_iter()
            .any(|value| !value.is_empty())
            && self.measured_budget().is_none()
    }

    pub(super) fn platforms_page(
        &mut self,
        target: &Target,
        theme: Theme,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let program = recommend::program_data(self.editor.snapshot.program);
        let budget = self.measured_budget();
        let capture = Recommendation::capture(&self.editor, budget).map(Rc::new);
        let mut page = components::panel(theme)
            .gap(px(10.))
            .child(components::group_title(
                Icon::Video,
                if matches!(target.platform, Platform::Cime | Platform::Twitch) {
                    format!(
                        "{}  ·  {}",
                        source(target.platform),
                        program_summary(program)
                    )
                } else {
                    program_summary(program)
                },
                theme,
            ));
        if let Err(block) = &capture
            && !(*block == Block::Unknown && program.is_none())
        {
            let reason = match (target.platform, *block) {
                (Platform::Cime, Block::Srt) => tr("settings.cime.protocol"),
                (Platform::Twitch, Block::Srt) => tr("settings.twitch.protocol"),
                (Platform::Twitch, Block::Rate) => tr("settings.twitch.cadence"),
                (Platform::Twitch, Block::Audio) => tr("settings.twitch.stereo"),
                _ => unavailable(*block),
            };
            page = page.child(caption(theme, reason).text_color(theme.warn));
        }
        let preview = capture.ok().filter(|_| !self.invalid_budget());
        if target.platform == Platform::Cime {
            if let Some(summary) = self.draft_summary(theme) {
                page = page.child(summary);
            }
            let profiles = self.cime_modes(preview, budget, theme, wide, cx);
            let capacity = self.capacity(budget, false, theme, cx);
            return stack().gap(px(14.)).child(page).child(profiles).child(
                components::panel(theme)
                    .child(components::group_title(
                        Icon::Tune,
                        tr("settings.cime.capacity"),
                        theme,
                    ))
                    .child(capacity),
            );
        }
        let twitch = target.platform == Platform::Twitch;
        let pair_eligible = !twitch
            && preview.is_some()
            && Plan::PREFERENCE
                .into_iter()
                .any(|p| recommend::plan_matches(program, p));
        page = page.child(self.capacity(budget, pair_eligible, theme, cx));
        let mut groups = stack().gap(px(15.)).child(page);
        let details = (target.platform != Platform::Custom && target.protocol != Protocol::Srt)
            .then(|| self.individual(target, preview.clone(), theme, cx));
        let companion = if twitch {
            components::twitch_guidance(theme)
        } else {
            self.dual(budget, preview, theme, cx)
        };
        if let Some(individual) = details {
            if wide {
                return groups.child(
                    row()
                        .flex_nowrap()
                        .items_stretch()
                        .gap(px(15.))
                        .child(individual.flex_1().min_w(px(0.)))
                        .child(companion.flex_1().min_w(px(0.))),
                );
            }
            groups = groups.child(individual);
        }
        groups.child(companion)
    }

    fn capacity(
        &mut self,
        budget: Option<Budget>,
        pair_eligible: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut inputs = row();
        for (key, title, value) in [
            (
                Input::Upload,
                tr("settings.recommend.upload"),
                self.upload.clone(),
            ),
            (
                Input::Reserved,
                tr("settings.recommend.reserved"),
                self.reserved.clone(),
            ),
            (
                Input::Sessions,
                tr("settings.recommend.sessions"),
                self.sessions.clone(),
            ),
        ] {
            inputs = inputs.child(input_box(self.input(key, title, value, cx), theme, title));
        }
        let proposal = budget.and_then(Budget::limits);
        let current = self.editor.draft.limits;
        let result = match budget.and_then(|b| b.preferred(self.editor.snapshot.program)) {
            _ if !pair_eligible => tr("settings.recommend.comparison_only"),
            None => tr("settings.recommend.hold"),
            Some(Plan::Shared1080) => tr("settings.recommend.verify"),
            Some(_) => tr("settings.recommend.available"),
        };
        // Keep the input row stationary while the operator completes the other fields.
        let malformed = self.invalid_budget();
        let estimate = proposal.map_or_else(
            || {
                if malformed {
                    tr("settings.recommend.invalid_budget").to_owned()
                } else {
                    tr("settings.recommend.estimate").to_owned()
                }
            },
            |limits| {
                trf(
                    "settings.recommend.budget",
                    &[
                        (
                            "rate",
                            &format_args!("{:.3}", f64::from(limits.max_kbps) / 1000.),
                        ),
                        ("result", &result),
                    ],
                )
            },
        );
        let status = current.map_or_else(
            || tr("settings.limits.unset").to_owned(),
            |limits| {
                trf(
                    "settings.limits.profile",
                    &[
                        ("kbps", &limits.max_kbps),
                        ("sessions", &limits.max_video_sessions),
                    ],
                )
            },
        );
        let buttons = row()
            .child(button(
                cx,
                theme,
                Action::UpdateLimits,
                tr("settings.limits.use"),
                if proposal.is_some() && current != proposal {
                    Style::Normal
                } else {
                    Style::Disabled
                },
            ))
            .child(button(
                cx,
                theme,
                Action::ClearLimits,
                tr("settings.limits.clear"),
                if current.is_some() {
                    Style::Quiet
                } else {
                    Style::Disabled
                },
            ))
            .child(
                caption(theme, estimate)
                    .flex_1()
                    .min_w(px(165.))
                    .text_color(if malformed {
                        theme.warn
                    } else if pair_eligible {
                        theme.accent
                    } else {
                        theme.muted
                    }),
            );
        stack()
            .gap(px(6.))
            .child(inputs)
            .child(buttons)
            .child(caption(
                theme,
                format!("{status}   {}", tr("settings.limits.description")),
            ))
    }

    fn draft_summary(&self, theme: Theme) -> Option<Div> {
        let base = self.editor.editing_encoding().ok()?;
        let program = recommend::program_data(self.editor.snapshot.program);
        (base.encoder != Encoder::Main).then(|| {
            caption(
                theme,
                trf(
                    "settings.recommend.draft",
                    &[
                        ("width", &base.width),
                        ("height", &base.height),
                        ("fps", &frame_rate(program, u32::from(base.fps_divisor))),
                        ("video", &base.video_kbps),
                        ("audio", &base.audio_kbps),
                        ("track", &base.track),
                    ],
                ),
            )
        })
    }

    fn individual(
        &self,
        target: &Target,
        preview: Option<Rc<Recommendation>>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let program = recommend::program_data(self.editor.snapshot.program);
        let mut section = components::panel(theme)
            .gap(px(8.))
            .child(components::group_title(
                Icon::Tune,
                trf(
                    "settings.recommend.individual",
                    &[("platform", &source(target.platform))],
                ),
                theme,
            ));
        if let Some(summary) = self.draft_summary(theme) {
            section = section.child(summary);
        }
        let mut profiles = stack().gap(px(7.));
        let mut pair = row().flex_nowrap().gap(px(7.));
        let mut count = 0usize;
        let current = self.editor.editing_encoding().ok();
        let twitch = target.platform == Platform::Twitch;
        let budget = self.measured_budget();
        let mut budget_blocked = false;
        for profile in recommend::suggestions(program, target.platform) {
            let Some(divisor) =
                recommend::divisor(program, profile.width, profile.height, profile.fps)
            else {
                continue;
            };
            let selection = Selection::Single(profile.height, profile.fps);
            let candidate = preview
                .as_ref()
                .and_then(|p| p.resolve(&self.editor, budget, selection));
            let can_edit = candidate.is_some();
            let matches = candidate.is_some() && candidate == current;
            budget_blocked |= preview.is_some() && budget.is_some_and(|b| !b.fits_single(profile));
            let rate = profile.video_kbps;
            let size = format!(
                "{}p{}",
                profile.height,
                frame_rate(program, u32::from(divisor))
            );
            let bitrate = format!("{},{:03}", rate / 1000, rate % 1000);
            pair = pair.child(
                components::control(
                    cx,
                    theme,
                    Action::Recommend(selection, preview.clone()),
                    format!("{size} · {bitrate} kbps"),
                    can_edit,
                )
                .flex_1()
                .min_w(px(0.))
                .h(px(42.))
                .justify_between()
                .gap(px(3.))
                .px(px(10.))
                .rounded(px(theme.metrics.control_radius))
                .border_1()
                .border_color(if matches {
                    theme.accent.opacity(0.54)
                } else {
                    theme.line
                })
                .bg(if matches {
                    theme.selected
                } else {
                    theme.control
                })
                .aria_selected(matches)
                .when(can_edit, |el| {
                    el.hover(move |s| s.border_color(theme.accent))
                })
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if matches {
                            theme.accent
                        } else if can_edit {
                            theme.text
                        } else {
                            theme.muted
                        })
                        .child(size),
                )
                .child(
                    div()
                        .text_color(if matches { theme.accent } else { theme.muted })
                        .child(bitrate),
                ),
            );
            count += 1;
            if count.is_multiple_of(2) {
                profiles = profiles.child(pair);
                pair = row().flex_nowrap().gap(px(7.));
            }
        }
        if !count.is_multiple_of(2) {
            profiles = profiles.child(pair.child(div().flex_1()));
        }
        if count > 0 {
            section = section.child(profiles);
        } else if preview.is_some() {
            section = section
                .child(caption(theme, tr("settings.recommend.no_match")).text_color(theme.warn));
        }
        if budget_blocked {
            section = section
                .child(caption(theme, tr("settings.recommend.over_budget")).text_color(theme.warn));
        }
        if twitch {
            if let Some(rule) = recommend::modes(Platform::Twitch).next() {
                section = section
                    .child(caption(
                        theme,
                        trf(
                            "settings.twitch.regular",
                            &[("seconds", &rule.keyframe_sec), ("frames", &rule.b_frames)],
                        ),
                    ))
                    .child(caption(
                        theme,
                        trf(
                            "settings.twitch.audio",
                            &[
                                ("recommended", &rule.audio_kbps),
                                ("max", &recommend::TWITCH_MAX_AUDIO_KBPS),
                            ],
                        ),
                    ));
            }
            if current.is_some_and(|e| e.audio_kbps > recommend::TWITCH_MAX_AUDIO_KBPS) {
                section = section.child(
                    caption(theme, tr("settings.twitch.audio_limit")).text_color(theme.warn),
                );
            }
            return section.child(caption(theme, tr("settings.twitch.draft")));
        }
        let (guide, recommended_hz) = if target.platform == Platform::Chzzk {
            (tr("settings.recommend.chzzk"), 48_000)
        } else {
            (tr("settings.recommend.youtube"), 44_100)
        };
        section = section.child(caption(theme, guide));
        if program.is_some_and(|p| !p.hdr && p.channels == 2 && p.sample_rate != recommended_hz) {
            section = section.child(
                caption(theme, tr("settings.recommend.audio_mismatch")).text_color(theme.warn),
            );
        }
        if count > 0 && preview.is_some() {
            section = section.child(caption(theme, tr("settings.recommend.fps")));
        }
        section
    }

    fn dual(
        &self,
        budget: Option<Budget>,
        preview: Option<Rc<Recommendation>>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let program = recommend::program_data(self.editor.snapshot.program);
        let source_fits = Plan::PREFERENCE
            .into_iter()
            .any(|p| recommend::plan_matches(program, p));
        let preferred = budget.and_then(|b| b.preferred(program));
        let mut section = components::panel(theme)
            .gap(px(8.))
            .child(components::group_title(
                Icon::Split,
                tr("settings.recommend.heading"),
                theme,
            ))
            .child(caption(theme, tr("settings.recommend.description")));
        if preview.is_some() && !source_fits {
            section = section
                .child(caption(theme, tr("settings.recommend.dual_source")).text_color(theme.warn));
        }
        for plan in Plan::PREFERENCE {
            let name = match plan {
                Plan::Native1080 => tr("settings.recommend.full"),
                Plan::Lower720 => tr("settings.recommend.lower"),
                Plan::Shared1080 => tr("settings.recommend.shared"),
            };
            let eligible = preview.is_some()
                && recommend::plan_matches(program, plan)
                && budget.is_some_and(|b| b.fits(plan));
            let selected = eligible && preferred == Some(plan);
            let profile = plan.youtube();
            let rate = profile.video_kbps;
            let fps = recommend::divisor(program, profile.width, profile.height, profile.fps)
                .map_or_else(
                    || profile.fps.to_string(),
                    |d| frame_rate(program, u32::from(d)),
                );
            let yt = if plan == Plan::Shared1080 {
                trf("settings.recommend.shared_details", &[("fps", &fps)])
            } else {
                format!(
                    "{}p{fps} · {},{:03} kbps",
                    profile.height,
                    rate / 1000,
                    rate % 1000
                )
            };
            let title = if selected {
                trf("settings.recommend.best", &[("name", &name)])
            } else {
                name.into()
            };
            let usage = format!("{:.3} Mbps", f64::from(plan.additional_kbps()) / 1000.);
            let state = if eligible {
                tr("settings.recommend.apply")
            } else {
                tr("settings.recommend.waiting")
            };
            let session_text = trf(
                "settings.recommend.sessions_needed",
                &[("count", &plan.required_video_sessions())],
            );
            let action = Action::Recommend(Selection::Dual(plan), preview.clone());
            let content = stack()
                .flex_1()
                .min_w(px(0.))
                .gap(px(3.))
                .child(
                    row()
                        .justify_between()
                        .gap(px(3.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                        .child(
                            div()
                                .text_color(if selected { theme.accent } else { theme.text })
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(usage.clone()),
                        ),
                )
                .child(
                    caption(theme, format!("YouTube {yt}"))
                        .text_size(px(12.))
                        .line_height(px(16.)),
                )
                .child(
                    row()
                        .justify_between()
                        .gap(px(3.))
                        .child(
                            caption(theme, session_text)
                                .text_size(px(12.))
                                .line_height(px(16.)),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(if eligible { theme.accent } else { theme.muted })
                                .child(state),
                        ),
                );
            section = section.child(
                components::control(
                    cx,
                    theme,
                    action,
                    format!("{title}, {usage}, {state}"),
                    eligible,
                )
                .w_full()
                .rounded(px(theme.metrics.control_radius + 1.))
                .gap(px(8.))
                .px(px(11.))
                .py(px(8.))
                .bg(if selected {
                    theme.selected
                } else {
                    theme.control
                })
                .border_1()
                .border_color(if selected {
                    theme.accent.opacity(0.44)
                } else {
                    theme.line
                })
                .when(eligible, |el| {
                    el.hover(move |s| s.border_color(theme.accent))
                })
                .child(content),
            );
        }
        section.child(caption(theme, tr("settings.recommend.summary")))
    }
}
