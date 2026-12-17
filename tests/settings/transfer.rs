#![allow(clippy::expect_used)]

use obs_multistream_destinations::{
    Config, Control, Protocol, Target,
    wire::{Message, Request, Row, Snapshot},
};
use obs_multistream_settings::{application::transfer::Transfer, editor::Editor, storage};
use std::{
    fs,
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn editor() -> Editor {
    Editor::new(Snapshot {
        epoch: 4,
        serial: 5,
        main_live: true,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: vec![],
        rows: vec![Row {
            id: "existing".into(),
            state: "live".into(),
            kbps: Some(6400),
            drops: Some(0),
            detail: "unrelated-diagnostic".into(),
            has_key: true,
            pending: false,
            running_encoding: None,
        }],
        config: Config {
            revision: 11,
            targets: vec![Target {
                id: "existing".into(),
                name: "방송".into(),
                control: Control::Linked,
                protocol: Protocol::Rtmp,
                auto_start: true,
                allow_plaintext: true,
                endpoint: "rtmp://stream.example.org/live".into(),
                ..Target::default()
            }],
            ..Config::default()
        },
    })
}

fn folder() -> DropGuard<PathBuf, impl FnOnce(PathBuf)> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "settings-transfer-{}-{}",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed)
    );
    let dir = std::env::temp_dir()
        .canonicalize()
        .expect("test temp")
        .join(unique);
    fs::create_dir(&dir).expect("fresh temp");
    DropGuard::new(dir, |path| {
        let _ = fs::remove_dir_all(path);
    })
}

fn output(base: &Editor, dir: &Path) -> PathBuf {
    let path = dir.join("設定.json");
    let request = Transfer::begin(base).expect("begin");
    storage::export(&path, &request, || Some(1)).expect("export new file");
    path
}

#[test]
fn import_requires_preview_then_manual_approval_and_save_without_starting() {
    let mut app = editor();
    let prior = app.snapshot.clone();
    app.checked.insert("existing".into());
    let dir = folder();
    let path = output(&app, &dir);
    let text = fs::read_to_string(&path).expect("JSON file");
    for private in [
        "auto_start",
        "allow_plaintext",
        "unrelated-diagnostic",
        "existing",
        "has_key",
        "revision",
    ] {
        assert!(!text.contains(private));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path)
                .expect("JSON access")
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    let req = Transfer::begin(&app).expect("request");
    let review = storage::import(&path, &req, || Some("imported".into())).expect("preview");
    assert!(!app.dirty() && !app.pending());
    assert_eq!(review.targets().len(), 1);
    assert_eq!(review.plaintext(), 1);
    assert!(review.presets().is_empty());
    assert!(review.append(&mut app));
    assert_eq!(app.snapshot, prior);
    assert!(app.active("existing"));
    assert_eq!(app.draft.targets.first(), prior.config.targets.first());
    assert_eq!(app.selected.as_deref(), Some("imported"));
    assert!(!app.checked.contains("imported") && app.checked.contains("existing"));
    assert!(app.dirty() && !app.pending());
    assert!(!app.current().expect("new target").auto_start);
    assert!(app.issue(Request::Save(app.draft.clone())).is_err());
    assert!(app.issue(Request::Start(vec!["imported".into()])).is_err());
    app.current_mut().expect("imported").allow_plaintext = true;
    let save = app
        .issue(Request::Save(app.draft.clone()))
        .expect("explicit save");
    assert_eq!(save.revision, 11);
    assert_eq!(save.epoch, 4);
}

#[test]
fn stale_preview_never_discards_an_edit_or_crosses_a_profile_boundary() {
    let dir = folder();
    let path = output(&editor(), &dir);
    for change in 0..5 {
        let mut app = editor();
        let request = Transfer::begin(&app).expect("begin");
        let review = storage::import(&path, &request, || Some("new".into())).expect("preview");
        let mut snapshot = app.snapshot.clone();
        match change {
            0 => snapshot.epoch += 1,
            1 => snapshot.serial += 1,
            2 => snapshot.config.revision += 1,
            3 => app.current_mut().expect("row").name = "updated".into(),
            _ => assert!(request.cancel()),
        }
        app.receive(Message::Status(snapshot));
        let before = app.draft.clone();
        assert!(!request.current(&app));
        assert!(!review.append(&mut app));
        assert_eq!(before, app.draft);
        assert!(!app.pending());
    }
}

#[test]
fn dirty_invalid_or_pending_drafts_never_open_a_transfer() {
    let mut app = editor();
    app.current_mut().expect("row").name = "renamed".into();
    assert!(Transfer::begin(&app).is_none());
    app.issue(Request::Save(app.draft.clone()))
        .expect("pending");
    app.draft = app.snapshot.config.clone();
    assert!(Transfer::begin(&app).is_none());
    let mut app = editor();
    app.current_mut().expect("target").allow_plaintext = false;
    app.snapshot.config = app.draft.clone();
    assert!(Transfer::begin(&app).is_none());
}

