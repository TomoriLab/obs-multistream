#![allow(clippy::expect_used)]
use obs_multistream_destinations::Target;
use obs_multistream_profiles::{Profile, ProfileError};
use std::{fs, mem::DropGuard, path::PathBuf};

fn with_dir(run: impl FnOnce(&std::path::Path)) {
    let dir = std::env::temp_dir().join(format!("oms-{:032x}", getrandom::u64().expect("OS RNG")));
    fs::create_dir(&dir).expect("isolated directory");
    let dir = DropGuard::new(dir, |p: PathBuf| {
        let _ = fs::remove_dir_all(p);
    });
    for name in ["alpha", "other"] {
        let profile = dir.join(name);
        fs::create_dir(&profile).expect("synthetic profile");
        fs::write(
            profile.join("basic.ini"),
            format!("[General]\nName={name}\n"),
        )
        .expect("basic.ini");
    }
    run(&dir);
}

fn prepared(dir: &std::path::Path) -> Profile {
    let mut p = Profile::open(dir, &dir.join("alpha")).expect("open profile");
    let mut draft = p.config().clone();
    draft.targets.push(Target {
        id: "id".into(),
        name: "Example".into(),
        endpoint: "rtmps://example.invalid/live".into(),
        ..Default::default()
    });
    p.save(draft).expect("save");
    p
}

#[test]
fn revisions_and_single_writer_prevent_lost_edits() {
    with_dir(|d| {
        let mut p = prepared(d);
        assert!(matches!(
            Profile::open(d, &d.join("alpha")),
            Err(ProfileError::Busy)
        ));
        assert_eq!(p.config().revision, 1);
        let mut stale = p.config().clone();
        stale.revision = 0;
        assert_eq!(p.save(stale), Err(ProfileError::Conflict));
        let mut invalid = p.config().clone();
        invalid.targets.first_mut().expect("one").endpoint =
            "rtmps://user:secret@example.invalid/app".into();
        assert_eq!(p.save(invalid), Err(ProfileError::Invalid));
        assert_eq!(p.config().revision, 1);
        drop(p);
        let loaded = Profile::open(d, &d.join("alpha")).expect("reload");
        assert_eq!(loaded.config().revision, 1);
        assert!(loaded.reference("id").is_none());
    })
}

#[test]
fn key_rotation_records_orphans_without_exposing_references_in_snapshots() {
    with_dir(|d| {
        let mut p = prepared(d);
        let binding = p.prepare_key("id").expect("pending");
        assert!(p.reference("id").is_none());
        p.activate_key("id", &binding).expect("verified");
        assert_eq!(p.reference("id"), Some(&binding));
        let second = p.prepare_key("id").expect("second");
        assert_ne!(second.reference(), binding.reference());
        drop(p);
        let mut p =
            Profile::open(d, &d.join("alpha")).expect("reload after interrupted key change");
        assert_eq!(p.reference("id"), Some(&binding));
        assert_eq!(p.retired(), std::slice::from_ref(&second));
        assert!(
            !serde_json::to_string(p.config())
                .expect("snapshot")
                .contains(binding.reference())
        );
        p.confirm_deleted(&second).expect("unused key removed");
        let next = p.prepare_key("id").expect("rotate");
        p.activate_key("id", &next).expect("verified");
        assert_eq!(p.retired(), std::slice::from_ref(&binding));
        assert_eq!(p.reference("id"), Some(&next));
        assert_eq!(p.confirm_deleted(&next), Err(ProfileError::Conflict));
        p.forget("id").expect("delete mapping");
        assert!(p.reference("id").is_none());
        assert_eq!(p.retired().len(), 2);
    })
}

#[test]
fn address_edit_invalidates_even_a_pending_key_and_profile_copy_isolated() {
    with_dir(|d| {
        let mut p = prepared(d);
        let token = p.prepare_key("id").expect("new reference");
        p.activate_key("id", &token).expect("activate");
        let pending = p.prepare_key("id").expect("pending");
        let mut draft = p.config().clone();
        draft.targets.first_mut().expect("one").endpoint =
            "rtmps://other.example.invalid/relay".into();
        p.save(draft).expect("new address");
        assert_eq!(p.activate_key("id", &pending), Err(ProfileError::Conflict));
        assert!(p.reference("id").is_none());
        assert!(p.retired().contains(&token));
        let other = Profile::open(d, &d.join("other")).expect("separate profile");
        assert!(other.config().targets.is_empty());
        let mut draft = p.config().clone();
        draft.targets.clear();
        p.save(draft).expect("delete target");
        assert!(p.config().targets.is_empty());
    })
}

