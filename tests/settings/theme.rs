use super::{
    AppearanceMode, HostPlatform, RowIndicator, SurfaceContext, TabIndicator, Theme,
    resolve_backdrop,
};
use gpui::{WindowAppearance, WindowBackgroundAppearance};

#[test]
fn appearance_mode_and_material_fallback() {
    let idle = SurfaceContext {
        transient: false,
        streaming: false,
    };
    let transient = SurfaceContext {
        transient: true,
        streaming: false,
    };
    let live = SurfaceContext {
        transient: true,
        streaming: true,
    };

    assert!(AppearanceMode::System.is_light(WindowAppearance::VibrantLight));
    assert!(!AppearanceMode::System.is_light(WindowAppearance::Dark));
    assert!(AppearanceMode::Light.is_light(WindowAppearance::VibrantDark));
    assert!(!AppearanceMode::Dark.is_light(WindowAppearance::Light));

    // Windows uses Mica on main and Acrylic (Blurred) on transient surfaces.
    assert_eq!(
        resolve_backdrop(HostPlatform::Windows, idle),
        WindowBackgroundAppearance::MicaBackdrop
    );
    assert_eq!(
        resolve_backdrop(HostPlatform::Windows, transient),
        WindowBackgroundAppearance::Blurred
    );
    // macOS uses vibrancy; Linux stays opaque; active streaming forces opaque everywhere.
    assert_eq!(
        resolve_backdrop(HostPlatform::MacOs, idle),
        WindowBackgroundAppearance::Blurred
    );
    assert_eq!(
        resolve_backdrop(HostPlatform::Linux, transient),
        WindowBackgroundAppearance::Opaque
    );
    for platform in [
        HostPlatform::Windows,
        HostPlatform::MacOs,
        HostPlatform::Linux,
    ] {
        assert_eq!(
            resolve_backdrop(platform, live),
            WindowBackgroundAppearance::Opaque
        );
    }

    // Linux light fallback preserves distinct sidebar -> canvas -> panel hierarchy without fake blur.
    let linux_light = Theme::resolve(
        HostPlatform::Linux,
        WindowAppearance::Light,
        AppearanceMode::System,
        idle,
    );
    assert_ne!(linux_light.sidebar, linux_light.canvas);
    assert_ne!(linux_light.canvas, linux_light.panel);
    assert_eq!(linux_light.panel_shadows().len(), 2);

    // The platform determines control geometry and selection indicators.
    let mac = Theme::resolve(
        HostPlatform::MacOs,
        WindowAppearance::VibrantDark,
        AppearanceMode::System,
        idle,
    );
    let win = Theme::resolve(
        HostPlatform::Windows,
        WindowAppearance::Light,
        AppearanceMode::Dark,
        idle,
    );
    assert!(mac.metrics.panel_radius > win.metrics.panel_radius);
    assert_eq!(mac.metrics.row_indicator, RowIndicator::ActiveTint);
    assert_eq!(win.metrics.tab_indicator, TabIndicator::PivotUnderline);
    assert_eq!(win.metrics.row_indicator, RowIndicator::LeftBar);
}

#[test]
fn wayland_material_obeys_live_fallback_and_both_palettes_keep_contrast() {
    let idle = SurfaceContext {
        transient: false,
        streaming: false,
    };
    assert_eq!(
        resolve_backdrop(HostPlatform::Wayland, idle),
        WindowBackgroundAppearance::Blurred
    );
    assert_eq!(
        resolve_backdrop(
            HostPlatform::Wayland,
            SurfaceContext {
                streaming: true,
                ..idle
            }
        ),
        WindowBackgroundAppearance::Opaque
    );
    fn luminance(color: gpui::Hsla) -> f32 {
        let rgb: gpui::Rgba = color.into();
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        linear(rgb.r) * 0.2126 + linear(rgb.g) * 0.7152 + linear(rgb.b) * 0.0722
    }
    for mode in [AppearanceMode::Light, AppearanceMode::Dark] {
        let theme = Theme::resolve(HostPlatform::Linux, WindowAppearance::Dark, mode, idle);
        for (ink, surface) in [
            (theme.text, theme.panel),
            (theme.muted, theme.panel),
            (theme.muted, theme.canvas),
            (theme.on_accent, theme.accent),
            (theme.accent, theme.panel),
            (theme.text, theme.segment_thumb),
        ] {
            let (a, b) = (luminance(ink), luminance(surface));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }
}
