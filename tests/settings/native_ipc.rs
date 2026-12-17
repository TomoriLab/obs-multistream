//! Linux-only, opt-in smoke test for the real GPUI binary and inherited IPC.
//! Requires Xvfb, xvfb-run, xauth, xdotool, GNU timeout and a Vulkan backend.
//! Run with cargo test -p obs-multistream-settings --features native --test settings_launch -- --ignored native_ipc

use obs_multistream_destinations::{
    Config, Encoder, Protocol,
    wire::{Command as Frame, Message, Request, Row, Snapshot, read_frame, write_frame},
};
use std::{
    env, fs,
    io::{self, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

#[path = "native_cime.rs"]
mod native_cime;
#[path = "native_devices.rs"]
mod native_devices;
#[path = "native_twitch.rs"]
mod native_twitch;

#[test]
#[ignore = "spawns its own Xvfb and sends input only to a synthetic GPUI child"]
fn settings_ipc_roundtrip() -> io::Result<()> {
    // Only the subprocess wrapped by xvfb-run is allowed to synthesize input.
    // A second invocation guarantees that xdotool never inherits the desktop display.
    let initial_dir = env::current_dir()?;
    let marker = "OBS_MULTISTREAM_XVFB_TEST_PARENT";
    if let Some(dir) = env::var_os(marker) {
        if std::path::Path::new(&dir) != initial_dir
            || !env::var_os("XAUTHORITY").is_some_and(|p| p.to_string_lossy().contains("xvfb-run"))
        {
            return Err(io::Error::other("Missing private Xvfb session"));
        }
        exercise(false)?;
        exercise(true)?;
        verify_recommendations()?;
        native_devices::exercise()?;
        native_cime::exercise()?;
        return native_twitch::exercise();
    }
    let directory = env::temp_dir().join(format!(
        "obs-multistream-settings-x11-{}",
        std::process::id()
    ));
    fs::DirBuilder::new().mode(0o700).create(&directory)?;
    let status = Command::new("timeout")
        .args(["90s", "xvfb-run", "-a", "-s", "-screen 0 1366x850x24"])
        .arg(env::current_exe()?)
        .args([
            "--ignored",
            "--exact",
            "native_ipc::settings_ipc_roundtrip",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("XAUTHORITY")
        .env("XDG_SESSION_TYPE", "x11")
        .env("XDG_RUNTIME_DIR", &directory)
        .env("XDG_CONFIG_HOME", directory.join("config"))
        .env("XDG_CACHE_HOME", directory.join("cache"))
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/unused", directory.display()),
        )
        .env(marker, initial_dir)
        .status();
    fs::remove_dir_all(directory)?;
    assert!(status?.success());
    Ok(())
}

struct Reap(Child);
impl Drop for Reap {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn xdo(args: &[&str]) -> io::Result<String> {
    let result = Command::new("xdotool").args(args).output()?;
    if !result.status.success() {
        return Err(io::Error::other("Native input failed"));
    }
    thread::sleep(Duration::from_millis(200));
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

// Captures are opt-in and only contain fixture data on the private display.
fn capture(window: &str, name: &str) -> io::Result<()> {
    if let Some(folder) = env::var_os("OBS_MULTISTREAM_TEST_CAPTURE") {
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
        let status = Command::new("import")
            .args(["-window", window])
            .arg(path)
            .status()?;
        assert!(status.success());
    }
    Ok(())
}

fn exercise(close_after_save: bool) -> io::Result<()> {
    let mut child = Reap(
        Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut input = child.0.stdin.take().expect("settings input");
    let mut output = BufReader::new(child.0.stdout.take().expect("settings output"));
    let mut snapshot = Snapshot {
        epoch: 1,
        serial: 3,
        config: Config {
            revision: 7,
            ..Default::default()
        },
        rows: vec![],
        main_live: true,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: vec![Encoder::Nvenc],
    };
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    let window = xdo(&[
        "search",
        "--sync",
        "--onlyvisible",
        "--name",
        "^OBS Multistream",
    ])?;
    xdo(&["windowsize", &window, "1140", "800"])?;
    xdo(&["windowfocus", &window])?;
    let click = |x: &str, y: &str| xdo(&["mousemove", "--window", &window, x, y, "click", "1"]);
    let key = |keys: &str| xdo(&["key", keys]);

    // The welcome command places keyboard focus on the selected name of the first destination.
    click("619", "540")?;
    capture(&window, "added")?;
    xdo(&["type", "--delay", "12", "Studio"])?;
    if close_after_save {
        // Match the keyboard path exercised by the real OBS integration.
        xdo(&[
            "key", "--delay", "50", "Tab", "Tab", "Tab", "Tab", "Tab", "Tab", "Tab", "Tab", "Tab",
        ])?;
    } else {
        click("450", "345")?;
    }
    xdo(&["type", "--delay", "12", "rtmps://lab.example.net/live"])?;
    capture(&window, "draft")?;
    key("ctrl+s")?;
    let mut next_command = |sequence, revision| -> io::Result<Request> {
        let frame = read_frame::<Frame>(&mut output)?.expect("command");
        assert_eq!(
            (frame.epoch, frame.serial, frame.revision, frame.id),
            (1, 3, revision, sequence)
        );
        Ok(frame.request)
    };
    let Request::Save(mut config) = next_command(1, 7)? else {
        return Err(io::Error::other("Expected Save"));
    };
    let target = config.targets.first().expect("new target");
    assert_eq!(target.name, "Studio");
    assert_eq!(target.protocol, Protocol::Rtmps);
    assert_eq!(target.endpoint, "rtmps://lab.example.net/live");
    assert!(!target.auto_start);
    let id = target.id.clone();
    config.revision = 8;
    snapshot.config = config;
    snapshot.rows.push(Row {
        id: id.clone(),
        state: "idle".into(),
        detail: String::new(),
        kbps: None,
        drops: None,
        has_key: false,
        pending: false,
        running_encoding: None,
    });
    write_frame(
        &mut input,
        &Message::Reply {
            id: 1,
            ok: true,
            detail: "저장했습니다.".into(),
        },
    )?;
    write_frame(&mut input, &Message::Status(snapshot.clone()))?;
    thread::sleep(Duration::from_millis(300));
    if close_after_save {
        // The server field was focused when the accepted revision replaced it.
        // The window must still receive its close shortcut without another click.
        key("ctrl+w")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline && child.0.try_wait()?.is_none() {
            thread::sleep(Duration::from_millis(40));
        }
        assert!(child.0.try_wait()?.is_some_and(|status| status.success()));
        return Ok(());
    }
    capture(&window, "saved")?;
    click("450", "466")?;
    assert_eq!(next_command(2, 8)?, Request::Credential(id.clone()));
    write_frame(
        &mut input,
        &Message::Reply {
            id: 2,
            ok: true,
            detail: String::new(),
        },
    )?;
    snapshot.rows.first_mut().expect("new row").has_key = true;
    write_frame(&mut input, &Message::Status(snapshot))?;
    thread::sleep(Duration::from_millis(300));
    click("204", "149")?;
    click("112", "636")?;
    capture(&window, "review")?;
    click("335", "375")?;
    capture(&window, "confirm")?;
    key("Tab")?;
    key("Return")?;
    assert_eq!(next_command(3, 8)?, Request::Start(vec![id]));
    input.flush()?;
    drop(input);
    assert!(child.0.wait()?.success());
    Ok(())
}
/// Check the saved command, including keyboard focus after the recommendation button rerenders.
fn verify_recommendations() -> io::Result<()> {
    use obs_multistream_destinations::{Platform, Target, wire::ProgramFormat};
    for (num, den, x, expected) in [
        (30, 1, "340", 1),
        (30_000, 1_001, "340", 1),
        (60_000, 1_001, "574", 2),
        (60, 1, "574", 2),
    ] {
        let mut child = Reap(
            Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
                .env("OBS_MULTISTREAM_LOCALE", "en")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut input = child.0.stdin.take().expect("settings input");
        let output = child.0.stdout.take().expect("settings output");
        let target = Target {
            id: "studio".into(),
            name: "Studio".into(),
            platform: Platform::YouTube,
            endpoint: "rtmps://studio.example.net/live".into(),
            ..Default::default()
        };
        let snapshot = Snapshot {
            epoch: 2,
            serial: 7,
            main_live: true,
            main_kbps: None,
            devices: vec![],
            probing: false,
            delayed: false,
            config: Config {
                revision: 3,
                targets: vec![target.clone()],
                ..Default::default()
            },
            encoders: vec![Encoder::Vaapi],
            rows: vec![Row {
                id: target.id.clone(),
                state: "idle".into(),
                detail: String::new(),
                kbps: None,
                drops: None,
                has_key: false,
                pending: false,
                running_encoding: None,
            }],
            program: Some(ProgramFormat {
                width: 1920,
                height: 1080,
                fps_num: num,
                fps_den: den,
                sample_rate: 48_000,
                channels: 2,
                hdr: false,
            }),
        };
        write_frame(&mut input, &Message::Status(snapshot))?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = tx.send(read_frame::<Frame>(&mut BufReader::new(output)));
        });
        let window = xdo(&[
            "search",
            "--sync",
            "--onlyvisible",
            "--name",
            "^OBS Multistream",
        ])?;
        xdo(&["windowsize", &window, "1140", "800"])?;
        xdo(&["windowfocus", &window])?;
        xdo(&["key", "ctrl+3"])?;
        capture(&window, &format!("input-{num}"))?;
        if num == 30 {
            // A partial budget must not silently turn into an unrestricted recommendation.
            xdo(&["mousemove", "--window", &window, "340", "220", "click", "1"])?;
            xdo(&["type", "10"])?;
            capture(&window, "incomplete-budget")?;
            xdo(&["mousemove", "--window", &window, x, "451", "click", "1"])?;
            xdo(&["key", "ctrl+s"])?;
            assert!(
                matches!(
                    rx.recv_timeout(Duration::from_millis(300)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ),
                "A partial budget applied a YouTube preset"
            );
            xdo(&["mousemove", "--window", &window, "340", "220", "click", "1"])?;
            xdo(&["key", "ctrl+a", "BackSpace"])?;
        }
        // The first 1080p button is nominal 30 for a 30 Hz source and 60 for a 60 Hz source.
        xdo(&["mousemove", "--window", &window, x, "451", "click", "1"])?;
        if num == 60 {
            // Applying limits disables the button immediately. Ctrl+S must still work.
            for (field, value) in [("295", "30"), ("610", "6.16"), ("923", "1")] {
                xdo(&["mousemove", "--window", &window, field, "220", "click", "1"])?;
                xdo(&["type", "--delay", "15", value])?;
            }
            xdo(&["mousemove", "--window", &window, "306", "250", "click", "1"])?;
        }
        assert!(
            rx.try_recv().is_err(),
            "Applying a draft must not send commands"
        );
        xdo(&["key", "ctrl+s"])?;
        let frame = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("Ctrl+S must reach the window after clicking a recommendation")?
            .expect("settings command");
        let Request::Save(config) = frame.request else {
            return Err(io::Error::other("Expected an explicit Save"));
        };
        let saved = config.targets.first().expect("destination");
        assert_eq!(saved.endpoint, target.endpoint);
        assert_eq!(saved.encoding.height, 1080);
        assert_eq!(saved.encoding.video_kbps, 14_000);
        assert_eq!(saved.encoding.fps_divisor, expected);
        if num == 60 {
            let limits = config.limits.expect("profile limits");
            assert_eq!((limits.max_kbps, limits.max_video_sessions), (17_840, 1));
        } else {
            assert!(config.limits.is_none());
        }
        drop(input);
        assert!(child.0.wait()?.success());
    }
    Ok(())
}
