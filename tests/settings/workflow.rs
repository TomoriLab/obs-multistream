#![allow(clippy::expect_used)]
use obs_multistream_destinations::{
    Config, Control, Encoder, Encoding, Preset, Protocol, Target,
    wire::{Message, Request, Row, Snapshot},
};
use obs_multistream_settings::{editor::Editor, workflow::FieldKey};

fn editor() -> Editor {
    let template = Preset {
        id: "base".into(),
        name: "공통".into(),
        encoding: Encoding::default(),
    };
    let a = Target {
        id: "a".into(),
        name: "방송국".into(),
        endpoint: "rtmp://media.example.net/live".into(),
        protocol: Protocol::Rtmp,
        allow_plaintext: true,
        control: Control::Linked,
        auto_start: true,
        preset_id: Some(template.id.clone()),
        ..Default::default()
    };
    let b = Target {
        id: "b".into(),
        name: "YouTube".into(),
        endpoint: "rtmps://stream.example.net/app".into(),
        protocol: Protocol::Rtmps,
        allow_plaintext: false,
        ..a.clone()
    };
    Editor::new(Snapshot {
        epoch: 1,
        serial: 5,
        config: Config {
            targets: vec![a, b],
            presets: vec![template],
            ..Default::default()
        },
        rows: ["a", "b"]
            .map(|id| Row {
                id: id.into(),
                state: "idle".into(),
                detail: String::new(),
                kbps: None,
                drops: None,
                has_key: true,
                pending: false,
                running_encoding: None,
            })
            .into(),
        main_live: true,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: vec![Encoder::Nvenc],
    })
}

#[test]
fn copying_never_inherits_auto_start_or_plaintext_approval() {
    let mut e = editor();
    e.duplicate("c".into()).expect("copy a");
    let new = e.current().expect("selection after copy");
    assert_eq!(new.id, "c");
    assert_ne!(new.name, "방송국");
    assert!(!new.auto_start && !new.allow_plaintext);
    assert!(e.issue(Request::Credential("c".into())).is_err());
    assert!(e.issue(Request::Save(e.draft.clone())).is_err());
    e.revert();
    assert_eq!(e.current().expect("fall back to first target").id, "a");
}

#[test]
fn preset_detach_keeps_effective_settings_and_does_not_mutate_siblings() {
    let mut e = editor();
    e.draft
        .presets
        .first_mut()
        .expect("base")
        .encoding
        .video_kbps = 4500;
    e.detach().expect("preset exists");
    let a = e.current_mut().expect("selected");
    assert_eq!(a.encoding.video_kbps, 4500);
    assert!(a.preset_id.is_none());
    a.encoding.track = 2;
    assert_eq!(
        e.draft
            .effective(e.draft.targets.last().expect("sibling"))
            .expect("valid")
            .track,
        1
    );
    assert!(e.remove_preset("base").is_err());
    e.selected = Some("b".into());
    e.detach().expect("detach b");
    e.remove_preset("base").expect("no references");
    assert!(e.draft.presets.is_empty());
}

#[test]
fn add_delete_and_preset_form_rules() {
    let mut e = editor();
    e.add("new".into()).expect("new id");
    let added = e.current().expect("new selection");
    assert!(!added.auto_start);
    assert_eq!(added.protocol, Protocol::Rtmps);
    e.create_preset("fresh".into(), "FHD".into())
        .expect("new preset");
    assert_eq!(
        e.current().expect("new").preset_id.as_deref(),
        Some("fresh")
    );
    e.checked.insert("new".into());
    e.delete().expect("delete local draft");
    assert!(!e.checked.contains("new"));
    e.selected = Some("a".into());
    e.snapshot.rows.first_mut().expect("a").state = "live".into();
    assert!(e.delete().is_err());
}

#[test]
fn emergency_stop_invalidates_click_confirmation_even_for_same_checked_targets() {
    let mut e = editor();
    e.checked.extend(["a".to_owned(), "b".to_owned()]);
    let ticket = e.start_ticket().expect("2 ready");
    let expected = ticket.ids.clone();
    let mut snapshot = e.snapshot.clone();
    snapshot.serial += 1;
    e.receive(Message::Status(snapshot));
    assert!(e.confirm(ticket).is_err());
    assert!(!e.pending());
    e.checked.extend(expected.clone());
    let new = e.start_ticket().expect("fresh confirmation");
    let command = e.confirm(new).expect("valid");
    assert!(matches!(command.request,Request::Start(ids) if ids==expected));
}

