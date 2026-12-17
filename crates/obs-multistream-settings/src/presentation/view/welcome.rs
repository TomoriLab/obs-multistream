//! First-run setup only offers commands the empty profile can perform.
use super::*;
use gpui::{Hsla, linear_color_stop, linear_gradient, rgb, svg};
use obs_multistream_i18n::tr;

fn diagram(theme: Theme) -> Div {
    let connector=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 140 140" width="140" height="140"><path fill="none" stroke="black" stroke-linecap="round" stroke-width="2.5" d="M0 70H140M0 70h25C80 70 60 18 113 18H140M0 70h25c55 0 35 52 88 52h27"/></svg>"#;
    let blue: Hsla = rgb(0x338cf5).into();
    let mut drawing = div()
        .w(px(268.))
        .h(px(160.))
        .relative()
        .flex_none()
        .child(
            div()
                .absolute()
                .top(px(14.))
                .left(px(3.))
                .size(px(132.))
                .rounded(px(66.))
                .bg(blue.opacity(0.07)),
        )
        .child(
            div()
                .absolute()
                .top(px(28.))
                .left(px(17.))
                .size(px(104.))
                .rounded(px(52.))
                .bg(blue.opacity(0.09)),
        )
        .child(
            svg()
                .data(connector)
                .absolute()
                .top(px(10.))
                .left(px(95.))
                .size(px(140.))
                .text_color(theme.accent.opacity(0.48)),
        )
        .child(
            div()
                .absolute()
                .left(px(34.))
                .top(px(45.))
                .size(px(70.))
                .rounded(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .bg(linear_gradient(
                    145.,
                    linear_color_stop(rgb(0x46a3ff), 0.),
                    linear_color_stop(rgb(0x144ec6), 1.),
                ))
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(5.), blue.opacity(0.27)).blur_radius(px(14.)),
                ])
                .child(Icon::Split.glyph(45., rgb(0xffffff).into())),
        );
    for (i, protocol) in [Protocol::Rtmps, Protocol::Rtmp, Protocol::Srt]
        .into_iter()
        .enumerate()
    {
        drawing = drawing.child(
            div()
                .absolute()
                .left(px(211.))
                .top(px(5. + 52. * i as f32))
                .rounded(px(14.))
                .p(px(5.))
                .bg(theme.panel)
                .shadow(theme.panel_shadows())
                .child(icons::mark(protocol, 36.)),
        );
    }
    drawing
}

impl Settings {
    pub(super) fn welcome(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let start = button(
            cx,
            theme,
            Action::Add,
            tr("settings.sidebar.add"),
            Style::Primary,
        )
        .min_h(px(38.))
        .px(px(20.));
        let load = button(
            cx,
            theme,
            Action::File(Direction::Import),
            tr("settings.transfer.import"),
            Style::Normal,
        )
        .min_h(px(38.))
        .px(px(18.));
        let actions = if cfg!(target_os = "windows") {
            row().child(start).child(load)
        } else {
            row().child(load).child(start)
        };
        let hint = self
            .error
            .as_ref()
            .map_or_else(|| self.editor.status.as_str(), String::as_str);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(linear_gradient(
                165.,
                linear_color_stop(theme.sidebar, 0.),
                linear_color_stop(theme.canvas, 0.80),
            ))
            .child(
                row()
                    .justify_between()
                    .px(px(26.))
                    .pt(px(16.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("OBS Multistream"),
                    )
                    .child(self.appearance(theme, cx).gap(px(12.))),
            )
            .child(
                div()
                    .id("setup")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .items_center()
                    .justify_center()
                    .child(
                        stack()
                            .items_center()
                            .gap(px(12.))
                            .max_w(px(540.))
                            .px(px(18.))
                            .pb(px(40.))
                            .child(diagram(theme))
                            .child(
                                div()
                                    .text_size(px(26.))
                                    .line_height(px(36.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(tr("settings.empty.heading")),
                            )
                            .child(
                                stack()
                                    .gap(px(3.))
                                    .text_center()
                                    .child(caption(theme, tr("settings.empty.control")))
                                    .child(caption(theme, tr("settings.empty.key"))),
                            )
                            .child(actions.mt(px(11.)))
                            .when(!hint.is_empty(), |panel| {
                                panel.child(caption(theme, hint).text_color(theme.warn))
                            }),
                    ),
            )
    }
}
