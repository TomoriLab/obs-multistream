use super::*;
use gpui::{ClickEvent, Hsla, Stateful, Toggled};
use obs_multistream_i18n::tr;

#[derive(Clone, Copy)]
pub(super) enum Style {
    Normal,
    Primary,
    Selected,
    Danger,
    Destructive,
    Quiet,
    Disabled,
}

/// Only immutable identifiers belong in the focus tree. Drafts and approval tickets change
/// while a button is focused and can contain private display names or server addresses.
pub(super) fn control(
    cx: &mut Context<Settings>,
    theme: Theme,
    action: Action,
    label: impl Into<String>,
    enabled: bool,
) -> Stateful<Div> {
    let id = match &action {
        Action::Recommend(selection, _) => format!("recommend:{selection:?}"),
        Action::UseTwitchServer { .. } => "twitch-server".to_owned(),
        Action::Ask(Confirm::SharedPlan(_)) => "confirm-proposal".to_owned(),
        Action::Ask(Confirm::Start(_)) => "confirm-start".to_owned(),
        _ => format!("{action:?}"),
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .text_size(px(13.))
        .line_height(px(19.))
        .font_weight(FontWeight::MEDIUM)
        .rounded(px(theme.metrics.control_radius))
        .when(enabled, |item| {
            item.focusable()
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |style| {
                    style.shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(0.), theme.accent).spread_radius(px(2.)),
                    ])
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if !event.is_secondary()
                        && !event.is_middle_click()
                        && (event.click_count() <= 1
                            || matches!(
                                action,
                                Action::Switch(_) | Action::Select(_) | Action::ReviewSelection
                            ))
                    {
                        this.dispatch(action.clone(), window, cx);
                    }
                }))
        })
}

pub(super) fn button(
    cx: &mut Context<Settings>,
    theme: Theme,
    action: Action,
    title: impl Into<String>,
    style: Style,
) -> Stateful<Div> {
    let label = title.into();
    let transparent = theme.panel.opacity(0.);
    let (bg, ink, border) = match style {
        Style::Primary => (theme.accent, theme.on_accent, theme.accent),
        Style::Normal => (theme.panel, theme.text, theme.muted.opacity(0.25)),
        Style::Selected => (theme.selected, theme.accent, theme.accent.opacity(0.38)),
        Style::Danger => (transparent, theme.danger, transparent),
        Style::Destructive => (
            theme.danger,
            if theme.light {
                gpui::rgb(0xffffff).into()
            } else {
                gpui::rgb(0x300410).into()
            },
            theme.danger,
        ),
        Style::Quiet => (transparent, theme.muted, transparent),
        Style::Disabled => (theme.control, theme.muted.opacity(0.75), theme.line),
    };
    let glyph = match action {
        Action::Copy => Some(Icon::Copy),
        Action::Ask(Confirm::Delete | Confirm::Forget) => Some(Icon::Delete),
        Action::Credential => Some(Icon::Lock),
        Action::File(Direction::Import) => Some(Icon::Import),
        Action::File(Direction::Export) => Some(Icon::Export),
        Action::InspectStart => Some(Icon::Play),
        _ => None,
    };
    let enabled = !matches!(style, Style::Disabled);
    let hover = match style {
        Style::Primary => theme.accent.opacity(0.89),
        Style::Danger => theme.danger.opacity(0.1),
        Style::Destructive => theme.danger.opacity(0.9),
        Style::Selected => theme.accent.opacity(0.17),
        _ => theme.control_hover,
    };
    control(cx, theme, action, label.clone(), enabled)
        .min_h(px(33.))
        .px(px(12.))
        .bg(bg)
        .text_color(ink)
        .border_1()
        .border_color(border)
        .when(
            matches!(style, Style::Primary | Style::Destructive),
            |item| item.font_weight(FontWeight::SEMIBOLD),
        )
        .when(
            matches!(style, Style::Normal | Style::Primary | Style::Destructive),
            |item| item.shadow(theme.segment_shadows()),
        )
        .when(matches!(style, Style::Selected), |item| {
            item.aria_selected(true)
        })
        .when(enabled, |item| {
            item.hover(move |s| s.bg(hover)).active(|s| s.opacity(0.76))
        })
        .when_some(glyph, |item, icon| item.child(icon.glyph(16., ink)))
        .child(label)
}

/// Put related choices on one track. Only the current value gets a raised thumb.
pub(super) fn track(theme: Theme) -> Div {
    row()
        .flex_nowrap()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(theme.metrics.segment_radius + 3.))
        .bg(theme.segment_track)
}