#[test]
fn preflight_counts_shared_routes_once_but_upload_per_destination() {
    let mut e = editor();
    e.snapshot.rows.first_mut().expect("a").state = "live".into();
    e.checked.insert("b".into());
    let forecast = e.forecast();
    assert_eq!(
        (
            forecast.current.video,
            forecast.current.audio,
            forecast.current.kbps
        ),
        (1, 1, 6160)
    );
    assert_eq!(
        (
            forecast.combined.video,
            forecast.combined.audio,
            forecast.combined.kbps
        ),
        (1, 1, 12320)
    );
    assert_eq!(forecast.unknown, 0);
    e.snapshot.rows.first_mut().expect("a").pending = true;
    assert_eq!(e.forecast().unknown, 1);
}

#[test]
fn endpoint_edits_and_protocol_changes_require_fresh_consent() {
    let mut e = editor();
    e.change_field(FieldKey::Endpoint, "rtmp://new.example.com/live")
        .expect("public URL");
    assert!(!e.current().expect("a").allow_plaintext);
    e.change_protocol(Protocol::Srt).expect("switch");
    let t = e.current().expect("a");
    assert!(t.endpoint.is_empty() && !t.allow_plaintext && t.srt_encrypted);
}

#[test]
fn malformed_numeric_fields_cannot_modify_or_detach_a_preset() {
    let mut e = editor();
    for bad in ["", "123x", "-1", "4294967296"] {
        assert!(e.change_field(FieldKey::Video, bad).is_err());
    }
    assert!(!e.dirty());
    e.change_field(FieldKey::Video, "5400").expect("set");
    assert!(e.current().expect("a").preset_id.is_none());
    assert_eq!(e.effective().expect("active").video_kbps, 5400);
    assert_eq!(
        e.draft.presets.first().expect("base").encoding.video_kbps,
        6000
    );
}

#[test]
fn active_targets_reject_address_edits_and_linked_only_encoder_reuse_in_independent_mode() {
    let mut e = editor();
    e.snapshot.rows.first_mut().expect("a").state = "live".into();
    assert!(
        e.change_field(FieldKey::Endpoint, "rtmp://new.example.com/live")
            .is_err()
    );
    assert!(e.change_protocol(Protocol::Srt).is_err());
    assert_eq!(e.current().expect("a").protocol, Protocol::Rtmp);
    e.snapshot.rows.first_mut().expect("a").state = "idle".into();
    e.set_backend(Encoder::Main).expect("linked");
    e.set_control(Control::Independent).expect("switch");
    assert_eq!(e.current().expect("a").encoding.encoder, Encoder::Auto);
    assert!(!e.current().expect("a").auto_start);
    assert!(e.set_backend(Encoder::Main).is_err());
}

#[test]
fn an_unfinished_odd_dimension_can_be_completed() {
    let mut e = editor();
    e.change_field(FieldKey::Width, "1").expect("first digit");
    assert!(e.draft.validate().is_err());
    e.change_field(FieldKey::Width, "1920")
        .expect("finish dimension");
    e.draft.validate().expect("valid width restored");
}

#[test]
fn live_chzzk_rejects_direct_and_inherited_encoding_changes() {
    let mut e = editor();
    e.snapshot.config.targets.first_mut().expect("a").platform =
        obs_multistream_destinations::Platform::Chzzk;
    e.snapshot.rows.first_mut().expect("a").state = "live".into();
    e.revert();
    e.draft
        .presets
        .first_mut()
        .expect("base")
        .encoding
        .video_kbps = 4500;
    assert!(e.issue(Request::Save(e.draft.clone())).is_err());
    e.revert();
    e.change_field(FieldKey::Video, "4500").expect("detach");
    assert!(e.issue(Request::Save(e.draft.clone())).is_err());
}

