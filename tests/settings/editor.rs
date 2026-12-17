#![allow(clippy::expect_used)]

use std::collections::BTreeMap;

use obs_multistream_destinations::wire::{Message, Request, Row, Snapshot};
use obs_multistream_destinations::{Config, Control, Encoder, Encoding, Protocol, Target};
use obs_multistream_settings::editor::Editor;

fn target(id: &str, name: &str, protocol: Protocol, control: Control, encoder: Encoder) -> Target {
    let (endpoint, allow_plaintext, srt_encrypted) = match protocol {
        Protocol::Rtmps => (format!("rtmps://{id}.example.com/live"), false, true),
        Protocol::Rtmp => (format!("rtmp://{id}.example.com/live"), true, false),
        Protocol::Srt => (format!("srt://{id}.example.com:9000"), true, false),
    };
    Target {
        id: id.to_owned(),
        name: name.to_owned(),
        protocol,
        endpoint,
        control,
        encoding: Encoding {
            encoder,
            ..Default::default()
        },
        allow_plaintext,
        srt_encrypted,
        ..Default::default()
    }
}

fn row(id: &str, state: &str, has_key: bool, pending: bool) -> Row {
    Row {
        id: id.to_owned(),
        state: state.to_owned(),
        detail: String::new(),
        kbps: None,
        drops: None,
        has_key,
        pending,
        running_encoding: None,
    }
}

fn snapshot(
    epoch: u64,
    serial: u64,
    revision: u64,
    targets: Vec<Target>,
    rows: Vec<Row>,
) -> Snapshot {
    Snapshot {
        epoch,
        serial,
        config: Config {
            revision,
            targets,
            ..Default::default()
        },
        rows,
        main_live: true,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: vec![Encoder::Nvenc],
    }
}

fn single(epoch: u64, serial: u64, revision: u64, id: &str, name: &str, state: &str) -> Snapshot {
    let item = target(
        id,
        name,
        Protocol::Rtmps,
        Control::Independent,
        Encoder::Auto,
    );
    snapshot(
        epoch,
        serial,
        revision,
        vec![item],
        vec![row(id, state, true, false)],
    )
}

fn has_korean(text: &str) -> bool {
    text.chars()
        .any(|ch| ('\u{AC00}'..='\u{D7A3}').contains(&ch))
}

#[test]
fn cross_epoch_resets_state_without_reusing_command_ids() {
    let mut editor = Editor::new(single(1, 10, 2, "t1", "Primary", "idle"));
    assert!(editor.selected.as_deref() == Some("t1") && editor.checked.is_empty());

    // Dirty draft and in-flight save survive stale or equal revisions within the same epoch.
    editor.checked.insert("t1".to_owned());
    editor.draft.targets.first_mut().expect("t1").name = "Edited".to_owned();
    let first = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect("initial save");
    assert_eq!((first.epoch, first.serial, first.revision), (1, 10, 2));
    assert!(editor.dirty() && editor.pending());
    editor.receive(Message::Status(single(1, 10, 1, "t1", "Primary", "idle")));
    assert_eq!(editor.snapshot.config.revision, 2);
    editor.receive(Message::Status(single(1, 10, 2, "t1", "Primary", "idle")));
    assert_eq!(editor.draft.targets.first().expect("t1").name, "Edited");
    assert!(editor.pending());

    // Higher epoch resets draft, selection, checks, and pending state; command IDs stay monotonic.
    editor.receive(Message::Status(single(2, 1, 0, "t2", "Next Epoch", "idle")));
    assert_eq!(
        (
            editor.snapshot.epoch,
            editor.snapshot.serial,
            editor.snapshot.config.revision
        ),
        (2, 1, 0)
    );
    assert!(!editor.pending() && !editor.dirty() && editor.checked.is_empty());
    assert_eq!(editor.selected.as_deref(), Some("t2"));
    let next = editor
        .issue(Request::Credential("t2".to_owned()))
        .expect("post-epoch command");
    assert!(next.id > first.id && (next.epoch, next.serial, next.revision) == (2, 1, 0));
}

