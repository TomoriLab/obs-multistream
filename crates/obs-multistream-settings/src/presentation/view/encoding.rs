use super::*;
use components::{choice, encoder_name, input_box, labelled};
use obs_multistream_i18n::{tr, trf};

impl Settings {
    pub(super) fn encoding_page(
        &mut self,
        t: &Target,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let Ok(e) = self.editor.editing_encoding() else {
            return stack().child(heading(tr("settings.encoding.check_preset")));
        };
        let mut page = components::panel(theme).child(components::group_title(
            Icon::Video,
            tr("settings.encoding.heading"),
            theme,
        ));
        if self.editor.active(&t.id) {
            page = page.child(
                caption(
                    theme,
                    if t.platform == Platform::Chzzk {
                        tr("settings.encoding.stop_chzzk")
                    } else {
                        tr("settings.encoding.next_start")
                    },
                )
                .text_color(theme.warn),
            );
        }
        if t.platform == Platform::Chzzk && self.editor.active(&t.id) {
            return page.child(caption(
                theme,
                trf(
                    "settings.encoding.running_profile",
                    &[
                        ("encoder", &encoder_name(e.encoder)),
                        ("width", &e.width),
                        ("height", &e.height),
                        ("bitrate", &e.video_kbps),
                        ("track", &e.track),
                    ],
                ),
            ));
        }
        let mut backends = row();
        for backend in [
            Encoder::Auto,
            Encoder::Nvenc,
            Encoder::Amf,
            Encoder::Qsv,
            Encoder::Vaapi,
            Encoder::VideoToolbox,
            Encoder::Main,
        ] {
            let available = match backend {
                Encoder::Auto => true,
                Encoder::Main => t.control == Control::Linked,
                _ => self.editor.snapshot.encoders.contains(&backend),
            };
            if available || backend == e.encoder {
                backends = backends.child(button(
                    cx,
                    theme,
                    Action::Backend(backend),
                    encoder_name(backend),
                    choice(backend == e.encoder),
                ));
            }
        }
        page = page.child(labelled(tr("settings.encoding.video_encoder"), backends));
        if e.encoder == Encoder::Main {
            page = page.child(caption(theme, tr("settings.encoding.main_info")));
        } else {
            page = page.child(self.device_selector(&e, theme, cx));
            if e.encoder == Encoder::Nvenc {
                use obs_multistream_destinations::NvencTuning;
                let mut profiles = components::track(theme).max_w(px(325.));
                for (mode, label) in [
                    (NvencTuning::Standard, "P4"),
                    (NvencTuning::P5, "P5"),
                    (NvencTuning::P6, "P6"),
                ] {
                    profiles = profiles.child(components::segment(
                        cx,
                        theme,
                        Action::Tuning(mode),
                        label,
                        e.nvenc_tuning == mode,
                    ));
                }
                page = page.child(labelled(tr("settings.encoding.nvenc_tuning"), profiles));
                if e.nvenc_tuning != NvencTuning::Standard {
                    let hint = if e.nvenc_tuning == NvencTuning::P5 {
                        tr("settings.encoding.p5")
                    } else {
                        tr("settings.encoding.p6")
                    };
                    page = page.child(caption(theme, hint));
                }
            }
            let mut values = row().items_end();
            for (key, title, n) in [
                (FieldKey::Width, tr("settings.encoding.width"), e.width),
                (FieldKey::Height, tr("settings.encoding.height"), e.height),
                (
                    FieldKey::Video,
                    tr("settings.encoding.video_rate"),
                    e.video_kbps,
                ),
            ] {
                values = values.child(input_box(
                    self.input(Input::Target(key), title, n, cx),
                    theme,
                    title,
                ));
            }
            let mut advanced = row();
            for (key, title, n) in [
                (
                    FieldKey::Keyframe,
                    tr("settings.encoding.keyframe"),
                    e.keyframe_sec,
                ),
                (
                    FieldKey::BFrames,
                    tr("settings.encoding.b_frames"),
                    e.b_frames,
                ),
            ] {
                advanced = advanced.child(input_box(
                    self.input(Input::Target(key), title, n, cx),
                    theme,
                    title,
                ));
            }
            let mut audio = row();
            for (key, title, n) in [
                (
                    FieldKey::Track,
                    tr("settings.encoding.track"),
                    u32::from(e.track),
                ),
                (FieldKey::Audio, "AAC (kbps)", e.audio_kbps),
            ] {
                audio = audio.child(input_box(
                    self.input(Input::Target(key), title, n, cx),
                    theme,
                    title,
                ));
            }
            page = page
                .child(labelled(tr("settings.encoding.codec"), values))
                .child(labelled(
                    tr("settings.encoding.frame_rate"),
                    components::track(theme)
                        .max_w(px(255.))
                        .child(components::segment(
                            cx,
                            theme,
                            Action::Fps(1),
                            tr("settings.encoding.original_fps"),
                            e.fps_divisor == 1,
                        ))
                        .child(components::segment(
                            cx,
                            theme,
                            Action::Fps(2),
                            tr("settings.encoding.half_fps"),
                            e.fps_divisor == 2,
                        )),
                ))
                .child(labelled("CBR", advanced))
                .child(labelled(tr("settings.encoding.audio"), audio));
        }
        let video = page;
        let mut page = components::panel(theme)
            .child(components::group_title(
                Icon::Tune,
                tr("settings.preset.heading"),
                theme,
            ))
            .child(caption(theme, tr("settings.preset.description")));
        for preset in &self.editor.draft.presets {
            let linked = t.preset_id.as_ref() == Some(&preset.id);
            let count = self
                .editor
                .draft
                .targets
                .iter()
                .filter(|x| x.preset_id.as_ref() == Some(&preset.id))
                .count();
            page = page.child(
                row()
                    .child(
                        caption(
                            theme,
                            trf(
                                "settings.preset.usage",
                                &[("name", &preset.name), ("count", &count)],
                            ),
                        )
                        .flex_1(),
                    )
                    .child(if linked {
                        button(
                            cx,
                            theme,
                            Action::DetachPreset,
                            tr("settings.preset.detach"),
                            Style::Selected,
                        )
                    } else {
                        button(
                            cx,
                            theme,
                            Action::LinkPreset(preset.id.clone()),
                            tr("settings.preset.attach"),
                            Style::Normal,
                        )
                    })
                    .child(button(
                        cx,
                        theme,
                        Action::Ask(Confirm::UpdatePreset(preset.id.clone())),
                        tr("settings.preset.update"),
                        if linked || e.encoder == Encoder::Main {
                            Style::Disabled
                        } else {
                            Style::Quiet
                        },
                    ))
                    .child(button(
                        cx,
                        theme,
                        Action::Ask(Confirm::RemovePreset(preset.id.clone())),
                        tr("settings.action.delete"),
                        if count > 0 {
                            Style::Disabled
                        } else {
                            Style::Danger
                        },
                    )),
            );
        }
        if e.encoder != Encoder::Main {
            page = page.child(labelled(
                tr("settings.preset.name"),
                row()
                    .child(div().flex_1().min_w(px(135.)).child(self.input(
                        Input::PresetName,
                        tr("settings.preset.name"),
                        self.preset_name.clone(),
                        cx,
                    )))
                    .child(button(
                        cx,
                        theme,
                        Action::NewPreset,
                        tr("settings.preset.create"),
                        if self.preset_name.trim().is_empty() {
                            Style::Disabled
                        } else {
                            Style::Normal
                        },
                    )),
            ));
        }
        stack().gap(px(16.)).child(video).child(page)
    }
}