#[test]
fn orphaned_committed_target_not_assumed_safe_to_delete() {
    let mut e = editor();
    e.snapshot.rows.clear();
    e.draft.targets.clear();
    assert!(e.issue(Request::Save(e.draft.clone())).is_err());
}
#[test]
fn mixed_protocol_batch_counts_shared_encoders_and_defers_missing_secret() {
    let mut e = editor();
    let mut snapshot = e.snapshot.clone();
    snapshot.config.revision += 1;
    snapshot.config.targets.push(Target {
        id: "relay".into(),
        name: "중계 센터".into(),
        protocol: Protocol::Srt,
        endpoint: "srt://relay.example.net:9000".into(),
        encoding: Encoding {
            width: 1280,
            height: 720,
            video_kbps: 3000,
            track: 2,
            ..Default::default()
        },
        ..Default::default()
    });
    snapshot.rows.push(Row {
        id: "relay".into(),
        state: "idle".into(),
        detail: String::new(),
        kbps: None,
        drops: None,
        has_key: false,
        pending: false,
        running_encoding: None,
    });
    e.receive(Message::Status(snapshot.clone()));
    e.checked.extend(["a", "b", "relay"].map(str::to_string));
    assert_eq!(e.plan().eligible.len(), 2);
    let reduced = e.forecast();
    assert_eq!(
        (
            reduced.combined.video,
            reduced.combined.audio,
            reduced.combined.kbps
        ),
        (1, 1, 12320)
    );
    let ticket = e.start_ticket().expect("valid initial ticket");
    snapshot.rows.last_mut().expect("relay").has_key = true;
    e.receive(Message::Status(snapshot));
    assert!(e.confirm(ticket).is_err());
    let full = e.forecast();
    assert_eq!(
        (full.combined.video, full.combined.audio, full.combined.kbps),
        (2, 2, 15480)
    );
}
#[test]
fn live_display_name_update_keeps_the_existing_stream_binding() {
    let mut e = editor();
    e.snapshot.rows.first_mut().expect("a").state = "live".into();
    let binding = e.current().expect("selected").binding();
    e.change_field(FieldKey::Name, "본 방송").expect("rename");
    assert_eq!(e.current().expect("selected").binding(), binding);
    assert!(e.issue(Request::Save(e.draft.clone())).is_ok());
}

#[test]
fn committed_limits_gate_the_checked_batch_without_changing_live_targets() {
    let mut e = editor();
    e.snapshot.config.limits = Some(obs_multistream_destinations::OutputLimits {
        max_kbps: 12_319,
        max_video_sessions: 1,
    });
    e.revert();
    e.checked.extend(["a".into(), "b".into()]);
    let plan = e.plan();
    assert_eq!(plan.eligible, ["a"]);
    assert_eq!(plan.excluded.first().expect("held").0, "b");
    let mut state = e.snapshot.clone();
    state.rows.first_mut().expect("first").state = "live".into();
    state.config.revision += 1;
    state.config.limits.as_mut().expect("limits").max_kbps += 1;
    e.receive(Message::Status(state));
    assert_eq!(e.plan().eligible, ["b"]);
    assert_eq!(e.forecast().combined.video, 1);
}

#[test]
fn a_reply_with_different_limits_cannot_acknowledge_a_save() {
    let mut e = editor();
    e.draft.limits = Some(obs_multistream_destinations::OutputLimits {
        max_kbps: 20_000,
        max_video_sessions: 2,
    });
    let command = e.issue(Request::Save(e.draft.clone())).expect("save");
    let mut message = e.snapshot.clone();
    message.config.revision += 1;
    e.receive(Message::Reply {
        id: command.id,
        ok: true,
        detail: "saved".into(),
    });
    e.receive(Message::Status(message));
    assert!(e.dirty());
    assert!(e.draft.limits.is_some());
}

