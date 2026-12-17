//! These tests exercise the controller with an inert vault and no media adapter calls.
use super::*;

fn persisted(s: &mut Session) -> Reference {
    let reference = s.profile.prepare_key("a").expect("persist candidate");
    s.profile.activate_key("a", &reference).expect("verified");
    reference
}

fn ask(s: &mut Session, ui: &Frontend, forget: bool) -> u64 {
    s.prompt("a", forget, ui).expect("prompt");
    s.prompt.as_ref().expect("pending").token
}

#[test]
fn session_only_requires_explicit_forget_of_a_saved_key() {
    fixture(|app| {
        let (worker, queue) = Worker::buffered(2);
        let s = app.session.as_mut().expect("session");
        let old = persisted(s);
        let token = ask(s, &app.ui, false);
        assert!(matches!(
            app.ui.lock().expect("ui").prompt.as_ref(),
            Some(Prompt::Open {
                has_saved_key: true,
                ..
            })
        ));
        assert_eq!(
            s.submit_secret(token, 2, fresh(), &worker),
            Err(tr("plugin.forget_before_session"))
        );
        assert_eq!(s.profile.reference("a"), Some(&old));
        assert!(!s.secrets.contains_key("a"));
        assert!(queue.try_recv().is_err());
        let token = ask(s, &app.ui, true);
        s.submit_secret(token, 3, fresh(), &worker)
            .expect("explicitly forget");
        assert!(matches!(queue.try_recv(), Ok(Task::Delete(item)) if item == old));
        let token = ask(s, &app.ui, false);
        assert!(matches!(
            app.ui.lock().expect("ui").prompt.as_ref(),
            Some(Prompt::Open {
                has_saved_key: false,
                ..
            })
        ));
        s.submit_secret(token, 2, fresh(), &worker)
            .expect("session");
        assert!(s.profile.reference("a").is_none());
        assert!(s.secrets.contains_key("a"));
        app.receive(Input::StopAll);
        assert!(app.session.as_ref().expect("session").needs_key("a"));
    });
}

#[test]
fn retiring_backlog_advances_when_the_queue_becomes_available() {
    fixture(|app| {
        let (worker, queue) = Worker::buffered(1);
        let s = app.session.as_mut().expect("session");
        let first = s.profile.prepare_key("a").expect("first");
        let second = s.profile.prepare_key("a").expect("second");
        let third = s.profile.prepare_key("a").expect("third");
        s.clean_retired(&worker);
        assert!(matches!(queue.try_recv(), Ok(Task::Delete(item)) if item == first));
        s.on_vault(
            Answer::Delete(first.clone(), Err(VaultError::AccessDenied)),
            Duration::ZERO,
            &worker,
        );
        let Task::Delete(next) = queue.try_recv().expect("schedule remaining retirement") else {
            unreachable!()
        };
        assert_ne!(next, first);
        s.on_vault(Answer::Delete(next, Ok(())), Duration::ZERO, &worker);
        let Task::Delete(last) = queue.try_recv().expect("schedule third retirement") else {
            unreachable!()
        };
        assert!(last == third || last == second);
        s.on_vault(Answer::Delete(last, Ok(())), Duration::ZERO, &worker);
        assert!(queue.try_recv().is_err());
        assert_eq!(s.profile.retired(), std::slice::from_ref(&first));
    });
}

#[test]
fn a_late_successful_write_never_activates_in_a_different_profile() {
    fixture(|app| {
        let (worker, queue) = Worker::buffered(2);
        let s = app.session.as_mut().expect("session");
        let token = ask(s, &app.ui, false);
        s.submit_secret(token, 1, fresh(), &worker)
            .expect("save request");
        let Task::Write(id, reference, _) = queue.try_recv().expect("save issued") else {
            unreachable!()
        };
        let other = app.root.join("other");
        std::fs::create_dir(&other).expect("other directory");
        std::fs::write(other.join("basic.ini"), "[General]\nName=Other\n").expect("basic.ini");
        let mut next = Session::open(&app.root, &other, 2, Media::new(vec![])).expect("profile");
        next.on_vault(
            Answer::Write(id, reference, Ok(())),
            Duration::ZERO,
            &worker,
        );
        assert!(next.profile.reference("a").is_none());
        assert!(next.profile.retired().is_empty());
        assert!(next.secrets.is_empty());
    });
}