#[test]
fn corrupted_storage_is_not_replaced_with_an_empty_configuration() {
    with_dir(|d| {
        drop(prepared(d));
        let path = fs::read_dir(d)
            .expect("open")
            .filter_map(Result::ok)
            .map(|item| item.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("data file");
        fs::write(&path, b"{invalid").expect("fixture");
        assert!(matches!(
            Profile::open(d, &d.join("alpha")),
            Err(ProfileError::Invalid)
        ));
        assert_eq!(fs::read(path).expect("corrupt file"), b"{invalid");
    });
}

#[test]
fn uppercase_store_identifiers_are_rejected_before_any_keychain_request() {
    with_dir(|d| {
        let mut p = prepared(d);
        let item = p.prepare_key("id").expect("new");
        p.activate_key("id", &item).expect("activate");
        drop(p);
        let path = fs::read_dir(d)
            .expect("open")
            .filter_map(Result::ok)
            .map(|item| item.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("file");
        let text = fs::read_to_string(&path)
            .expect("profile")
            .replace(item.reference(), &"AB".repeat(16));
        fs::write(path, text).expect("malformed profile");
        assert!(matches!(
            Profile::open(d, &d.join("alpha")),
            Err(ProfileError::Invalid)
        ));
    });
}

#[test]
fn recreated_profile_at_same_path_does_not_reattach_old_references() {
    with_dir(|root| {
        let profile_dir = root.join("alpha");
        let marker_path = profile_dir.join(".obs-multistream-id");
        let mut profile = prepared(root);
        let original_ref = profile.prepare_key("id").expect("prepare key");
        profile
            .activate_key("id", &original_ref)
            .expect("activate key");
        let original_marker = fs::read_to_string(&marker_path).ok();
        drop(profile);

        // Recreate an OBS profile directory at the identical path without the old marker.
        fs::remove_dir_all(&profile_dir).expect("remove profile directory");
        fs::create_dir(&profile_dir).expect("recreate profile directory");
        fs::write(profile_dir.join("basic.ini"), b"[General]\n").expect("write basic.ini");

        let reopened = Profile::open(root, &profile_dir).expect("open recreated profile");
        assert!(
            reopened.reference("id").is_none(),
            "new directory reused prior key reference"
        );
        assert_eq!(reopened.config().revision, 0);
        assert!(reopened.config().targets.is_empty());
        assert!(reopened.retired().is_empty());
        let original_marker = original_marker.expect("read original marker");
        assert_eq!(original_marker.len(), 96);
        assert!(
            original_marker
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert!(fs::read_to_string(&marker_path).expect("read new marker") != original_marker);
    });
}

#[test]
fn copied_marker_at_other_path_does_not_reattach_references() {
    with_dir(|root| {
        let alpha_dir = root.join("alpha");
        let other_dir = root.join("other");
        let mut alpha = prepared(root);
        let alpha_ref = alpha.prepare_key("id").expect("prepare key");
        alpha.activate_key("id", &alpha_ref).expect("activate key");
        drop(alpha);

        // Simulate OBS recursively copying the profile folder, including its private marker.
        let other_marker = other_dir.join(".obs-multistream-id");
        let copied = fs::read(alpha_dir.join(".obs-multistream-id")).expect("read alpha marker");
        fs::write(&other_marker, &copied).expect("copy marker");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&other_marker, fs::Permissions::from_mode(0o600))
                .expect("set private marker permissions");
        }

        let other = Profile::open(root, &other_dir).expect("open copied profile");
        assert_eq!(other.config().revision, 0);
        assert!(other.config().targets.is_empty());
        assert!(other.reference("id").is_none());
        assert!(other.retired().is_empty());
        let reloaded_alpha = Profile::open(root, &alpha_dir).expect("reopen alpha profile");
        assert_eq!(reloaded_alpha.reference("id"), Some(&alpha_ref));
    });
}

#[test]
fn damaged_broad_permission_and_symlink_markers_are_refused_intact() {
    with_dir(|root| {
        let alpha_dir = root.join("alpha");
        let alpha_marker = alpha_dir.join(".obs-multistream-id");
        drop(prepared(root));

        let damaged = b"BAD-MARKER";
        fs::write(&alpha_marker, damaged).expect("write damaged marker");
        assert!(matches!(
            Profile::open(root, &alpha_dir),
            Err(ProfileError::Invalid)
        ));
        assert_eq!(
            fs::read(&alpha_marker).expect("read damaged marker"),
            damaged
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};

            let other_dir = root.join("other");
            let other_marker = other_dir.join(".obs-multistream-id");
            let valid_nonce = "0123456789abcdef".repeat(6);

            // Broad permissions must be rejected without modifying the marker or its mode.
            fs::write(&other_marker, &valid_nonce).expect("write marker");
            fs::set_permissions(&other_marker, fs::Permissions::from_mode(0o644))
                .expect("set broad permissions");
            assert!(matches!(
                Profile::open(root, &other_dir),
                Err(ProfileError::Invalid)
            ));
            assert_eq!(
                fs::read_to_string(&other_marker).expect("read broad marker"),
                valid_nonce
            );
            let mode = fs::symlink_metadata(&other_marker)
                .expect("stat broad marker")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o644);

            // Symlink markers must be rejected without replacing the link or target file.
            let target_file = root.join("marker-target");
            fs::write(&target_file, &valid_nonce).expect("write symlink target");
            fs::set_permissions(&target_file, fs::Permissions::from_mode(0o600))
                .expect("restrict symlink target");
            fs::remove_file(&other_marker).expect("remove regular marker");
            symlink(&target_file, &other_marker).expect("create symlink marker");
            assert!(matches!(
                Profile::open(root, &other_dir),
                Err(ProfileError::Invalid)
            ));
            assert!(
                fs::symlink_metadata(&other_marker)
                    .expect("stat symlink")
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                fs::read_to_string(&target_file).expect("read symlink target"),
                valid_nonce
            );
        }
    });
}