#[test]
fn preflight_uses_the_running_encoding_and_verified_main_bitrate() {
    let mut e = editor();
    let first = e.snapshot.rows.first_mut().expect("first");
    first.pending = true;
    first.state = "retry".into();
    first.running_encoding = Some(Encoding {
        video_kbps: 8_000,
        ..Default::default()
    });
    e.snapshot.config.limits = Some(obs_multistream_destinations::OutputLimits {
        max_kbps: 14_319,
        max_video_sessions: 2,
    });
    e.revert();
    e.checked.insert("b".into());
    assert!(e.plan().eligible.is_empty());
    assert_eq!(e.forecast().current.kbps, 8160);
    let b = e.snapshot.config.targets.last_mut().expect("b");
    b.preset_id = None;
    b.encoding.encoder = Encoder::Main;
    e.revert();
    assert!(e.plan().eligible.is_empty());
    e.snapshot.main_kbps = Some(6_159);
    assert_eq!(e.plan().eligible, ["b"]);
    let projected = e.forecast();
    assert_eq!(projected.unknown, 0);
    assert_eq!(
        (projected.combined.kbps, projected.combined.video),
        (14_319, 1)
    );
}
#[test]
fn refresh_before_applying_a_recommendation_even_when_the_new_source_can_match() {
    use obs_multistream_destinations::{Platform, wire::ProgramFormat};
    use obs_multistream_settings::recommend::{Budget, Plan, Recommendation, Selection};

    let mut app = editor();
    let source = ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 60,
        fps_den: 1,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    };
    app.current_mut().expect("selected").platform = Platform::YouTube;
    app.snapshot.program = Some(source);
    let budget = Budget::parse("40", "6.16", "2");
    let shared = Selection::Dual(Plan::Shared1080);
    let single = Selection::Single(1080, 30);
    let original = app.draft.clone();
    let ticket = Recommendation::capture(&app, budget).expect("valid source");
    assert_eq!(
        ticket
            .resolve(&app, budget, single)
            .expect("30 from 60")
            .fps_divisor,
        2
    );
    assert!(ticket.resolve(&app, budget, shared).is_some());
    assert!(ticket.resolve(&app, None, shared).is_none());
    assert!(
        ticket
            .resolve(&app, Budget::parse("40", "6.16", "1"), shared)
            .is_none()
    );
    app.snapshot.program = Some(ProgramFormat {
        fps_num: 30,
        ..source
    });
    assert!(ticket.resolve(&app, budget, single).is_none());
    assert!(ticket.resolve(&app, budget, shared).is_none());
    let next = Recommendation::capture(&app, budget).expect("fresh preview");
    assert_eq!(
        next.resolve(&app, budget, single)
            .expect("30 from 30")
            .fps_divisor,
        1
    );
    assert!(next.resolve(&app, budget, shared).is_none());
    assert_eq!(app.draft, original);
    app.snapshot.program = Some(source);
    app.selected = Some("b".into());
    app.current_mut().expect("selected").platform = Platform::YouTube;
    assert!(ticket.resolve(&app, budget, single).is_none());
    app.selected = Some("a".into());
    app.snapshot.serial += 1;
    assert!(ticket.resolve(&app, budget, single).is_none());
    assert!(!app.pending());
}

#[test]
fn unsupported_sources_and_live_chzzk_are_locked_without_losing_manual_controls() {
    use obs_multistream_destinations::{Platform, wire::ProgramFormat};
    use obs_multistream_settings::recommend::{Block, Budget, Plan, Recommendation, Selection};

    let mut app = editor();
    let source = ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 60_000,
        fps_den: 1_001,
        sample_rate: 44_100,
        channels: 2,
        hdr: false,
    };
    app.current_mut().expect("selected").platform = Platform::Chzzk;
    for (program, reason) in [
        (None, Block::Unknown),
        (
            Some(ProgramFormat {
                hdr: true,
                ..source
            }),
            Block::Hdr,
        ),
        (
            Some(ProgramFormat {
                channels: 6,
                ..source
            }),
            Block::Audio,
        ),
        (
            Some(ProgramFormat {
                fps_num: 50,
                fps_den: 1,
                ..source
            }),
            Block::Rate,
        ),
        (
            Some(ProgramFormat {
                fps_num: 0,
                ..source
            }),
            Block::Unknown,
        ),
    ] {
        app.snapshot.program = program;
        assert_eq!(Recommendation::capture(&app, None).err(), Some(reason));
        assert!(app.editing_encoding().is_ok());
    }
    app.snapshot.program = Some(source);
    let budget = Budget::parse("30", "6.16", "1");
    let ticket = Recommendation::capture(&app, budget).expect("CHZZK");
    assert!(
        ticket
            .resolve(&app, budget, Selection::Dual(Plan::Native1080))
            .is_none()
    );
    assert!(
        ticket
            .resolve(&app, budget, Selection::Dual(Plan::Lower720))
            .is_none()
    );
    assert!(
        ticket
            .resolve(&app, budget, Selection::Dual(Plan::Shared1080))
            .is_some()
    );
    app.snapshot.rows.first_mut().expect("row").state = "live".into();
    assert_eq!(
        Recommendation::capture(&app, None).err(),
        Some(Block::Active)
    );
    assert!(
        ticket
            .resolve(&app, budget, Selection::Dual(Plan::Shared1080))
            .is_none()
    );
    assert!(!app.pending());
    assert!(Budget::parse("40", "0", "33").is_none());
}

