use gpui::{BoxShadow, Hsla, Window, WindowAppearance, WindowBackgroundAppearance, point, px, rgb};

pub(crate) const RADIUS: f32 = if cfg!(target_os = "macos") { 7.0 } else { 5.0 };

/// User-selectable three-state appearance override for the segmented control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

impl AppearanceMode {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub(crate) fn is_light(self, host: WindowAppearance) -> bool {
        match self {
            Self::System => matches!(
                host,
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ),
            Self::Light => true,
            Self::Dark => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostPlatform {
    Windows,
    MacOs,
    Wayland,
    Linux,
}

impl HostPlatform {
    pub(crate) fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty()) {
            Self::Wayland
        } else {
            Self::Linux
        }
    }
}

/// Runtime surface flags that gate native compositor materials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SurfaceContext {
    pub transient: bool,
    pub streaming: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabIndicator {
    PivotUnderline,
    GroupSelector,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowIndicator {
    LeftBar,
    ActiveTint,
}

/// The host draws the title bar. Only content metrics vary by platform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChromeMetrics {
    pub panel_radius: f32,
    pub control_radius: f32,
    pub segment_radius: f32,
    pub pivot_underline_px: f32,
    pub left_bar_width_px: f32,
    pub tab_indicator: TabIndicator,
    pub row_indicator: RowIndicator,
}

/// Copy-safe elevation descriptor lowered to GPUI BoxShadow on demand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShadowToken {
    pub color: Hsla,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
}

impl ShadowToken {
    pub(crate) fn to_box_shadow(self) -> BoxShadow {
        BoxShadow {
            color: self.color,
            offset: point(px(0.0), px(self.offset_y)),
            blur_radius: px(self.blur),
            spread_radius: px(self.spread),
            inset: false,
        }
    }
}

/// Copyable design tokens for grouped panels, native materials, and accessible states.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Theme {
    pub light: bool,
    pub sidebar: Hsla,
    pub canvas: Hsla,
    pub panel: Hsla,
    pub panel_border: Hsla,
    pub line: Hsla,
    pub control: Hsla,
    pub control_hover: Hsla,
    pub segment_track: Hsla,
    pub segment_thumb: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub selected: Hsla,
    pub good: Hsla,
    pub danger: Hsla,
    pub warn: Hsla,
    pub panel_shadow: [ShadowToken; 2],
    pub segment_shadow: ShadowToken,
    pub backdrop: WindowBackgroundAppearance,
    pub metrics: ChromeMetrics,
}

/// Disables compositor translucency while streaming to protect capture frame pacing.
pub(crate) fn resolve_backdrop(
    platform: HostPlatform,
    surface: SurfaceContext,
) -> WindowBackgroundAppearance {
    if surface.streaming {
        return WindowBackgroundAppearance::Opaque;
    }
    match platform {
        HostPlatform::Windows if surface.transient => WindowBackgroundAppearance::Blurred,
        HostPlatform::Windows => WindowBackgroundAppearance::MicaBackdrop,
        HostPlatform::MacOs | HostPlatform::Wayland => WindowBackgroundAppearance::Blurred,
        HostPlatform::Linux => WindowBackgroundAppearance::Opaque,
    }
}

impl Theme {
    pub(crate) fn current(window: &Window, mode: AppearanceMode, surface: SurfaceContext) -> Self {
        Self::resolve(HostPlatform::current(), window.appearance(), mode, surface)
    }

    pub(crate) fn panel_shadows(self) -> Vec<BoxShadow> {
        self.panel_shadow
            .into_iter()
            .map(ShadowToken::to_box_shadow)
            .collect()
    }

    pub(crate) fn segment_shadows(self) -> Vec<BoxShadow> {
        vec![self.segment_shadow.to_box_shadow()]
    }

