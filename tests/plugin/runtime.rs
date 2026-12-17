#![allow(clippy::expect_used)]
use super::*;

fn fixture(run: impl FnOnce(&mut App)) {
    let root = std::env::temp_dir().join(format!(
        "oms-session-{:016x}",
        getrandom::u64().expect("rng")
    ));
    std::fs::create_dir(&root).expect("isolated");
    let root = std::mem::DropGuard::new(root, |d: PathBuf| {
        let _ = std::fs::remove_dir_all(d);
    });
    std::fs::create_dir(root.join("profile")).expect("isolated OBS profile");
    std::fs::write(root.join("profile/basic.ini"), "[General]\nName=Fixture\n").expect("basic.ini");
    let (worker, _tasks) = Worker::buffered(32);
    let mut session =
        Session::open(&root, &root.join("profile"), 1, Media::new(vec![])).expect("profile");
    let mut config = Config::default();
    config.targets.push(Target {
        id: "a".into(),
        name: "Channel".into(),
        endpoint: "rtmps://example.invalid/live".into(),
        ..Default::default()
    });
    session.profile.save(config).expect("save");
    session
        .group
        .update(session.profile.config().clone())
        .expect("activate");
    let mut app = App::new(
        root.to_path_buf(),
        root.join("absent"),
        worker,
        Frontend::default(),
    );
    app.session = Some(session);
    run(&mut app);
}
fn fresh() -> Secret {
    Secret {
        key: "fixture".to_string().into(),
        password: Default::default(),
    }
}

fn attempt(s: &mut Session) -> Ticket {
    let _ = s.group.start("a", Duration::ZERO);
    s.group.ticket("a").expect("ticket").clone()
}

#[test]
fn a_new_session_key_survives_idle_ticks_after_an_error() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let t = attempt(s);
        s.fail(
            &t,
            Failure::InvalidStream,
            "error",
            Duration::ZERO,
            &app.worker,
        );
        assert_eq!(
            s.group.state("a"),
            Some(State::Failed(Failure::InvalidStream))
        );
        s.prompt("a", false, &app.ui).expect("prompt");
        let token = s.prompt.as_ref().expect("dialog").token;
        s.submit_secret(token, 2, fresh(), &app.worker)
            .expect("session answer");
        s.pump(Duration::from_secs(1), &app.worker);
        assert!(!s.needs_key("a"));
    });
}

#[test]
fn stop_during_retry_revokes_authorization_without_a_second_drained_event() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let t = attempt(s);
        s.secrets.insert("a".into(), fresh());
        s.fail(
            &t,
            Failure::Disconnected,
            "offline",
            Duration::ZERO,
            &app.worker,
        );
        assert!(s.secrets.contains_key("a"));
        let approval = s.approval();
        app.receive(Input::Individual {
            approval,
            id: "a".into(),
            start: false,
        });
        let s = app.session.as_ref().expect("session");
        assert_eq!(s.group.state("a"), Some(State::Idle));
        assert!(s.needs_key("a"));
    });
}

#[test]
fn rejected_batch_start_cannot_rearm_a_stopping_destination() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let t = attempt(s);
        s.secrets.insert("a".into(), fresh());
        s.group.stop("a", Duration::ZERO);
        assert!(s.start(&["a".into()], Duration::ZERO, &app.worker).is_err());
        assert!(
            s.group
                .report(&t, Report::Drained, Duration::ZERO)
                .is_empty()
        );
    });
}

#[test]
fn only_a_bound_session_secret_survives_a_cosmetic_edit() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        s.secrets.insert("a".into(), fresh());
        let mut config = s.profile.config().clone();
        config.targets.first_mut().expect("one").name = "Updated".into();
        s.command(
            Command {
                epoch: 1,
                serial: s.group.serial(),
                revision: config.revision,
                id: 1,
                request: Request::Save(config),
            },
            Duration::ZERO,
            &app.worker,
            &app.ui,
        )
        .expect("save");
        assert!(!s.needs_key("a"));
        let mut config = s.profile.config().clone();
        config.targets.first_mut().expect("one").endpoint = "rtmps://other.invalid/live".into();
        s.command(
            Command {
                epoch: 1,
                serial: s.group.serial(),
                revision: config.revision,
                id: 2,
                request: Request::Save(config),
            },
            Duration::ZERO,
            &app.worker,
            &app.ui,
        )
        .expect("save");
        assert!(s.needs_key("a"));
    })
}

#[test]
fn stale_credential_prompt_and_start_requests_do_not_bypass_stop_all() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        let old = s.approval();
        s.prompt("a", false, &app.ui).expect("prompt");
        let token = s.prompt.as_ref().expect("active").token;
        app.receive(Input::StopAll);
        app.receive(Input::Prompt(token, 2, fresh()));
        let s = app.session.as_mut().expect("session");
        assert!(s.needs_key("a"));
        assert!(
            s.command(
                Command {
                    epoch: old.epoch,
                    serial: old.serial,
                    revision: old.revision,
                    id: 3,
                    request: Request::Start(vec!["a".into()])
                },
                Duration::ZERO,
                &app.worker,
                &app.ui
            )
            .is_err()
        );
        assert_eq!(s.group.state("a"), Some(State::Idle));
    });
}