#[test]
fn a_gpu_is_selected_by_name_but_saved_by_identity_and_rechecked_for_start() {
    use obs_multistream_destinations::wire::HardwareDevice;
    let mut e = editor();
    let nv = HardwareDevice {
        encoder: Encoder::Nvenc,
        id: format!("nv-{}", "d".repeat(64)),
        name: "NVIDIA GeForce RTX 5080".into(),
    };
    let va = HardwareDevice {
        encoder: Encoder::Vaapi,
        id: format!("va-{}", "a".repeat(64)),
        name: "Intel Graphics".into(),
    };
    e.snapshot.encoders.push(Encoder::Vaapi);
    e.snapshot.devices = vec![nv.clone(), va.clone()];
    assert_eq!(e.device_choices(), [nv.clone(), va.clone()]);
    e.select_device(Some(&nv)).expect("auto to named GPU");
    assert_eq!(e.device_choices(), std::slice::from_ref(&nv));
    assert_eq!(
        e.effective().expect("settings").device.as_deref(),
        Some(nv.id.as_str())
    );
    assert!(e.select_device(Some(&va)).is_err());
    let old = e.draft.clone();
    e.snapshot.devices.clear();
    assert!(e.select_device(Some(&nv)).is_err());
    assert_eq!(e.draft, old);
    e.snapshot.config = e.draft.clone();
    e.checked.insert("a".into());
    assert!(e.plan().eligible.is_empty());
    e.snapshot.devices.push(nv);
    assert_eq!(e.plan().eligible, ["a"]);
    e.select_device(None).expect("restore automatic");
    let value = e.effective().expect("auto device");
    assert_eq!((value.encoder, value.device), (Encoder::Nvenc, None));
    assert!(e.issue(Request::RefreshDevices).is_ok());
}

#[test]
fn missing_and_unverified_legacy_adapters_are_never_remapped_by_position() {
    let mut e = editor();
    let mut hardware = e.effective().expect("preset");
    hardware.encoder = Encoder::Nvenc;
    hardware.device = Some("0".into());
    e.assign(hardware).expect("old selection");
    e.snapshot.config = e.draft.clone();
    e.checked.insert("a".into());
    assert!(e.plan().eligible.is_empty());
    e.select_device(None).expect("explicit reset");
    assert!(e.effective().expect("changed").device.is_none());
}

#[test]
fn cime_tuning_can_be_changed_without_retargeting_the_profile() {
    use obs_multistream_destinations::NvencTuning;
    let mut state = editor();
    let before = state.snapshot.config.clone();
    assert!(state.set_nvenc_tuning(NvencTuning::P6).is_err());
    state.set_backend(Encoder::Nvenc).expect("NVENC");
    state.set_nvenc_tuning(NvencTuning::P6).expect("P6");
    assert_eq!(
        state.effective().expect("selected").nvenc_tuning,
        NvencTuning::P6
    );
    state.set_backend(Encoder::Qsv).expect("QSV");
    assert_eq!(
        state.effective().expect("restored").nvenc_tuning,
        NvencTuning::Standard
    );
    assert_eq!(state.snapshot.config, before);
}

#[test]
fn cime_preview_never_becomes_a_youtube_pair_and_expires_when_hardware_disappears() {
    use obs_multistream_destinations::wire::ProgramFormat;
    use obs_multistream_settings::recommend::{Budget, CimeMode, Plan, Recommendation, Selection};
    let mut e = editor();
    e.snapshot.program = Some(ProgramFormat {
        width: 3840,
        height: 2160,
        fps_num: 60,
        fps_den: 1,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    });
    e.current_mut().expect("selected").platform = obs_multistream_destinations::Platform::Cime;
    let budget = Budget::parse("50", "5", "2");
    let p = Recommendation::capture(&e, budget).expect("Cime capture");
    assert!(
        p.resolve(&e, budget, Selection::Dual(Plan::Native1080))
            .is_none()
    );
    assert!(p.resolve(&e, budget, Selection::Single(1080, 60)).is_none());
    let selected = Selection::Cime(CimeMode::UhdQuality);
    assert_eq!(
        p.resolve(&e, budget, selected).expect("UHD").video_kbps,
        32_000
    );
    assert!(
        p.resolve(&e, budget, Selection::Cime(CimeMode::UhdMax))
            .is_none()
    );
    e.snapshot.encoders.clear();
    assert!(p.resolve(&e, budget, selected).is_none());
}

