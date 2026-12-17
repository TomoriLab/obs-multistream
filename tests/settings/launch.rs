#![cfg(feature = "native")]
#![allow(clippy::expect_used)]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn rejects_missing_corrupt_and_wrong_version_parents_before_gui_startup() {
    for bytes in [
        b"".as_slice(),
        b"not-json fake-stream-key\n",
        b"{\"version\":42,\"payload\":\"focus\"}\n",
        b"{\"version\":1,\"payload\":\"focus\"}\n",
    ] {
        let mut proc = Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("settings child");
        proc.stdin
            .take()
            .expect("stdin")
            .write_all(bytes)
            .expect("write");
        let result = proc.wait_with_output().expect("exit");
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("fake-stream-key"));
    }
}

#[test]
fn never_echoes_unrecognized_command_line_arguments() {
    let result = Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
        .arg("--fake-stream-key")
        .output()
        .expect("exit");
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&result.stderr).contains("fake-stream-key"));
}
#[test]
#[ignore = "requires an isolated native display with a working GPU backend"]
fn child_window_exits_after_parent_pipe_is_closed() {
    use obs_multistream_destinations::{
        Config,
        wire::{Message, Snapshot, write_frame},
    };
    use std::time::{Duration, Instant};

    let mut proc = Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("settings child");
    let mut input = proc.stdin.take().expect("stdin");
    write_frame(
        &mut input,
        &Message::Status(Snapshot {
            epoch: 1,
            serial: 2,
            config: Config::default(),
            rows: Vec::new(),
            main_live: false,
            main_kbps: None,
            devices: vec![],
            probing: false,
            program: None,
            delayed: false,
            encoders: Vec::new(),
        }),
    )
    .expect("status");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(proc.try_wait().expect("running").is_none());
    write_frame(&mut input, &Message::Focus).expect("focus");
    drop(input);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && proc.try_wait().expect("status").is_none() {
        std::thread::sleep(Duration::from_millis(50));
    }
    if proc.try_wait().expect("status").is_none() {
        proc.kill().expect("kill stale child");
    }
    let result = proc.wait_with_output().expect("exit");
    assert!(result.status.success());
    assert!(result.stdout.is_empty());
}

#[cfg(target_os = "linux")]
mod native_ipc;
#[cfg(target_os = "linux")]
#[test]
fn a_missing_display_exits_instead_of_waiting_as_an_invisible_server() {
    use std::time::{Duration, Instant};
    let mut child = Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
        .arg("--demo")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/tmp/nonexistent-multistream-dbus",
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("child");
    let end = Instant::now() + Duration::from_secs(3);
    while child.try_wait().expect("child status").is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(40));
    }
    if child.try_wait().expect("child status").is_none() {
        child.kill().expect("kill headless child");
    }
    let output = child.wait_with_output().expect("exit");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}
#[test]
fn reports_cli_usage_in_each_requested_language_without_echoing_input() {
    for (tag, expected) in [
        ("en-US", "OBS settings"),
        ("ko-KR", "상세 설정"),
        ("ja-JP", "詳細設定"),
        ("jp", "詳細設定"),
        ("unmapped", "OBS settings"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_obs-multistream-settings"))
            .env("OBS_MULTISTREAM_LOCALE", tag)
            .arg("--unsupported-secret")
            .output()
            .expect("child");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            message.contains(expected),
            "{tag} should show localized usage"
        );
        assert!(!message.contains("unsupported-secret"));
        assert!(!message.contains("settings.cli."));
    }
}
