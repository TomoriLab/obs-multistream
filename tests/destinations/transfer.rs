#![allow(clippy::expect_used)]

use obs_multistream_destinations::{
    Config, Control, Encoder, Encoding, Platform, Preset, Protocol, Target, domain::transfer,
};
use serde_json::{Value, json};

fn fresh_ids(prefix: &'static str) -> impl FnMut() -> Option<String> {
    let mut seq = 0u32;
    move || {
        seq += 1;
        Some(format!("{prefix}-{seq}"))
    }
}

fn rtmps(id: &str, name: &str, endpoint: &str) -> Target {
    Target {
        id: id.into(),
        name: name.into(),
        endpoint: endpoint.into(),
        control: Control::Linked,
        platform: Platform::YouTube,
        ..Target::default()
    }
}

fn target_json(name: &str) -> Value {
    json!({
        "name": name, "protocol": "rtmps", "endpoint": "rtmps://studio.example.net/live",
        "platform": "custom", "control": "linked", "encoding": Encoding::default(),
        "preset_index": null, "retry_limit": 5, "srt_encrypted": true,
        "srt_latency_ms": 120, "srt_connect_timeout_ms": 3000
    })
}

fn payload(targets: Vec<Value>) -> Vec<u8> {
    json!({"format": "obs-multistream", "version": 1, "presets": [], "targets": targets})
        .to_string()
        .into_bytes()
}

#[test]
fn roundtrip_remaps_ids_presets_names_and_requires_plaintext_approval() {
    // 32 Korean chars occupy 96 UTF-8 bytes to exercise suffix truncation at MAX_NAME_BYTES.
    let long_name = "한".repeat(32);
    let source = Config {
        revision: 9,
        presets: vec![Preset {
            id: "p-src".into(),
            name: "Main".into(),
            encoding: Encoding {
                encoder: Encoder::Main,
                ..Encoding::default()
            },
        }],
        targets: vec![
            Target {
                auto_start: true,
                preset_id: Some("p-src".into()),
                retry_limit: 3,
                ..rtmps("t-rtmps", &long_name, "rtmps://studio.example.net/live")
            },
            Target {
                id: "t-srt".into(),
                name: "Plain SRT".into(),
                protocol: Protocol::Srt,
                endpoint: "srt://ingest.example.net:9000".into(),
                allow_plaintext: true,
                srt_encrypted: false,
                srt_latency_ms: 250,
                srt_connect_timeout_ms: 4000,
                ..Target::default()
            },
        ],
        ..Config::default()
    };

    let bytes = transfer::export(&source).expect("export valid config");
    let doc: Value = serde_json::from_slice(&bytes).expect("valid exported JSON");
    assert_eq!(
        doc.get("format").and_then(Value::as_str),
        Some("obs-multistream")
    );
    assert_eq!(doc.get("version").and_then(Value::as_u64), Some(1));
    assert!(doc.get("revision").is_none() && doc.get("schema_version").is_none());
    let presets = doc
        .get("presets")
        .and_then(Value::as_array)
        .expect("presets array");
    assert!(
        presets
            .first()
            .expect("exported preset")
            .get("id")
            .is_none()
    );
    let targets = doc
        .get("targets")
        .and_then(Value::as_array)
        .expect("targets array");
    let first = targets.first().expect("exported rtmps");
    assert_eq!(first.get("preset_index").and_then(Value::as_u64), Some(0));
    assert_eq!(
        targets.get(1).and_then(|t| t.get("preset_index")),
        Some(&Value::Null)
    );
    for key in ["id", "preset_id", "auto_start", "allow_plaintext"] {
        assert!(first.get(key).is_none());
    }

    let existing = Config {
        revision: 42,
        presets: vec![Preset {
            id: "p-keep".into(),
            name: "Main".into(),
            ..Preset::default()
        }],
        targets: vec![rtmps("t-keep", &long_name, "rtmps://keep.example.net/live")],
        ..Config::default()
    };
    let mut draft = transfer::import(&existing, &bytes, fresh_ids("imp")).expect("import draft");
    assert_eq!(draft.revision, 42);
    assert_eq!(draft.presets.first(), existing.presets.first());
    assert_eq!(draft.targets.first(), existing.targets.first());
    let imp_preset = draft.presets.get(1).expect("imported preset");
    assert_ne!(imp_preset.id, "p-src");
    assert_eq!(imp_preset.name, "Main (2)");
    let imp_rtmps = draft.targets.get(1).expect("imported rtmps");
    assert_ne!(imp_rtmps.id, "t-rtmps");
    assert_ne!(imp_rtmps.name, long_name);
    assert!(imp_rtmps.name.ends_with(" (2)") && imp_rtmps.name.len() <= 96);
    assert_eq!(imp_rtmps.preset_id.as_deref(), Some(imp_preset.id.as_str()));
    assert!(!imp_rtmps.auto_start && !imp_rtmps.allow_plaintext && imp_rtmps.retry_limit == 3);
    // Plaintext imports stay unapproved until the user explicitly opts in.
    assert!(draft.validate().is_err());
    let imp_srt = draft.targets.get_mut(2).expect("imported srt");
    assert!(!imp_srt.srt_encrypted && !imp_srt.allow_plaintext && imp_srt.srt_latency_ms == 250);
    imp_srt.allow_plaintext = true;
    draft.validate().expect("approved draft validates");
}