#[test]
fn twitch_budget_counts_audio_and_refuses_stale_or_wrong_platform_selections() {
    use obs_multistream_destinations::{Platform, wire::ProgramFormat};
    use obs_multistream_settings::recommend::{
        Block, Budget, CimeMode, Plan, Recommendation, Selection,
    };
    let mut e = editor();
    let target = e.current_mut().expect("selected");
    target.platform = Platform::Twitch;
    target.endpoint = "rtmp://edge.example.net/app".into();
    let source = ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 50,
        fps_den: 1,
        sample_rate: 44_100,
        channels: 2,
        hdr: false,
    };
    e.snapshot.program = Some(source);
    let choice = Selection::Single(1080, 50);
    let budget = Budget::parse("8", "0.304", "1");
    let before = e.draft.clone();
    let ticket = Recommendation::capture(&e, budget).expect("50 Hz");
    assert_eq!(
        ticket.resolve(&e, budget, choice).expect("6096").video_kbps,
        6000
    );
    assert!(
        ticket
            .resolve(&e, budget, Selection::Dual(Plan::Native1080))
            .is_none()
    );
    assert!(
        ticket
            .resolve(&e, budget, Selection::Cime(CimeMode::Premium))
            .is_none()
    );
    for limited in [
        Budget::parse("8", "0.305", "1"),
        Budget::parse("9", "0", "0"),
    ] {
        let t = Recommendation::capture(&e, limited).expect("budget preview");
        assert!(t.resolve(&e, limited, choice).is_none());
    }
    assert_eq!(e.draft, before);
    e.snapshot.encoders.clear();
    assert!(ticket.resolve(&e, budget, choice).is_none());
    e.snapshot.encoders.push(Encoder::Nvenc);
    e.snapshot.program = Some(ProgramFormat {
        fps_num: 100,
        ..source
    });
    assert!(ticket.resolve(&e, budget, choice).is_none());
    e.current_mut().expect("target").platform = Platform::YouTube;
    assert_eq!(Recommendation::capture(&e, budget), Err(Block::Rate));
    e.current_mut().expect("target").platform = Platform::Twitch;
    e.current_mut().expect("target").protocol = Protocol::Srt;
    assert_eq!(Recommendation::capture(&e, budget), Err(Block::Srt));
}

#[test]
fn every_single_stream_recommendation_checks_the_complete_media_budget_and_registered_hardware() {
    use obs_multistream_destinations::{Platform, wire::ProgramFormat};
    use obs_multistream_settings::recommend::{Budget, Recommendation, Selection};
    let mut app = editor();
    app.snapshot.program = Some(ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 60,
        fps_den: 1,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    });
    let pick = Selection::Single(1080, 60);
    for (platform, at_limit, one_short) in [
        (Platform::Chzzk, "11.808", "11.809"),
        (Platform::YouTube, "2.872", "2.873"),
        (Platform::Twitch, "13.904", "13.905"),
    ] {
        let target = app.current_mut().expect("selected destination");
        target.platform = platform;
        target.endpoint = "rtmp://relay.example.org/app".into();
        let original = app.draft.clone();
        for (reserved, sessions, allowed) in [
            (at_limit, "1", true),
            (one_short, "1", false),
            ("0", "0", false),
        ] {
            let budget = Budget::parse("25", reserved, sessions);
            let ticket = Recommendation::capture(&app, budget).expect("valid source");
            assert_eq!(
                ticket.resolve(&app, budget, pick).is_some(),
                allowed,
                "{platform:?} {reserved}"
            );
        }
        let ticket = Recommendation::capture(&app, None).expect("no budget supplied");
        assert!(ticket.resolve(&app, None, pick).is_some());
        app.snapshot.encoders.clear();
        assert!(Recommendation::capture(&app, None).is_err());
        assert!(ticket.resolve(&app, None, pick).is_none());
        app.snapshot.encoders.push(Encoder::Nvenc);
        assert_eq!(app.draft, original);
    }
}

#[test]
fn recommendation_diagnostics_do_not_include_unvalidated_draft_identifiers() {
    use obs_multistream_destinations::{Platform, wire::ProgramFormat};
    use obs_multistream_settings::recommend::Recommendation;
    let mut app = editor();
    app.snapshot.program = Some(ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 60,
        fps_den: 1,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    });
    let private = "draft-canary-900";
    let t = app.current_mut().expect("target");
    t.platform = Platform::YouTube;
    t.id = private.into();
    app.selected = Some(private.into());
    let ticket = Recommendation::capture(&app, None).expect("preview");
    assert!(!format!("{ticket:?}").contains(private));
}