#[test]
fn missing_invalid_and_unwritable_profile_paths_are_never_initialized() {
    with_dir(|root| {
        let missing = root.join("missing");
        assert!(Profile::open(root, &missing).is_err());
        assert!(!missing.exists());

        let unknown = root.join("arbitrary");
        fs::create_dir(&unknown).expect("directory");
        assert!(Profile::open(root, &unknown).is_err());
        assert_eq!(fs::read_dir(&unknown).expect("unchanged").count(), 0);

        let alpha = root.join("alpha");
        assert!(Profile::open(root, &alpha.join("basic.ini")).is_err());
        assert!(!alpha.join(".obs-multistream-id").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let alias = root.join("alias");
            symlink(&alpha, &alias).expect("test alias");
            assert!(Profile::open(root, &alias).is_err());
            assert!(!alpha.join(".obs-multistream-id").exists());
            symlink(alpha.join("basic.ini"), unknown.join("basic.ini")).expect("test link");
            assert!(Profile::open(root, &unknown).is_err());
            assert!(!unknown.join(".obs-multistream-id").exists());
            fs::set_permissions(&alpha, fs::Permissions::from_mode(0o555))
                .expect("read-only profile");
            let result = Profile::open(root, &alpha);
            fs::set_permissions(&alpha, fs::Permissions::from_mode(0o700))
                .expect("restore fixture");
            assert!(result.is_err());
            assert!(!alpha.join(".obs-multistream-id").exists());
        }
    });
}

#[test]
fn a_retired_or_interrupted_candidate_cannot_be_reactivated() {
    with_dir(|d| {
        let mut p = prepared(d);
        let first = p.prepare_key("id").expect("initial candidate");
        p.activate_key("id", &first).expect("initial activation");
        p.forget("id").expect("retire first key");
        assert_eq!(p.activate_key("id", &first), Err(ProfileError::Conflict));
        let interrupted = p.prepare_key("id").expect("prepare but do not finish");
        drop(p);
        let mut resumed = Profile::open(d, &d.join("alpha")).expect("reopen profile");
        assert_eq!(
            resumed.activate_key("id", &interrupted),
            Err(ProfileError::Conflict)
        );
        assert!(resumed.reference("id").is_none());
    });
}

#[test]
fn reverted_endpoint_does_not_revalidate_an_in_flight_write() {
    with_dir(|d| {
        let mut p = prepared(d);
        let original = p.config().clone();
        let stale = p.prepare_key("id").expect("pending");
        let mut edited = original.clone();
        edited.targets.first_mut().expect("one").endpoint =
            "rtmps://other.example.invalid/live".into();
        p.save(edited).expect("change endpoint");
        let mut restored = original;
        restored.revision = p.config().revision;
        p.save(restored).expect("revert endpoint");
        assert_eq!(p.activate_key("id", &stale), Err(ProfileError::Conflict));
        assert!(p.reference("id").is_none());
    });
}