#[test]
fn rejects_injected_fields_and_hides_untrusted_input() {
    let existing = Config::default();
    let secret = "sk-secret-token-999";
    for (field, val) in [
        ("auto_start", json!(false)),
        ("allow_plaintext", json!(false)),
        ("stream_key", json!(secret)),
        ("credentials", Value::Null),
        ("id", json!("t-injected")),
        ("preset_id", Value::Null),
    ] {
        let mut target = target_json("Inject");
        target
            .as_object_mut()
            .expect("target object")
            .insert(field.into(), val);
        let err = transfer::import(&existing, &payload(vec![target]), fresh_ids("x"))
            .expect_err("reject injected field");
        assert!(!format!("{err}").contains(secret) && !format!("{err:?}").contains(secret));
    }
    let rev = json!({"format": "obs-multistream", "version": 1, "revision": 1, "presets": [], "targets": []});
    assert!(transfer::import(&existing, rev.to_string().as_bytes(), fresh_ids("x")).is_err());
}

#[test]
fn rejects_invalid_existing_id_collisions_and_bad_preset_index() {
    let bytes = payload(vec![target_json("One"), target_json("Two")]);
    let bad = Config {
        targets: vec![Target {
            protocol: Protocol::Rtmp,
            ..rtmps("t-1", "Bad", "rtmp://a.net/live")
        }],
        ..Config::default()
    };
    assert!(transfer::import(&bad, &bytes, fresh_ids("x")).is_err());
    let existing = Config {
        targets: vec![rtmps("t-keep", "Keep", "rtmps://keep.example.net/live")],
        ..Config::default()
    };
    assert!(transfer::import(&existing, &bytes, || Some("t-keep".into())).is_err());
    assert!(transfer::import(&existing, &bytes, || Some("dup-id".into())).is_err());
    assert!(transfer::import(&existing, &bytes, || None).is_err());
    let mut bad_idx = target_json("BadIdx");
    bad_idx
        .as_object_mut()
        .expect("obj")
        .insert("preset_index".into(), json!(0));
    assert!(transfer::import(&existing, &payload(vec![bad_idx]), fresh_ids("x")).is_err());
}