#[test]
fn save_conflict_blocks_until_revert_and_handles_reply_status_ordering() {
    let mut editor = Editor::new(single(1, 5, 1, "t1", "Initial", "idle"));
    editor.draft.targets.first_mut().expect("t1").name = "Local Secret Edit".to_owned();

    // Newer remote revision while dirty marks conflict and blocks save without echoing draft data.
    editor.receive(Message::Status(single(
        1,
        5,
        2,
        "t1",
        "Remote Edit",
        "idle",
    )));
    assert_eq!(
        editor.draft.targets.first().expect("t1").name,
        "Local Secret Edit"
    );
    let err = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect_err("conflict blocks save");
    assert!(!err.contains("Local Secret Edit"));

    // Revert clears conflict; matching save completes cleanly when Status precedes Reply.
    editor.revert();
    assert!(!editor.dirty() && editor.draft.targets.first().expect("t1").name == "Remote Edit");
    editor.draft.targets.first_mut().expect("t1").name = "Status First".to_owned();
    let cmd1 = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect("save after revert");
    editor.receive(Message::Status(single(
        1,
        5,
        3,
        "t1",
        "Status First",
        "idle",
    )));
    editor.receive(Message::Reply {
        id: cmd1.id,
        ok: true,
        detail: String::new(),
    });
    assert!(!editor.dirty() && !editor.pending());

    // Matching save also clears cleanly when Reply precedes the updated Status revision.
    editor.draft.targets.first_mut().expect("t1").name = "Reply First".to_owned();
    let cmd2 = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect("second save");
    editor.receive(Message::Reply {
        id: cmd2.id,
        ok: true,
        detail: String::new(),
    });
    editor.receive(Message::Status(single(
        1,
        5,
        4,
        "t1",
        "Reply First",
        "idle",
    )));
    assert!(!editor.dirty() && !editor.pending());
    editor.draft.targets.first_mut().expect("t1").name = "Clean Followup".to_owned();
    assert!(editor.issue(Request::Save(editor.draft.clone())).is_ok());
}

#[test]
fn command_replay_and_issue_guards() {
    let mut editor = Editor::new(single(1, 7, 1, "t1", "Primary", "idle"));
    editor.checked.insert("t1".to_owned());

    // Reject reserved, empty, duplicate, dirty, and stale start requests without echoing data.
    assert!(editor.issue(Request::Activate).is_err());
    assert!(editor.issue(Request::Start(vec![])).is_err());
    assert!(
        editor
            .issue(Request::Start(vec!["t1".to_owned(), "t1".to_owned()]))
            .is_err()
    );
    let stale = editor
        .issue(Request::Start(vec!["stale_secret_id".to_owned()]))
        .expect_err("stale");
    assert!(!stale.contains("stale_secret_id"));
    editor.draft.targets.first_mut().expect("t1").name = "Unsaved".to_owned();
    assert!(editor.issue(Request::Start(vec!["t1".to_owned()])).is_err());
    editor.revert();

    // Enforce single in-flight command; unknown or replayed replies do not alter pending state.
    let cmd1 = editor
        .issue(Request::Start(vec!["t1".to_owned()]))
        .expect("valid start");
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());
    editor.receive(Message::Reply {
        id: cmd1.id + 50,
        ok: true,
        detail: String::new(),
    });
    assert!(editor.pending());
    editor.receive(Message::Reply {
        id: cmd1.id,
        ok: false,
        detail: "거부".to_owned(),
    });
    assert!(!editor.pending());
    editor.receive(Message::Reply {
        id: cmd1.id,
        ok: true,
        detail: String::new(),
    });

    // Live rows block credential/endpoint saves, while encoding changes defer to next start.
    editor.receive(Message::Status(single(1, 7, 1, "t1", "Primary", "live")));
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());
    assert!(editor.issue(Request::Forget("t1".to_owned())).is_err());
    assert!(
        editor
            .issue(Request::Save(Config {
                revision: 1,
                ..Default::default()
            }))
            .is_err()
    );
    editor
        .draft
        .targets
        .first_mut()
        .expect("t1")
        .encoding
        .video_kbps = 4500;
    let cmd2 = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect("live encoding save");
    assert!(cmd2.id > cmd1.id);
    editor.receive(Message::Reply {
        id: cmd2.id,
        ok: true,
        detail: String::new(),
    });
    editor.receive(Message::Status(snapshot(
        1,
        7,
        2,
        editor.draft.targets.clone(),
        vec![row("t1", "live", true, false)],
    )));
    editor.draft.targets.first_mut().expect("t1").endpoint =
        "rtmps://bad-host.example.com/secret".to_owned();
    let err = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect_err("live endpoint edit");
    assert!(!err.contains("bad-host"));
}

