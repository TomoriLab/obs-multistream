//! Original vector glyphs. GPUI caches the masks by content and renders them at device scale.
use super::*;
use gpui::{Hsla, linear_color_stop, linear_gradient, rgb, svg};

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Split,
    Connection,
    Video,
    Tune,
    Review,
    Wave,
    Shield,
    Play,
    Radio,
    Link,
    Checked,
    Plus,
    Copy,
    Delete,
    Import,
    Export,
    Sun,
    Moon,
    System,
    Lock,
    Info,
    Arrow,
    Alert,
    CheckCircle,
}

impl Icon {
    fn data(self) -> &'static [u8] {
        macro_rules! outline {
            ($path:literal) => {
                concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75" d=""#, $path, r#""/></svg>"#).as_bytes()
            };
        }
        match self {
            Self::Split => outline!("M3 12h3c5 0 5-8 10-8h3M6 12h13M6 12c5 0 5 8 10 8h3M1.5 12a1.6 1.6 0 1 1 3.2 0 1.6 1.6 0 0 1-3.2 0M18 4a1.6 1.6 0 1 0 3.2 0A1.6 1.6 0 0 0 18 4M18 12a1.6 1.6 0 1 0 3.2 0A1.6 1.6 0 0 0 18 12M18 20a1.6 1.6 0 1 0 3.2 0A1.6 1.6 0 0 0 18 20"),
            Self::Connection => outline!("M11 6V2m5 4V2M8 7h11v3a5.5 5.5 0 0 1-11 0zM13.5 15.5v1a4 4 0 0 1-4 4H6M6 18v4"),
            Self::Video => outline!("M5 5.5h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zM16 10l5-3v10l-5-3z"),
            Self::Tune => outline!("M3 6h5m4 0h9M3 12h10m4 0h4M3 18h3m4 0h11M8 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0M13 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0M6 18a2 2 0 1 0 4 0 2 2 0 1 0-4 0"),
            Self::Review => outline!("M3 6l2 2 4-4m3 3h9M3 13l2 2 4-4m3 3h9M4 20h4m4 0h9"),
            Self::Wave => outline!("M2 12h3l2-6 3 13 4-15 3 13 2-5h3"),
            Self::Shield => outline!("M12 2.5L4 6v5c0 5 3.5 8.4 8 10.5 4.5-2.1 8-5.5 8-10.5V6zM8.5 11.5l2.5 2.5 4.5-5"),
            Self::Play => br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M7 5.4Q7 4 8.4 4.8L20 11.3Q21 12 20 12.7L8.4 19.2Q7 20 7 18.6Z"/></svg>"#,
            Self::Radio => outline!("M10 12a2 2 0 1 1 4 0 2 2 0 0 1-4 0M7.8 7.8a6 6 0 0 0 0 8.4m8.4-8.4a6 6 0 0 1 0 8.4M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"),
            Self::Link => outline!("M10 13.8a4 4 0 0 0 6 0l4-4A4.25 4.25 0 0 0 14 4l-2 2m0 12-2 2a4.25 4.25 0 0 1-6-6l4-4a4 4 0 0 1 6 0"),
            Self::Checked => outline!("M4.5 12.5l5 5 10-11"),
            Self::Plus => outline!("M5 12h14M12 5v14"),
            Self::Copy => outline!("M10 8h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zM15 5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2"),
            Self::Delete => outline!("M4 6h16M9 6V3h6v3M6 6l1 13a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-13M10 10v7m4-7v7"),
            Self::Import => outline!("M12 3v12m-5-5 5 5 5-5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"),
            Self::Export => outline!("M12 15V3M7 8l5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"),
            Self::Sun => outline!("M7.5 12a4.5 4.5 0 1 1 9 0 4.5 4.5 0 0 1-9 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M19 5l-1.5 1.5m-11 11L5 19"),
            Self::Moon => outline!("M20 14.4A9 9 0 0 1 9.6 4 9 9 0 1 0 20 14.4Z"),
            Self::System => outline!("M4 4h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM12 18v3M8 21h8"),
            Self::Lock => outline!("M7 10V7a5 5 0 0 1 10 0v3M6 10h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM12 14v3"),
            Self::Info => outline!("M2.5 12a9.5 9.5 0 1 1 19 0 9.5 9.5 0 0 1-19 0M11 11h1v5h1m-1-9v.5"),
            Self::Alert => outline!("M10.5 4a1.75 1.75 0 0 1 3 0l8 14a1.75 1.75 0 0 1-1.5 2.5H4A1.75 1.75 0 0 1 2.5 18zM12 9v5m0 3v.3"),
            Self::Arrow => outline!("M4 12h16m-6-6 6 6-6 6"),
            Self::CheckCircle => outline!("M2.5 12a9.5 9.5 0 1 1 19 0 9.5 9.5 0 0 1-19 0M8 12l3 3 5-6"),
        }
    }

    pub(super) fn glyph(self, size: f32, ink: Hsla) -> gpui::Svg {
        svg()
            .data(self.data())
            .size(px(size))
            .flex_none()
            .text_color(ink)
    }
}

/// A transport symbol is shared by every service and by custom destinations.
pub(super) fn mark(protocol: Protocol, size: f32) -> Div {
    let (icon, top, bottom) = match protocol {
        Protocol::Rtmp => (Icon::Radio, 0x169b97, 0x08786e),
        Protocol::Rtmps => (Icon::Shield, 0x348ff6, 0x165dc4),
        Protocol::Srt => (Icon::Wave, 0x9171e1, 0x5945bd),
    };
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.29))
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            165.,
            linear_color_stop(rgb(top), 0.),
            linear_color_stop(rgb(bottom), 1.),
        ))
        .child(icon.glyph(size * 0.70, rgb(0xffffff).into()))
}