#[test]
fn persisted_bindings_reject_duplicates_and_positional_records() {
    with_dir(|root| {
        let mut profile = prepared(root);
        let first = profile.prepare_key("id").expect("first");
        profile.activate_key("id", &first).expect("first active");
        let second = profile.prepare_key("id").expect("candidate");
        drop(profile);

        let record = fs::read_dir(root)
            .expect("open")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("record");
        let source = fs::read_to_string(&record).expect("read");
        let first_json = serde_json::to_string(&first).expect("active");
        let second_json = serde_json::to_string(&second).expect("candidate");
        let mut as_tuple: serde_json::Value = serde_json::from_str(&source).expect("configuration");
        let settings = as_tuple.get_mut("config").expect("settings");
        *settings = serde_json::json!([{"max_kbps": 10000, "max_video_sessions": 2}, settings.get("schema_version"),settings.get("revision"),settings.get("targets"),settings.get("presets")]);
        let mut failures = Vec::new();
        for (label, malformed) in [
            (
                "duplicate active target",
                source.replacen(
                    "\"active\":{",
                    &format!("\"active\":{{\"id\":{second_json},"),
                    1,
                ),
            ),
            (
                "positional active reference",
                source.replacen(
                    &first_json,
                    &format!("[\"{}\",\"{}\",1]", first.reference(), first.binding()),
                    1,
                ),
            ),
            (
                "positional retired reference",
                source.replacen(
                    &second_json,
                    &format!("[\"{}\",\"{}\",2]", second.reference(), second.binding()),
                    1,
                ),
            ),
            ("positional settings", as_tuple.to_string()),
        ] {
            assert!(source != malformed);
            fs::write(&record, &malformed).expect("inject malformed data");
            if !matches!(
                Profile::open(root, &root.join("alpha")),
                Err(ProfileError::Invalid)
            ) {
                failures.push(label);
            }
            assert!(fs::read_to_string(&record).expect("unchanged") == malformed);
        }
        assert_eq!(failures, Vec::<&str>::new());
    });
}

#[test]
fn a_duplicate_renamed_to_the_deleted_source_cannot_recover_its_key() {
    with_dir(|root| {
        let source = root.join("alpha");
        let clone = root.join("other");
        let mut first = prepared(root);
        let reference = first.prepare_key("id").expect("prepare");
        first.activate_key("id", &reference).expect("activate");
        drop(first);
        // OBS copies all files when duplicating or renaming a profile.
        let marker = ".obs-multistream-id";
        fs::copy(source.join(marker), clone.join(marker)).expect("copy profile marker");
        drop(Profile::open(root, &clone).expect("activate duplicate"));
        fs::remove_dir_all(&source).expect("remove source");
        fs::rename(&clone, &source).expect("rename duplicate");
        let returned = Profile::open(root, &source).expect("reopen");
        assert!(returned.reference("id").is_none());
        assert!(returned.config().targets.is_empty());
    });
}

#[test]
fn only_the_latest_uncancelled_write_in_the_current_lease_may_activate() {
    with_dir(|root| {
        let mut p = prepared(root);
        let older = p.prepare_key("id").expect("first");
        let newer = p.prepare_key("id").expect("second");
        assert_eq!(p.activate_key("id", &older), Err(ProfileError::Conflict));
        p.forget("id").expect("cancel before activation");
        assert_eq!(p.activate_key("id", &newer), Err(ProfileError::Conflict));
        assert!(p.reference("id").is_none());
        assert_eq!(p.retired().len(), 2);
    });
}

#[cfg(unix)]
#[test]
fn symlinked_profile_with_trailing_separator_is_never_initialized() {
    use std::os::unix::fs::symlink;

    with_dir(|root| {
        let alpha = root.join("alpha");
        let alias = root.join("alias");
        symlink(&alpha, &alias).expect("create profile symlink");

        let mut with_trailing_slash = alias.as_os_str().to_os_string();
        with_trailing_slash.push("/");
        let with_trailing_slash = PathBuf::from(with_trailing_slash);
        let with_cur_dir = alias.join(".");

        assert!(matches!(
            Profile::open(root, &with_trailing_slash),
            Err(ProfileError::Invalid)
        ));
        assert!(matches!(
            Profile::open(root, &with_cur_dir),
            Err(ProfileError::Invalid)
        ));
        assert!(!alpha.join(".obs-multistream-id").exists());
    });
}

#[test]
fn duplicate_reference_versions_are_rejected() {
    with_dir(|root| {
        let mut profile = prepared(root);
        let first = profile.prepare_key("id").expect("first candidate");
        profile.activate_key("id", &first).expect("activate first");
        let second = profile.prepare_key("id").expect("second candidate");
        drop(profile);

        let record = fs::read_dir(root)
            .expect("read storage root")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("profile record");
        let source = fs::read_to_string(&record).expect("read record");
        let second_json = serde_json::to_string(&second).expect("serialize second");
        let colliding_json = second_json.replacen("\"version\":2", "\"version\":1", 1);
        assert!(second_json != colliding_json);
        let malformed = source.replacen(&second_json, &colliding_json, 1);
        assert!(source != malformed);
        fs::write(&record, &malformed).expect("write malformed record");

        assert!(matches!(
            Profile::open(root, &root.join("alpha")),
            Err(ProfileError::Invalid)
        ));
        assert!(fs::read_to_string(&record).expect("unchanged") == malformed);
    });
}