#[test]
fn rejects_nested_arrays_duplicates_oversize_and_count_limit() {
    let existing = Config::default();
    let mut arr_enc = target_json("ArrEnc");
    arr_enc
        .as_object_mut()
        .expect("obj")
        .insert("encoding".into(), json!([]));
    for raw in [
        b"[]".as_slice(),
        br#"{"format":"obs-multistream","version":1,"presets":[[]],"targets":[]}"#,
        br#"{"format":"obs-multistream","version":1,"presets":[],"targets":[[]]}"#,
        br#"{"format":"obs-multistream","format":"obs-multistream","version":1,"presets":[],"targets":[]}"#,
    ] {
        assert!(transfer::import(&existing, raw, fresh_ids("x")).is_err());
    }
    assert!(transfer::import(&existing, &payload(vec![arr_enc]), fresh_ids("x")).is_err());
    assert!(
        transfer::import(
            &existing,
            &payload(vec![target_json("Same"), target_json("Same")]),
            fresh_ids("x")
        )
        .is_err()
    );
    assert!(transfer::import(&existing, &vec![b' '; 128 * 1024 + 1], fresh_ids("x")).is_err());
    let full = Config {
        targets: (0..32)
            .map(|i| rtmps(&format!("t-{i}"), &format!("T{i}"), "rtmps://a.net/live"))
            .collect(),
        ..Config::default()
    };
    assert!(transfer::import(&full, &payload(vec![target_json("Over")]), fresh_ids("x")).is_err());
}
#[test]
fn rejects_hidden_options_and_malformed_or_unversioned_records() {
    let existing = Config::default();
    let sample = String::from_utf8(payload(vec![target_json("Good")])).expect("valid UTF-8");
    let mut cases = vec![String::from_utf8(payload(Vec::new())).expect("empty document")];
    for (before, after) in [
        (r#""version":1"#, r#""version":2"#),
        (r#""format":"obs-multistream""#, r#""format":"unknown""#),
        (r#""preset_index":null,"#, ""),
        (r#""retry_limit":5"#, r#""retry_limit":5,"retry_limit":0"#),
        (r#""control":"linked""#, r#""control":{"linked":null}"#),
        (r#""encoder":"auto""#, r#""encoder":{"auto":null}"#),
        (
            r#""encoder":"auto""#,
            r#""encoder":"auto","stream_id":"synthetic""#,
        ),
        (r#""width":1920"#, r#""width":1920,"width":1920"#),
        (
            "studio.example.net/live",
            "studio.example.net/live?key=synthetic",
        ),
        ("studio.example.net/live", "user@studio.example.net/live"),
        (r#""retry_limit":5"#, r#""retry_limit":6"#),
        (
            r#""srt_connect_timeout_ms":3000"#,
            r#""srt_connect_timeout_ms":0"#,
        ),
        (r#""srt_latency_ms":120"#, r#""srt_latency_ms":0"#),
        (r#""name":"Good""#, r#""name":"<bad>""#),
    ] {
        let invalid = sample.replace(before, after);
        assert_ne!(invalid, sample, "fixture must exercise {before}");
        cases.push(invalid);
    }
    for (index, invalid) in cases.iter().enumerate() {
        let result = transfer::import(&existing, invalid.as_bytes(), fresh_ids("app"));
        assert!(result.is_err(), "malformed case {index}");
    }
}

#[test]
fn renamed_collisions_preserve_distinct_names_in_same_file() {
    let existing = Config {
        targets: vec![rtmps("a", "Studio", "rtmps://studio.example.net/live")],
        ..Config::default()
    };
    let bytes = payload(vec![target_json("Studio"), target_json("Studio (2)")]);
    let draft = transfer::import(&existing, &bytes, fresh_ids("app")).expect("append");
    let names = draft
        .targets
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["Studio", "Studio (3)", "Studio (2)"]);
    assert!(draft.validate().is_ok());
}

#[test]
fn credentials_cannot_enter_via_endpoint_or_profile_json() {
    let mut source = Config {
        targets: vec![rtmps(
            "id",
            "Server",
            "rtmps://studio.example.net/live?token=synthetic",
        )],
        ..Config::default()
    };
    let err = transfer::export(&source).expect_err("credential-bearing endpoint");
    assert!(!format!("{err:?} {err}").contains("synthetic"));
    source.targets.first_mut().expect("row").endpoint = "rtmps://studio.example.net/live".into();
    let raw = serde_json::to_vec(&source).expect("raw profile");
    assert!(transfer::import(&Config::default(), &raw, fresh_ids("app")).is_err());
}
#[test]
fn malformed_records_identify_only_the_affected_settings() {
    use transfer::TransferError;
    let sample = String::from_utf8(payload(vec![target_json("Good")])).expect("valid UTF-8");
    for (before, after, expected) in [
        (r#""version":1"#, r#""version":2"#, TransferError::Version),
        (
            r#""preset_index":null"#,
            r#""preset_index":1"#,
            TransferError::Preset,
        ),
        (
            "studio.example.net/live",
            "synthetic@studio.example.net/live",
            TransferError::Endpoint,
        ),
        (
            r#""name":"Good""#,
            r#""name":"<synthetic>""#,
            TransferError::Name,
        ),
        (
            r#""retry_limit":5"#,
            r#""retry_limit":6"#,
            TransferError::Retry,
        ),
        (
            r#""srt_latency_ms":120"#,
            r#""srt_latency_ms":0"#,
            TransferError::Srt,
        ),
        (
            r#""width":1920"#,
            r#""width":1921"#,
            TransferError::Encoding,
        ),
    ] {
        let invalid = sample.replace(before, after);
        let err = transfer::import(&Config::default(), invalid.as_bytes(), fresh_ids("t"))
            .expect_err("invalid field");
        assert_eq!(err, expected);
        assert!(!format!("{err} {err:?}").contains("synthetic"));
    }
}
#[test]
fn local_output_limits_are_preserved_and_never_transferred() {
    use obs_multistream_destinations::domain::model::OutputLimits;
    let source = Config {
        limits: Some(OutputLimits {
            max_kbps: 42_000,
            max_video_sessions: 8,
        }),
        targets: vec![rtmps("source", "Studio", "rtmps://studio.example.net/live")],
        ..Config::default()
    };
    let local = Config {
        limits: Some(OutputLimits {
            max_kbps: 10_000,
            max_video_sessions: 1,
        }),
        ..Config::default()
    };
    let bytes = transfer::export(&source).expect("valid export");
    let mut parsed: Value = serde_json::from_slice(&bytes).expect("valid portable JSON");
    assert!(parsed.get("limits").is_none());
    let imported = transfer::import(&local, &bytes, fresh_ids("new")).expect("append");
    assert_eq!(imported.limits, local.limits);
    parsed
        .as_object_mut()
        .expect("object")
        .insert("limits".into(), json!(source.limits));
    let untrusted = serde_json::to_vec(&parsed).expect("injection");
    assert!(transfer::import(&local, &untrusted, fresh_ids("new")).is_err());
}

#[test]
fn portable_files_never_restore_a_machine_specific_gpu_pin() {
    let pin = format!("nv-{}", "b".repeat(64));
    let mut t = rtmps("source", "Studio", "rtmps://studio.example.net/live");
    t.encoding.encoder = Encoder::Nvenc;
    t.encoding.device = Some(pin.clone());
    let mut source = Config::default();
    source.presets.push(Preset {
        id: "p".into(),
        name: "Shared".into(),
        encoding: t.encoding.clone(),
    });
    source.targets.push(t);
    let bytes = transfer::export(&source).expect("export");
    assert!(!String::from_utf8_lossy(&bytes).contains(&pin));
    let mut parsed: Value = serde_json::from_slice(&bytes).expect("json");
    let first = parsed
        .pointer_mut("/targets/0/encoding/device")
        .expect("empty pin");
    *first = json!(pin);
    let injected = serde_json::to_vec(&parsed).expect("inject");
    assert!(transfer::import(&Config::default(), &injected, fresh_ids("user")).is_err());
    let config = transfer::import(&Config::default(), &bytes, fresh_ids("user")).expect("import");
    let item = config.targets.first().expect("target");
    assert_eq!(item.encoding.encoder, Encoder::Nvenc);
    assert!(item.encoding.device.is_none());
    assert!(
        config
            .presets
            .first()
            .expect("preset")
            .encoding
            .device
            .is_none()
    );
}

#[test]
fn cime_4k_profile_is_portable_but_credentials_device_and_consent_remain_local() {
    use obs_multistream_destinations::NvencTuning;
    let mut t = rtmps("ci", "씨미 UHD", "rtmps://studio.example.net/live");
    t.platform = Platform::Cime;
    t.encoding = Encoding {
        encoder: Encoder::Nvenc,
        device: Some(format!("nv-{}", "d".repeat(64))),
        width: 3840,
        height: 2160,
        video_kbps: 32_000,
        audio_kbps: 320,
        keyframe_sec: 1,
        nvenc_tuning: NvencTuning::P6,
        ..Default::default()
    };
    let cfg = Config {
        targets: vec![t],
        ..Default::default()
    };
    let bytes = transfer::export(&cfg).expect("UHD");
    let json: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(json.pointer("/targets/0/platform"), Some(&json!("cime")));
    let imported =
        transfer::import(&Config::default(), &bytes, fresh_ids("copy")).expect("portable");
    let target = imported.targets.first().expect("UHD target");
    assert_eq!(target.platform, Platform::Cime);
    assert_eq!(target.encoding.nvenc_tuning, NvencTuning::P6);
    assert!(target.encoding.device.is_none());
    assert!(!target.auto_start && !target.allow_plaintext);
}

#[test]
fn twitch_portable_profile_rejects_keys_pasted_after_the_application_path() {
    let mut target = rtmps(
        "tw",
        "Twitch",
        "rtmps://ingest.global-contribute.live-video.net/app",
    );
    target.platform = Platform::Twitch;
    target.encoding.audio_kbps = 96;
    let config = Config {
        targets: vec![target],
        ..Default::default()
    };
    let bytes = transfer::export(&config).expect("Twitch export");
    let mut json: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(json.pointer("/targets/0/platform"), Some(&json!("twitch")));
    let copy = transfer::import(&Config::default(), &bytes, fresh_ids("copy")).expect("import");
    let imported = copy.targets.first().expect("imported target");
    assert_eq!(imported.platform, Platform::Twitch);
    assert_eq!(imported.encoding.audio_kbps, 96);
    assert!(!imported.allow_plaintext && !imported.auto_start);
    *json.pointer_mut("/targets/0/endpoint").expect("app path") =
        json!("rtmps://example.net/app/live_1234_fake");
    let invalid = serde_json::to_vec(&json).expect("malformed document");
    assert!(transfer::import(&Config::default(), &invalid, fresh_ids("new")).is_err());
}
