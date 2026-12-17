#![allow(clippy::expect_used)]
//! Run as a separate test binary because the OBS language is process-wide.

use obs_multistream_destinations::{Config, wire::Snapshot};
use obs_multistream_settings::editor::Editor;

#[test]
fn localized_draft_labels_preserve_inserted_names_and_never_send_credentials() {
    for (tag, new_name, duplicate, required) in [
        ("ko-KR", "새 송출지", "사본", "변경"),
        ("en-US", "New destination", "copy", "Save"),
        ("ja-JP", "新規配信先", "コピー", "保存"),
        ("jp", "新規配信先", "コピー", "保存"),
        ("unknown", "New destination", "copy", "Save"),
    ] {
        obs_multistream_i18n::set_language(tag);
        let mut editor = Editor::new(Snapshot {
            epoch: 1,
            serial: 1,
            config: Config::default(),
            rows: vec![],
            main_live: false,
            main_kbps: None,
            devices: vec![],
            probing: false,
            program: None,
            delayed: false,
            encoders: vec![],
        });
        editor.add("a".into()).expect("add");
        assert_eq!(editor.current().expect("current").name, new_name);
        editor.add("b".into()).expect("add");
        assert!(editor.current().expect("current").name.contains('2'));
        editor.current_mut().expect("current").name = "Studio {number}".into();
        editor.duplicate("c".into()).expect("duplicate");
        let name = &editor.current().expect("duplicate").name;
        assert!(name.contains("Studio {number}") && name.contains(duplicate));
        let error = editor
            .issue(obs_multistream_destinations::wire::Request::Credential(
                "c".into(),
            ))
            .expect_err("uncommitted target");
        assert!(error.contains(required), "{tag} should explain how to save");
        assert!(!error.contains("settings."));
    }
}