#[test]
fn admission_reserves_live_recipe_even_after_pending_bitrate_edits() {
    fixture(|app| {
        let s = app.session.as_mut().expect("session");
        s.media.encoders = vec![Encoder::Nvenc];
        let ticket = attempt(s);
        s.group.report(&ticket, Report::Started, Duration::ZERO);

        // The first destination is still running at 6,160 kbps. Its edit only applies next time.
        let mut config = s.profile.config().clone();
        let mut linked = config.targets.first().expect("existing").clone();
        config
            .targets
            .first_mut()
            .expect("existing")
            .encoding
            .video_kbps = 1000;
        linked.id = "b".into();
        linked.name = "Second".into();
        linked.control = Control::Linked;
        linked.auto_start = true;
        config.targets.push(linked);
        config.limits = Some(obs_multistream_destinations::OutputLimits {
            max_kbps: 12_319,
            max_video_sessions: 1,
        });
        s.profile.save(config).expect("save");
        s.group.update(s.profile.config().clone()).expect("group");

        // A linked automatic start must be checked before looking up any credentials.
        let effects = s.group.main_started(false, Duration::ZERO);
        s.apply(effects, Duration::ZERO, &app.worker);
        assert_eq!(s.group.state("a"), Some(State::Live));
        assert!(s.group.pending("a"));
        assert_eq!(s.reasons.get("b"), Some(&tr("plugin.budget_rate")));
        assert!(s.attempts.is_empty());
        assert!(s.group.tick(Duration::from_secs(65)).is_empty());
    });
}

#[path = "credential_lifecycle.rs"]
mod credential_lifecycle;

fn saved_gpu(session: &mut Session) {
    let mut config = session.profile.config().clone();
    let target = config.targets.first_mut().expect("fixture");
    target.encoding.encoder = Encoder::Nvenc;
    target.encoding.device = Some(format!("nv-{}", "8".repeat(64)));
    session.profile.save(config).expect("local GPU pin");
    session
        .group
        .update(session.profile.config().clone())
        .expect("group");
    session.secrets.insert("a".into(), fresh());
}

#[test]
fn missing_gpu_prevents_credential_handoff_and_cannot_fall_back_to_auto() {
    fixture(|app| {
        let session = app.session.as_mut().expect("session");
        saved_gpu(session);
        let actions = session.group.start("a", Duration::ZERO);
        session.apply(actions, Duration::ZERO, &app.worker);
        assert_eq!(session.group.state("a"), Some(State::Starting));
        assert!(session.snapshot().probing);
        for _ in 0..100 {
            session.pump(Duration::from_secs(1), &app.worker);
            if !session.snapshot().probing {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            session.group.state("a"),
            Some(State::Failed(Failure::Encoder))
        );
        assert!(session.snapshot().devices.is_empty());
        assert!(session.attempts.is_empty());
        assert!(!session.media.busy());
        assert!(session.group.tick(Duration::from_secs(40)).is_empty());
    });
}

#[test]
fn stop_while_probing_clears_the_request_before_any_keychain_lookup() {
    fixture(|app| {
        let session = app.session.as_mut().expect("session");
        saved_gpu(session);
        let actions = session.group.start("a", Duration::ZERO);
        session.apply(actions, Duration::ZERO, &app.worker);
        assert!(session.snapshot().probing);
        app.receive(Input::StopAll);
        let session = app.session.as_mut().expect("session");
        for _ in 0..100 {
            session.pump(Duration::from_secs(1), &app.worker);
            if !session.snapshot().probing {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!session.snapshot().probing);
        assert_eq!(session.group.state("a"), Some(State::Idle));
        assert!(session.attempts.is_empty() && session.secrets.is_empty());
        assert!(!session.media.busy());
    });
}

#[test]
fn a_session_key_start_hint_belongs_only_to_the_idle_destination() {
    fixture(|app| {
        let session = app.session.as_mut().expect("session");
        session.prompt("a", false, &app.ui).expect("prompt");
        let token = session.prompt.as_ref().expect("dialog").token;
        app.receive(Input::Prompt(token, 2, fresh()));
        let session = app.session.as_mut().expect("active session");
        let hint = tr("plugin.session_only_press_start");
        assert_ne!(
            session.notice, hint,
            "a global start hint survives the start request"
        );
        assert_eq!(
            session.snapshot().rows.first().expect("idle target").detail,
            hint
        );
        let ticket = attempt(session);
        assert_ne!(
            session.snapshot().rows.first().expect("starting").detail,
            hint
        );
        let _ = session
            .group
            .report(&ticket, Report::Started, Duration::ZERO);
        assert_eq!(session.group.state("a"), Some(State::Live));
        assert_ne!(
            session.snapshot().rows.first().expect("live target").detail,
            hint
        );
        assert!(session.notice.is_empty());
    });
}