#[test]
fn a_failed_rotation_never_deletes_the_previously_verified_key() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let old = persisted(s);
        let (full, _queue) = Worker::buffered(0);
        let token = ask(s, &app.ui, false);
        assert!(s.submit_secret(token, 1, fresh(), &full).is_err());
        assert_eq!(s.profile.reference("a"), Some(&old));
        assert!(s.profile.retired().is_empty());
        assert!(s.writing.is_empty());

        let (worker, queue) = Worker::buffered(1);
        let token = ask(s, &app.ui, false);
        s.submit_secret(token, 1, fresh(), &worker)
            .expect("request");
        let Task::Write(id, pending, _) = queue.try_recv().expect("save") else {
            unreachable!()
        };
        // A delayed response for a previous candidate cannot supersede the current write.
        s.on_vault(
            Answer::Write(id.clone(), old.clone(), Ok(())),
            Duration::ZERO,
            &worker,
        );
        assert_eq!(s.writing.get("a"), Some(&pending));
        assert!(queue.try_recv().is_err());
        let snapshot = serde_json::to_string(&s.snapshot()).expect("settings snapshot");
        for record in [&old, &pending] {
            assert!(!snapshot.contains(record.reference()));
            assert!(!snapshot.contains(record.binding()));
        }
        s.on_vault(
            Answer::Write(id, pending.clone(), Err(VaultError::AccessDenied)),
            Duration::ZERO,
            &worker,
        );
        assert!(matches!(queue.try_recv(), Ok(Task::Delete(candidate)) if candidate == pending));
        s.on_vault(
            Answer::Delete(pending, Err(VaultError::NotFound)),
            Duration::ZERO,
            &worker,
        );
        assert_eq!(s.profile.reference("a"), Some(&old));
        assert!(s.profile.retired().is_empty());
        assert!(s.writing.is_empty());
        assert!(queue.try_recv().is_err());
    });
}

#[test]
fn stop_invalidates_a_pending_keychain_read() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let old = attempt(s);
        let target = s.target("a").expect("destination").clone();
        s.attempts.insert(old.clone(), Box::new(target));
        app.receive(Input::StopAll);
        app.receive(Input::Vault(Answer::Read(old, Ok(fresh()))));
        let s = app.session.as_ref().expect("session");
        assert!(s.attempts.is_empty());
        assert!(s.secrets.is_empty());
        assert!(!s.group.busy("a"));
    });
}

fn verify_linked_stop(event: Input) {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let mut config = s.profile.config().clone();
        let mut linked = config.targets.first().expect("target").clone();
        linked.id = "linked".to_owned();
        linked.name = "Linked".to_owned();
        linked.control = Control::Linked;
        linked.auto_start = false;
        config.targets.push(linked);
        s.profile.save(config).expect("add linked target");
        s.group.update(s.profile.config().clone()).expect("group");
        let mut live = Main::default();
        live.stamp.live = true;
        app.receive(Input::Main(live));
        let s = app.session.as_mut().expect("session");
        let (worker, _queue) = Worker::buffered(2);
        for id in ["linked", "a"] {
            s.prompt(id, false, &app.ui).expect("prompt");
            let token = s.prompt.as_ref().expect("pending").token;
            s.submit_secret(token, 2, fresh(), &worker)
                .expect("session-only");
            assert!(s.secrets.contains_key(id));
        }
        s.prompt("linked", false, &app.ui)
            .expect("prompt before stop");
        app.receive(event);
        let s = app.session.as_ref().expect("session");
        assert!(s.needs_key("linked"));
        assert!(!s.needs_key("a"));
        assert!(s.prompt.is_none());
    });
}

#[test]
fn explicit_main_stop_releases_even_an_unused_linked_key() {
    verify_linked_stop(Input::EndMain);
}

#[test]
fn observed_main_stop_also_releases_linked_keys_and_cancels_input() {
    verify_linked_stop(Input::Main(Main::default()));
}

#[test]
fn a_delayed_main_stream_also_disarms_linked_credentials() {
    let mut delayed = Main::default();
    delayed.stamp.live = true;
    delayed.stamp.delayed = true;
    verify_linked_stop(Input::Main(delayed));
}

#[test]
fn an_unowned_reference_is_never_scheduled_for_deletion() {
    fixture(|app| {
        let (worker, queue) = Worker::buffered(2);
        let s = app.session.as_mut().expect("session");
        let old = persisted(s);
        for error in [
            VaultError::AlreadyExists,
            VaultError::VerificationFailed,
            VaultError::InvalidInput,
            VaultError::InvalidReference,
            VaultError::TooLarge,
        ] {
            let token = ask(s, &app.ui, false);
            s.submit_secret(token, 1, fresh(), &worker).expect("queued");
            let Task::Write(id, candidate, _) = queue.try_recv().expect("write request") else {
                unreachable!()
            };
            s.on_vault(
                Answer::Write(id, candidate, Err(error)),
                Duration::ZERO,
                &worker,
            );
            assert!(queue.try_recv().is_err(), "queued a delete after {error:?}");
            assert_eq!(s.profile.reference("a"), Some(&old));
            assert!(s.profile.retired().is_empty());
        }
    });
}
