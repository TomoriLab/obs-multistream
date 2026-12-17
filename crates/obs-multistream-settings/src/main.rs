#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod ipc;
mod presentation;
use gpui::{
    App, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use ipc::Session;
use obs_multistream_i18n::tr;
use std::process::ExitCode;

fn main() -> ExitCode {
    obs_multistream_i18n::init_from_env();
    let Ok(session) = Session::open() else {
        eprintln!("{}", tr("settings.cli.open"));
        return ExitCode::FAILURE;
    };
    // GPUI can run without a display on Linux. This companion must not become
    // an invisible process waiting forever for a future display connection.
    #[cfg(target_os = "linux")]
    if std::env::var_os("GPUI_HEADLESS").is_some()
        || ["DISPLAY", "WAYLAND_DISPLAY"]
            .into_iter()
            .all(|key| std::env::var_os(key).is_none_or(|value| value.is_empty()))
    {
        eprintln!("{}", tr("settings.cli.display"));
        return ExitCode::FAILURE;
    }
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let visible = opened.clone();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let mut desired = size(px(1140.), px(850.));
            if let Some(display) = cx.primary_display() {
                let area = display.bounds().size;
                desired.width = desired.width.min((area.width - px(48.)).max(px(700.)));
                desired.height = desired.height.min((area.height - px(84.)).max(px(510.)));
            }
            let bounds = Bounds::centered(None, desired, cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(700.), px(510.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some(tr("settings.window.title").into()),
                        ..Default::default()
                    }),
                    app_id: Some("dev.tomori.obs-multistream-settings".into()),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| presentation::Settings::new(session, window, cx)),
            );
            cx.spawn(async move |cx| {
                if opening.await.is_err() {
                    eprintln!("{}", tr("settings.cli.failed"));
                    cx.update(|cx| cx.quit());
                } else {
                    visible.set(true);
                    cx.update(|cx| cx.activate(true));
                }
            })
            .detach();
        });
    if opened.get() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