pub(super) fn segment(
    cx: &mut Context<Settings>,
    theme: Theme,
    action: Action,
    label: &'static str,
    selected: bool,
) -> Stateful<Div> {
    control(cx, theme, action, label, true)
        .flex_1()
        .min_w(px(0.))
        .min_h(px(30.))
        .px(px(6.))
        .rounded(px(theme.metrics.segment_radius))
        .aria_selected(selected)
        .text_color(if selected { theme.text } else { theme.muted })
        .when(selected, |d| {
            d.bg(theme.segment_thumb)
                .shadow(theme.segment_shadows())
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!selected, |d| {
            d.hover(move |s| s.bg(theme.segment_thumb.opacity(0.52)))
        })
        .child(label)
}

pub(super) fn toggle(
    cx: &mut Context<Settings>,
    theme: Theme,
    action: Action,
    label: &'static str,
    on: bool,
) -> Stateful<Div> {
    let ink = if theme.light {
        gpui::rgb(0xffffff).into()
    } else {
        theme.text
    };
    control(cx, theme, action, label, true)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .w(px(42.))
        .h(px(24.))
        .px(px(3.))
        .rounded(px(12.))
        .bg(if on {
            theme.accent
        } else {
            theme.muted.opacity(0.54)
        })
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .child(
            div()
                .size(px(18.))
                .rounded(px(9.))
                .bg(ink)
                .shadow(theme.segment_shadows()),
        )
}

pub(super) fn caption(theme: Theme, label: impl Into<String>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(theme.muted)
        .child(label.into())
}
pub(super) fn heading(title: impl Into<String>) -> Div {
    div()
        .text_size(px(16.))
        .line_height(px(23.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}
pub(super) fn line(theme: Theme) -> Div {
    div().w_full().flex_none().h(px(1.)).bg(theme.line)
}
pub(super) fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .flex_wrap()
}
pub(super) fn stack() -> Div {
    div().flex().flex_col().gap(px(12.)).flex_none()
}

pub(super) fn panel(theme: Theme) -> Div {
    stack()
        .bg(theme.panel)
        .rounded(px(theme.metrics.panel_radius))
        .border_1()
        .border_color(theme.panel_border)
        .shadow(theme.panel_shadows())
        .p(px(18.))
        .gap(px(13.))
}

pub(super) fn group_title(icon: Icon, title: impl Into<String>, theme: Theme) -> Div {
    row()
        .flex_nowrap()
        .gap(px(9.))
        .child(icon.glyph(19., theme.accent))
        .child(heading(title).min_w(px(0.)).flex_1())
}

pub(super) fn dot(ink: Hsla) -> Div {
    div().size(px(7.)).flex_none().rounded(px(4.)).bg(ink)
}

pub(super) fn choice(is_selected: bool) -> Style {
    if is_selected {
        Style::Selected
    } else {
        Style::Normal
    }
}
pub(super) fn encoder_name(backend: Encoder) -> &'static str {
    match backend {
        Encoder::Main => tr("settings.encoder.main"),
        Encoder::Auto => tr("settings.encoder.auto"),
        Encoder::Nvenc => "NVENC",
        Encoder::Amf => "AMF",
        Encoder::Qsv => "Quick Sync",
        Encoder::Vaapi => "VAAPI",
        Encoder::VideoToolbox => "VideoToolbox",
    }
}
pub(super) fn protocol_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Rtmps => "RTMPS",
        Protocol::Rtmp => "RTMP",
        Protocol::Srt => "SRT",
    }
}
pub(super) fn state(row: &Row) -> &'static str {
    match row.state.as_str() {
        "live" => tr("settings.status.live"),
        "starting" => tr("settings.status.starting"),
        "stopping" => tr("settings.status.stopping"),
        "retry" => tr("settings.status.retry"),
        "failed" => tr("settings.status.failed"),
        "idle" => tr("settings.status.idle"),
        _ => tr("settings.status.unknown"),
    }
}

pub(super) fn labelled(label: &str, content: impl IntoElement) -> Div {
    row()
        .w_full()
        .min_h(px(35.))
        .child(div().w(px(118.)).child(label.to_string()))
        .child(div().flex_1().min_w(px(150.)).child(content))
}

pub(super) fn input_box(field: Entity<Field>, theme: Theme, label: &'static str) -> Div {
    stack()
        .gap(px(4.))
        .flex_1()
        .min_w(px(116.))
        .child(caption(theme, label))
        .child(field)
}

pub(super) fn source(platform: Platform) -> &'static str {
    match platform {
        Platform::Custom => tr("settings.platform.custom"),
        Platform::Chzzk => tr("settings.platform.chzzk"),
        Platform::YouTube => "YouTube",
        Platform::Cime => tr("settings.platform.cime"),
        Platform::Twitch => tr("settings.platform.twitch"),
    }
}

/// Display the platform's rules without inferring the operator's account tier or permissions.
pub(super) fn cime_policy(theme: Theme) -> Div {
    policy_note(theme, tr("settings.cime.policy"))
}

pub(super) fn twitch_policy(theme: Theme) -> Div {
    policy_note(theme, tr("settings.twitch.policy"))
}

fn policy_note(theme: Theme, text: &'static str) -> Div {
    row()
        .flex_nowrap()
        .items_start()
        .child(Icon::Info.glyph(17., theme.accent))
        .child(caption(theme, text).flex_1().min_w(px(0.)))
}

/// Surface OBS main-stream-only Twitch features and simulcast rules without changing OBS state
/// or inferring account eligibility.
pub(super) fn twitch_guidance(theme: Theme) -> Div {
    let note = |label: &str| caption(theme, label).w_full().min_w(px(0.));
    let section = || stack().w_full().min_w(px(0.)).gap(px(6.));
    let policy_title = row()
        .w_full()
        .flex_nowrap()
        .items_start()
        .child(Icon::Info.glyph(17., theme.accent))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(tr("settings.twitch.policy_title")),
        );
    panel(theme)
        .w_full()
        .min_w(px(0.))
        .gap(px(10.))
        .child(group_title(
            Icon::Tune,
            tr("settings.twitch.advanced_title"),
            theme,
        ))
        .child(
            section()
                .child(note(tr("settings.twitch.advanced")))
                .child(note(tr("settings.twitch.vod"))),
        )
        .child(line(theme))
        .child(
            section()
                .child(policy_title)
                .child(note(tr("settings.twitch.policy"))),
        )
}