#[test]
fn export_races_never_replace_a_file_or_leave_temporary_files() {
    let dir = folder();
    let path = dir.join("new.json");
    let count = std::thread::scope(|scope| {
        let handles = (1..=6)
            .map(|id| {
                let path = &path;
                scope.spawn(move || {
                    let req = Transfer::begin(&editor()).expect("begin");
                    storage::export(path, &req, || Some(id)).is_ok()
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .filter_map(|thread| thread.join().ok())
            .filter(|won| *won)
            .count()
    });
    assert_eq!(count, 1);
    assert_eq!(fs::read_dir(&*dir).expect("folder").count(), 1);
    let req = Transfer::begin(&editor()).expect("begin");
    assert!(storage::import(&path, &req, || Some("copy".into())).is_ok());
    fs::write(&path, b"keep").expect("marker");
    assert!(storage::export(&path, &req, || Some(123)).is_err());
    assert_eq!(fs::read(&path).expect("original"), b"keep");
}

#[test]
fn only_selected_bounded_regular_json_files_are_accepted() {
    let dir = folder();
    let path = dir.join("bad.json");
    let req = Transfer::begin(&editor()).expect("begin");
    let other = dir.join("script.cmd");
    let directory = dir.join("folder.json");
    fs::create_dir(&directory).expect("folder");
    fs::write(&path, vec![b' '; 128 * 1024 + 1]).expect("oversize");
    let relative = Path::new("forbidden.json");
    for selected in [&path, &other, &directory, relative] {
        assert!(storage::import(selected, &req, || Some("new".into())).is_err());
        assert!(storage::export(selected, &req, || Some(1)).is_err());
    }
    fs::remove_file(&path).expect("cleanup");
    assert!(storage::export(&path, &req, || None).is_err());
    assert!(
        storage::export(&path, &req, || {
            req.cancel();
            Some(42)
        })
        .is_err()
    );
    assert!(storage::export(&path, &req, || Some(1)).is_err());
    assert!(!path.exists());
    assert_eq!(fs::read_dir(&*dir).expect("folder").count(), 1);
}

#[cfg(unix)]
#[test]
fn symlinks_dangling_paths_and_fifos_are_never_opened_or_replaced() {
    use std::{os::unix::fs::symlink, process::Command};
    let dir = folder();
    let original = output(&editor(), &dir);
    let req = Transfer::begin(&editor()).expect("begin");
    let alias = dir.join("alias.json");
    let dangling = dir.join("dangling.json");
    let fifo = dir.join("pipe.json");
    let parent = dir.join("link");
    symlink(&original, &alias).expect("file alias");
    symlink(dir.join("missing.json"), &dangling).expect("dangling");
    symlink(&*dir, &parent).expect("parent alias");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo")
            .success()
    );
    for path in [
        &alias,
        &dangling,
        &parent.join("設定.json"),
        &fifo,
        &parent.join("new.json"),
    ] {
        assert!(storage::import(path, &req, || Some("test".into())).is_err());
        assert!(storage::export(path, &req, || Some(1)).is_err());
    }
    assert!(alias.is_symlink() && dangling.is_symlink());
    assert!(!dir.join("new.json").exists());
}
#[test]
fn worker_cancellation_between_id_generation_and_preview_discards_the_result() {
    let dir = folder();
    let app = editor();
    let request = Transfer::begin(&app).expect("request");
    let output = dir.join("out.json");
    storage::export(&output, &request, || Some(27)).expect("fresh export");
    assert!(!request.current(&app));
    assert!(storage::export(&dir.join("reused.json"), &request, || Some(1)).is_err());
    let request = Transfer::begin(&app).expect("another request");
    let result = storage::import(&output, &request, || {
        assert!(request.cancel());
        Some("ignored".into())
    });
    assert!(matches!(result, Err(storage::FileError::Cancelled)));
    assert!(!app.pending() && !app.dirty());
}

#[cfg(windows)]
#[test]
fn device_names_streams_and_remote_paths_are_rejected_before_open() {
    let request = Transfer::begin(&editor()).expect("request");
    for bad in [
        r"C:\CON.json",
        r"C:\COM1.json",
        r"C:\COM¹.json",
        r"C:\NUL .json",
        r"C:\note.txt:stream.json",
        r"C:\dir \a.json",
        r"\\host.invalid\settings\file.json",
        r"\\.\pipe\settings.json",
    ] {
        assert!(matches!(
            storage::import(Path::new(bad), &request, || None),
            Err(storage::FileError::Path)
        ));
    }
}
#[cfg(unix)]
#[test]
fn an_ancestor_changed_after_the_picker_is_rejected_before_staging() {
    use std::os::unix::fs::symlink;
    let dir = folder();
    let folder = dir.join("chosen");
    let other = dir.join("other");
    fs::create_dir(&folder).expect("initial");
    fs::create_dir(&other).expect("other");
    let collision = other.join(format!(".obs-multistream-{:032x}.tmp", 8));
    fs::write(&collision, b"keep").expect("marker");
    let path = folder.join("choice.json");
    let request = Transfer::begin(&editor()).expect("request");
    let result = storage::export(&path, &request, || {
        fs::remove_dir(&folder).expect("switch directory");
        symlink(&other, &folder).expect("new alias");
        Some(8)
    });
    assert_eq!(result, Err(storage::FileError::Path));
    assert_eq!(fs::read(&collision).expect("marker"), b"keep");
    assert!(!path.exists());
}