#[test]
fn preflight_plan_excludes_blocked_targets_with_korean_reasons() {
    obs_multistream_i18n::set_language("ko");
    let specs = [
        (
            "ok_rtmps",
            "RTMPS",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Auto,
            "idle",
            true,
            false,
        ),
        (
            "ok_srt",
            "SRT",
            Protocol::Srt,
            Control::Independent,
            Encoder::Auto,
            "idle",
            false,
            false,
        ),
        (
            "no_key",
            "NoKey",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Auto,
            "idle",
            false,
            false,
        ),
        (
            "live_row",
            "Live",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Auto,
            "live",
            true,
            false,
        ),
        (
            "pending_row",
            "Pend",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Auto,
            "idle",
            true,
            true,
        ),
        (
            "linked_wait",
            "Link",
            Protocol::Rtmps,
            Control::Linked,
            Encoder::Auto,
            "idle",
            true,
            false,
        ),
        (
            "no_hw",
            "NoHW",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Qsv,
            "idle",
            true,
            false,
        ),
        (
            "unchecked",
            "Skip",
            Protocol::Rtmps,
            Control::Independent,
            Encoder::Auto,
            "idle",
            true,
            false,
        ),
    ];
    let targets = specs
        .iter()
        .map(|&(id, name, proto, ctrl, enc, _, _, _)| target(id, name, proto, ctrl, enc))
        .collect();
    let rows = specs
        .iter()
        .map(|&(id, _, _, _, _, state, key, pend)| row(id, state, key, pend))
        .collect();
    let mut initial = snapshot(1, 3, 1, targets, rows);
    initial.main_live = false;
    let mut editor = Editor::new(initial.clone());
    editor.checked.extend(
        [
            "ok_rtmps",
            "ok_srt",
            "no_key",
            "live_row",
            "pending_row",
            "linked_wait",
            "no_hw",
            "ghost",
        ]
        .map(str::to_owned),
    );

    let plan = editor.plan();
    assert_eq!(
        plan.eligible,
        vec!["ok_rtmps".to_owned(), "ok_srt".to_owned()]
    );
    let excluded: BTreeMap<&str, &str> = plan
        .excluded
        .iter()
        .map(|(id, why)| (id.as_str(), why.as_str()))
        .collect();
    for id in [
        "no_key",
        "live_row",
        "pending_row",
        "linked_wait",
        "no_hw",
        "ghost",
    ] {
        assert!(has_korean(
            excluded.get(id).copied().expect("excluded reason")
        ));
    }
    assert!(!excluded.contains_key("unchecked"));

    // Delayed main blocks linked; no actual HW encoder blocks Auto; dirty draft blocks all checked.
    let mut delayed = initial.clone();
    delayed.main_live = true;
    delayed.delayed = true;
    delayed.encoders = vec![Encoder::Main];
    editor.receive(Message::Status(delayed));
    let hw = editor.plan();
    assert!(
        hw.eligible.is_empty()
            && hw
                .excluded
                .iter()
                .any(|(id, why)| id == "linked_wait" && has_korean(why))
    );
    assert!(
        hw.excluded
            .iter()
            .any(|(id, why)| id == "ok_rtmps" && has_korean(why))
    );
    editor.receive(Message::Status(initial));
    editor.draft.targets.first_mut().expect("ok_rtmps").name = "Dirty".to_owned();
    let dirty = editor.plan();
    assert!(
        dirty.eligible.is_empty()
            && dirty
                .excluded
                .iter()
                .any(|(id, why)| id == "ok_srt" && has_korean(why))
    );
}
#[test]
fn missing_key_in_partial_selection_starts_only_eligible() {
    let targets = ["a", "b"]
        .map(|id| target(id, id, Protocol::Rtmps, Control::Independent, Encoder::Auto))
        .to_vec();
    let rows = vec![
        row("a", "idle", true, false),
        row("b", "idle", false, false),
    ];
    let mut editor = Editor::new(snapshot(1, 1, 1, targets, rows));
    editor.checked.insert("a".into());
    editor.checked.insert("b".into());

    let plan = editor.plan();
    assert_eq!(plan.eligible, vec!["a".to_string()]);
    assert_eq!(plan.excluded.first().expect("excluded").0, "b");
    assert!(
        editor
            .issue(Request::Start(vec!["a".into(), "b".into()]))
            .is_err()
    );
    assert!(editor.issue(Request::Start(plan.eligible)).is_ok());
}
#[test]
fn stale_serial_status_is_ignored_and_emergency_stop_invalidates_preflight() {
    let mut editor = Editor::new(single(1, 10, 2, "t1", "Primary", "idle"));
    editor.checked.insert("t1".to_owned());
    let plan = editor.plan();
    assert_eq!(plan.eligible, vec!["t1".to_owned()]);

    // Emergency stop increments serial at the same revision and invalidates prior preflight.
    editor.receive(Message::Status(single(1, 11, 2, "t1", "Primary", "idle")));
    assert_eq!(editor.snapshot.serial, 11);
    assert!(editor.checked.is_empty());
    assert!(editor.issue(Request::Start(plan.eligible)).is_err());

    // Out-of-order status with a stale serial must not roll back serial or row state.
    editor.receive(Message::Status(single(1, 10, 2, "t1", "Primary", "live")));
    assert_eq!(editor.snapshot.serial, 11);
    assert_eq!(editor.snapshot.rows.first().expect("t1").state, "idle");
    editor.checked.insert("t1".to_owned());
    let cmd = editor
        .issue(Request::Start(vec!["t1".to_owned()]))
        .expect("fresh start");
    assert_eq!(cmd.serial, 11);
}

