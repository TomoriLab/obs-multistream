#![allow(clippy::expect_used)]

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use obs_multistream_destinations::Config;
use obs_multistream_destinations::wire::{Command, Message, Row, Snapshot};

use super::SettingsProcess;

const POLL_TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn snapshot(epoch: u64) -> Snapshot {
    Snapshot {
        epoch,
        serial: 0,
        config: Config::default(),
        rows: vec![],
        main_live: false,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: vec![],
    }
}

fn wait_command(process: &mut SettingsProcess) -> Command {
    let deadline = Instant::now() + POLL_TIMEOUT;
    loop {
        if let Some(command) = process.poll().expect("poll command") {
            return command;
        }
        assert!(Instant::now() < deadline, "timed out waiting for command");
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_error(process: &mut SettingsProcess) {
    let deadline = Instant::now() + POLL_TIMEOUT;
    loop {
        if process.poll().is_err() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for error");
        thread::sleep(POLL_INTERVAL);
    }
}

#[test]
fn rejects_nonabsolute_and_wrong_executable_name() {
    let relative = Path::new("obs-multistream-settings");
    assert!(SettingsProcess::launch(relative, snapshot(1)).is_err());

    let wrong_name = std::env::current_exe()
        .expect("current test executable")
        .with_file_name("not-settings-helper");
    assert!(SettingsProcess::launch(&wrong_name, snapshot(1)).is_err());
}

#[test]
fn round_trips_commands_focus_and_reply() {
    let fixture = fixture();
    let mut process =
        SettingsProcess::launch(&fixture.executable, snapshot(1)).expect("launch helper");

    assert_eq!(wait_command(&mut process).id, 1);

    process.send(Message::Focus).expect("send focus");
    assert_eq!(wait_command(&mut process).id, 2);

    process
        .send(Message::Reply {
            id: 2,
            ok: true,
            detail: String::from("ready"),
        })
        .expect("send reply");
    assert_eq!(wait_command(&mut process).id, 3);

    // Confirm poll stays nonblocking when the helper is idle.
    assert_eq!(process.poll().expect("idle poll"), None);
}

#[test]
fn rejects_protocol_errors_and_child_exit() {
    let fixture = fixture();
    for epoch in [2, 3, 6, 7, 8] {
        let mut process =
            SettingsProcess::launch(&fixture.executable, snapshot(epoch)).expect("launch helper");
        wait_error(&mut process);
    }
}

#[test]
fn detects_inbound_flood_overflow() {
    let fixture = fixture();
    let mut process =
        SettingsProcess::launch(&fixture.executable, snapshot(5)).expect("launch helper");

    // Allow the helper to exceed the bounded inbound queue before the first poll.
    thread::sleep(Duration::from_millis(150));
    wait_error(&mut process);
}

#[test]
fn hung_peer_does_not_block_send_or_drop() {
    let fixture = fixture();
    let mut process =
        SettingsProcess::launch(&fixture.executable, snapshot(4)).expect("launch helper");

    assert_eq!(wait_command(&mut process).id, 1);
    let marker = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.executable.with_file_name("alive"))
        .expect("lifetime marker");
    assert!(matches!(
        marker.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let mut large = snapshot(4);
    large.rows = (0..64)
        .map(|index| Row {
            id: format!("dest-{index}"),
            state: String::from("live"),
            detail: "x".repeat(512),
            kbps: Some(6000),
            drops: Some(0),
            has_key: true,
            pending: false,
            running_encoding: None,
        })
        .collect();

    let start = Instant::now();
    // Replies cannot be coalesced and eventually fill the kernel's send buffer.
    for id in 1..=12 {
        process
            .send(Message::Reply {
                id,
                ok: true,
                detail: "x".repeat(96 * 1024),
            })
            .expect("queue reply");
    }
    for serial in 1..=64 {
        large.serial = serial;
        process
            .send(Message::Status(large.clone()))
            .expect("queue latest status");
    }
    drop(process);

    // Ensure Drop terminates a wedged helper well before its 15s sleep expires.
    assert!(start.elapsed() < POLL_TIMEOUT);
    marker
        .try_lock()
        .expect("child released its lifetime lock before Drop returned");
}

struct Fixture {
    executable: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(directory) = self.executable.parent() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn fixture() -> Fixture {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::current_exe().expect("test binary");
    let dir = root.with_file_name(format!(
        "test-settings-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).expect("fresh fixture directory");
    let fixture = Fixture {
        executable: dir.join(format!(
            "obs-multistream-settings{}",
            std::env::consts::EXE_SUFFIX
        )),
    };
    let source = dir.join("fixture.rs");
    std::fs::write(&source, include_str!("settings_fixture.rs")).expect("write helper source");
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let status = std::process::Command::new(compiler)
        .args(["--edition=2024", "-Dwarnings"])
        .arg(source)
        .arg("-o")
        .arg(&fixture.executable)
        .status()
        .expect("compile test helper");
    assert!(status.success());
    fixture
}

#[cfg(unix)]
#[test]
fn helper_must_not_be_a_symbolic_link() {
    let fixture = fixture();
    let path = fixture.executable.with_file_name("real");
    std::fs::rename(&fixture.executable, &path).expect("move fixture");
    std::os::unix::fs::symlink(path, &fixture.executable).expect("symlink fixture");
    assert!(SettingsProcess::launch(&fixture.executable, snapshot(1)).is_err());
}

#[test]
fn parent_environment_is_not_forwarded_wholesale() {
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let fixture = fixture();
    let mut process =
        SettingsProcess::launch(&fixture.executable, snapshot(9)).expect("launch helper");
    assert_eq!(wait_command(&mut process).id, 1);
}

#[test]
fn bounded_mailbox_coalesces_status_while_preserving_replies() {
    use super::mailbox::Mailbox;
    let mailbox = Mailbox::default();
    for id in 1..=16 {
        mailbox
            .push(Message::Status(snapshot(id)))
            .expect("replace status");
        mailbox.push(Message::Focus).expect("coalesce focus");
        mailbox
            .push(Message::Reply {
                id,
                ok: true,
                detail: String::new(),
            })
            .expect("ordered reply");
    }
    for id in 1..=16 {
        assert_eq!(
            mailbox.next().expect("queued reply"),
            Message::Reply {
                id,
                ok: true,
                detail: String::new()
            }
        );
    }
    assert_eq!(mailbox.next().expect("focus"), Message::Focus);
    assert_eq!(
        mailbox.next().expect("snapshot"),
        Message::Status(snapshot(16))
    );
    mailbox.close();
    assert!(mailbox.next().is_err());
}

#[test]
fn reply_overflow_invalidates_the_session() {
    use super::mailbox::Mailbox;
    let mailbox = Mailbox::default();
    for id in 1..=17 {
        let result = mailbox.push(Message::Reply {
            id,
            ok: true,
            detail: String::new(),
        });
        assert_eq!(result.is_ok(), id <= 16);
    }
    assert!(mailbox.poll().is_err());
    assert!(mailbox.next().is_err());
}

#[test]
fn malformed_frame_ends_the_settings_channel_before_parent_drop() {
    let fixture = fixture();
    let mut process = SettingsProcess::launch(&fixture.executable, snapshot(2)).expect("launch");
    wait_error(&mut process);
    let deadline = Instant::now() + POLL_TIMEOUT;
    while process.child.try_wait().expect("wait for child").is_none() {
        assert!(
            Instant::now() < deadline,
            "invalid IPC left a child waiting for EOF"
        );
        thread::sleep(POLL_INTERVAL);
    }
}