    pub(crate) fn resolve(
        platform: HostPlatform,
        host: WindowAppearance,
        mode: AppearanceMode,
        surface: SurfaceContext,
    ) -> Self {
        let backdrop = resolve_backdrop(platform, surface);
        let translucent = backdrop != WindowBackgroundAppearance::Opaque;
        let metrics = match platform {
            HostPlatform::MacOs => ChromeMetrics {
                panel_radius: 13.0,
                control_radius: 8.0,
                segment_radius: 8.0,
                pivot_underline_px: 0.0,
                left_bar_width_px: 0.0,
                tab_indicator: TabIndicator::GroupSelector,
                row_indicator: RowIndicator::ActiveTint,
            },
            HostPlatform::Windows => ChromeMetrics {
                panel_radius: 9.0,
                control_radius: 5.0,
                segment_radius: 5.0,
                pivot_underline_px: 2.0,
                left_bar_width_px: 3.0,
                tab_indicator: TabIndicator::PivotUnderline,
                row_indicator: RowIndicator::LeftBar,
            },
            HostPlatform::Wayland | HostPlatform::Linux => ChromeMetrics {
                panel_radius: 12.0,
                control_radius: 7.0,
                segment_radius: 7.0,
                pivot_underline_px: 0.0,
                left_bar_width_px: 0.0,
                tab_indicator: TabIndicator::GroupSelector,
                row_indicator: RowIndicator::ActiveTint,
            },
        };
        if mode.is_light(host) {
            Self {
                light: true,
                sidebar: if translucent && platform == HostPlatform::MacOs {
                    alpha(0xEEF2F9, 0.56)
                } else if translucent {
                    alpha(0xF2F5FA, 0.68)
                } else {
                    hex(0xE9F1FB)
                },
                canvas: if translucent && platform == HostPlatform::Windows {
                    alpha(0xF4F6F9, 0.84)
                } else {
                    hex(0xF4F6FA)
                },
                panel: hex(0xFFFFFF),
                panel_border: alpha(0x161B26, 0.07),
                line: alpha(0x161B26, 0.08),
                control: hex(0xF7F8FB),
                control_hover: hex(0xEEF1F6),
                segment_track: hex(0xE4E8F0),
                segment_thumb: hex(0xFFFFFF),
                text: hex(0x161B26),
                muted: hex(0x525C6E),
                accent: hex(0x0065C8),
                on_accent: hex(0xFFFFFF),
                selected: if translucent {
                    alpha(0x0065C8, 0.12)
                } else {
                    hex(0xE6F0FA)
                },
                good: hex(0x0D6E4F),
                danger: hex(0xB42318),
                warn: hex(0x8F4F00),
                panel_shadow: [
                    shadow_token(alpha(0x0F172A, 0.05), 1.0, 2.0, 0.0),
                    shadow_token(alpha(0x0F172A, 0.06), 4.0, 12.0, -2.0),
                ],
                segment_shadow: shadow_token(alpha(0x0F172A, 0.10), 1.0, 3.0, 0.0),
                backdrop,
                metrics,
            }
        } else {
            Self {
                light: false,
                sidebar: if translucent && platform == HostPlatform::MacOs {
                    alpha(0x1B202C, 0.58)
                } else if translucent {
                    alpha(0x1E232E, 0.72)
                } else {
                    hex(0x1D2636)
                },
                canvas: if translucent && platform == HostPlatform::Windows {
                    alpha(0x181B22, 0.86)
                } else {
                    hex(0x171B23)
                },
                panel: hex(0x232833),
                panel_border: alpha(0xFFFFFF, 0.09),
                line: alpha(0xFFFFFF, 0.08),
                control: hex(0x2B313E),
                control_hover: hex(0x343B4B),
                segment_track: hex(0x14171E),
                segment_thumb: hex(0x2F3645),
                text: hex(0xF2F4F8),
                muted: hex(0xA4AFC2),
                accent: hex(0x7BB9FF),
                on_accent: hex(0x071526),
                selected: alpha(0x7BB9FF, 0.18),
                good: hex(0x4ADEB0),
                danger: hex(0xFF8E93),
                warn: hex(0xFBC36A),
                panel_shadow: [
                    shadow_token(alpha(0x000000, 0.34), 1.0, 2.0, 0.0),
                    shadow_token(alpha(0x000000, 0.42), 6.0, 16.0, -2.0),
                ],
                segment_shadow: shadow_token(alpha(0x000000, 0.40), 1.0, 3.0, 0.0),
                backdrop,
                metrics,
            }
        }
    }
}

fn hex(code: u32) -> Hsla {
    rgb(code).into()
}
fn alpha(code: u32, opacity: f32) -> Hsla {
    hex(code).opacity(opacity)
}
fn shadow_token(color: Hsla, offset_y: f32, blur: f32, spread: f32) -> ShadowToken {
    ShadowToken {
        color,
        offset_y,
        blur,
        spread,
    }
}

impl gpui::Global for AppearanceMode {}

impl AppearanceMode {
    pub fn get(cx: &gpui::App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "../../../../tests/settings/theme.rs"]
mod tests;