#[test]
fn save_pending_blocks_overlap_across_same_rev_status_until_new_rev_arrives() {
    let mut editor = Editor::new(single(1, 5, 1, "t1", "Initial", "idle"));
    editor.draft.targets.first_mut().expect("t1").name = "Edited".to_owned();
    let cmd = editor
        .issue(Request::Save(editor.draft.clone()))
        .expect("save");

    // Reply(ok) before Status(rev+1) must keep pending active across same-revision stats.
    editor.receive(Message::Reply {
        id: cmd.id,
        ok: true,
        detail: String::new(),
    });
    editor.receive(Message::Status(single(1, 5, 1, "t1", "Initial", "idle")));
    assert!(editor.pending() && editor.dirty());
    assert!(editor.issue(Request::Save(editor.draft.clone())).is_err());
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());

    // Matching higher-revision status completes the save and unblocks commands.
    editor.receive(Message::Status(single(1, 5, 2, "t1", "Edited", "idle")));
    assert!(!editor.pending() && !editor.dirty());
    assert_eq!(editor.snapshot.config.revision, 2);
}

#[test]
fn credential_race_requires_unchanged_committed_target_and_inactive_row() {
    let mut editor = Editor::new(single(1, 4, 1, "t1", "Primary", "failed"));
    assert!(editor.issue(Request::Activate).is_err());

    // Unsaved target edit or removal in draft must block Credential and Forget.
    editor.draft.targets.first_mut().expect("t1").endpoint =
        "rtmps://changed.example.com/live".to_owned();
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());
    assert!(editor.issue(Request::Forget("t1".to_owned())).is_err());
    editor.draft.targets.clear();
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());
    editor.revert();

    // Pending row blocks even in idle; clean committed target in failed state succeeds.
    let pending_snap = snapshot(
        1,
        4,
        1,
        editor.snapshot.config.targets.clone(),
        vec![row("t1", "idle", true, true)],
    );
    editor.receive(Message::Status(pending_snap));
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_err());
    editor.receive(Message::Status(single(1, 4, 1, "t1", "Primary", "failed")));
    assert!(editor.issue(Request::Credential("t1".to_owned())).is_ok());
}
