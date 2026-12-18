#![allow(clippy::expect_used)]

use obs_multistream_destinations::{Config, Control, Encoder, Encoding, Preset, Protocol, Target};

fn fixture_target() -> Target {
    Target {
        id: "one".into(),
        name: "Studio".into(),
        endpoint: "rtmps://edge.example.net/live".into(),
        ..Default::default()
    }
}

fn config_with(target: Target) -> Config {
    Config {
        targets: vec![target],
        ..Config::default()
    }
}

#[test]
fn defaults_and_serde_roundtrip() {
    let encoding = Encoding::default();
    assert_eq!(encoding.encoder, Encoder::Auto);
    assert!(encoding.device.is_none());
    assert_eq!(encoding.width, 1920);
    assert_eq!(encoding.height, 1080);
    assert_eq!(encoding.video_kbps, 6000);
    assert_eq!(encoding.audio_kbps, 160);
    assert_eq!(encoding.track, 1);
    assert_eq!(encoding.keyframe_sec, 2);
    assert_eq!(encoding.b_frames, 2);
    assert_eq!(encoding.fps_divisor, 1);

    let default_target = Target::default();
    assert_eq!(default_target.protocol, Protocol::Rtmps);
    assert_eq!(default_target.control, Control::Independent);
    assert!(default_target.id.is_empty());
    assert!(default_target.endpoint.is_empty());
    assert_eq!(default_target.encoding, encoding);
    assert!(default_target.preset_id.is_none());
    assert!(!default_target.allow_plaintext);

    let default_config = Config::default();
    assert_eq!(default_config.schema_version, 1);
    assert_eq!(default_config.revision, 0);
    assert!(default_config.targets.is_empty());
    assert!(default_config.presets.is_empty());
    default_config
        .validate()
        .expect("empty default config should be valid");

    let original = config_with(fixture_target());
    let encoded = serde_json::to_vec(&original).expect("config serialization should succeed");
    let decoded = Config::parse(&encoded).expect("serialized config should parse cleanly");
    assert_eq!(decoded, original);
}

#[test]
fn parse_rejects_duplicate_keys_and_unknown_fields() {
    let duplicate_top =
        br#"{"schema_version":1,"schema_version":1,"revision":0,"targets":[],"presets":[]}"#;
    assert!(Config::parse(duplicate_top).is_err());

    let unknown_top =
        br#"{"schema_version":1,"revision":0,"targets":[],"presets":[],"extra_field":true}"#;
    assert!(Config::parse(unknown_top).is_err());

    // Mutate serialized output so nested target payloads keep every required schema field.
    let valid_json =
        serde_json::to_string(&config_with(fixture_target())).expect("fixture should serialize");
    let duplicate_nested = valid_json.replacen(r#""id":"one""#, r#""id":"one","id":"two""#, 1);
    assert!(Config::parse(duplicate_nested.as_bytes()).is_err());

    let unknown_nested = valid_json.replacen(r#""id":"one""#, r#""id":"one","bogus":1"#, 1);
    assert!(Config::parse(unknown_nested.as_bytes()).is_err());
}

#[test]
fn presets_resolution_and_invalid_references() {
    let preset = Preset {
        id: "low".into(),
        name: "Low Bitrate".into(),
        encoding: Encoding {
            width: 1280,
            height: 720,
            video_kbps: 2500,
            ..Encoding::default()
        },
    };
    let mut target = fixture_target();
    target.preset_id = Some("low".into());

    let valid_config = Config {
        targets: vec![target.clone()],
        presets: vec![preset.clone()],
        ..Config::default()
    };
    valid_config
        .validate()
        .expect("target referencing an existing preset should validate");
    let effective = valid_config
        .effective(&target)
        .expect("existing preset should resolve");
    assert_eq!(effective, preset.encoding);

    let mut missing_target = fixture_target();
    missing_target.preset_id = Some("missing".into());
    let missing_config = config_with(missing_target.clone());
    assert!(missing_config.validate().is_err());
    assert!(missing_config.effective(&missing_target).is_err());

    let duplicate_presets = Config {
        presets: vec![preset.clone(), preset],
        ..Config::default()
    };
    assert!(duplicate_presets.validate().is_err());
}

#[test]
fn rejects_duplicate_target_ids_and_names() {
    let first = fixture_target();

    let mut same_id = fixture_target();
    same_id.name = "Backup".into();
    let dup_id_config = Config {
        targets: vec![first.clone(), same_id],
        ..Config::default()
    };
    assert!(dup_id_config.validate().is_err());

    let mut same_name = fixture_target();
    same_name.id = "two".into();
    let dup_name_config = Config {
        targets: vec![first, same_name],
        ..Config::default()
    };
    assert!(dup_name_config.validate().is_err());
}

#[test]
fn main_encoder_requires_linked_control() {
    let mut independent = fixture_target();
    independent.control = Control::Independent;
    independent.encoding.encoder = Encoder::Main;
    assert!(config_with(independent).validate().is_err());

    let mut linked = fixture_target();
    linked.control = Control::Linked;
    linked.encoding.encoder = Encoder::Main;
    config_with(linked)
        .validate()
        .expect("linked target may reuse the main encoder");
}

#[test]
fn requires_positive_even_dimensions() {
    for (width, height) in [(0, 1080), (1920, 0), (1921, 1080), (1920, 1081)] {
        let mut target = fixture_target();
        target.encoding.width = width;
        target.encoding.height = height;
        assert!(config_with(target).validate().is_err());
    }

    let mut valid = fixture_target();
    valid.encoding.width = 1280;
    valid.encoding.height = 720;
    config_with(valid)
        .validate()
        .expect("positive even dimensions should be accepted");
}

#[test]
fn enforces_fps_divisor_and_track_limits() {
    for divisor in [0, 3] {
        let mut target = fixture_target();
        target.encoding.fps_divisor = divisor;
        assert!(config_with(target).validate().is_err());
    }

    let mut half_fps = fixture_target();
    half_fps.encoding.fps_divisor = 2;
    config_with(half_fps)
        .validate()
        .expect("divisor of two should be accepted");

    for track in [0, 7] {
        let mut target = fixture_target();
        target.encoding.track = track;
        assert!(config_with(target).validate().is_err());
    }

    let mut max_track = fixture_target();
    max_track.encoding.track = 6;
    config_with(max_track)
        .validate()
        .expect("audio track six should be accepted");
}

#[test]
fn validates_encoder_device_and_retry_limit() {
    let mut vaapi_ok = fixture_target();
    vaapi_ok.encoding.encoder = Encoder::Vaapi;
    vaapi_ok.encoding.device = Some("/dev/dri/renderD128".into());
    config_with(vaapi_ok)
        .validate()
        .expect("valid VAAPI render node should pass");

    for bad_vaapi in ["0", "/dev/dri/card0", "/etc/passwd"] {
        let mut target = fixture_target();
        target.encoding.encoder = Encoder::Vaapi;
        target.encoding.device = Some(bad_vaapi.into());
        assert!(config_with(target).validate().is_err());
    }

    let mut nvenc_ok = fixture_target();
    nvenc_ok.encoding.encoder = Encoder::Nvenc;
    nvenc_ok.encoding.device = Some("0".into());
    config_with(nvenc_ok)
        .validate()
        .expect("numeric index should pass for non-VAAPI encoders");

    let mut nvenc_bad = fixture_target();
    nvenc_bad.encoding.encoder = Encoder::Nvenc;
    nvenc_bad.encoding.device = Some("/dev/dri/renderD128".into());
    assert!(config_with(nvenc_bad).validate().is_err());

    // Use the u8 ceiling so the test stays independent of the exact retry cap.
    let mut excessive_retry = fixture_target();
    excessive_retry.retry_limit = u8::MAX;
    assert!(config_with(excessive_retry).validate().is_err());
}

#[test]
fn rejects_invalid_ids_and_control_characters() {
    for bad_id in [String::new(), "bad/id".into(), "a".repeat(65)] {
        let mut target = fixture_target();
        target.id = bad_id;
        assert!(config_with(target).validate().is_err());
    }

    let mut max_len_id = fixture_target();
    max_len_id.id = "a".repeat(64);
    config_with(max_len_id)
        .validate()
        .expect("64-character alphanumeric id should pass");

    let mut control_name = fixture_target();
    control_name.name = "Studio\nInjected".into();
    assert!(config_with(control_name).validate().is_err());

    let mut control_endpoint = fixture_target();
    control_endpoint.endpoint = "rtmps://edge.example.net/live\x07".into();
    assert!(config_with(control_endpoint).validate().is_err());
}

#[test]
fn error_display_and_debug_do_not_echo_sensitive_data() {
    let secret = "SYNTHETIC_SECRET_TOKEN_9F2A";

    let mut bad_name_target = fixture_target();
    bad_name_target.name = format!("{secret}\x00");
    let name_err = config_with(bad_name_target)
        .validate()
        .expect_err("control character in name must fail");

    let mut bad_endpoint_target = fixture_target();
    bad_endpoint_target.endpoint = format!("rtmps://edge.example.net/{secret}\n");
    let endpoint_err = config_with(bad_endpoint_target)
        .validate()
        .expect_err("control character in endpoint must fail");

    let bad_json =
        format!(r#"{{"schema_version":1,"revision":0,"targets":[],"presets":[],"{secret}":1}}"#);
    let parse_err = Config::parse(bad_json.as_bytes()).expect_err("unknown field must fail");

    // Both Display and Debug may reach logs or UI surfaces, so neither may leak input values.
    for err in [name_err, endpoint_err, parse_err] {
        let display = format!("{err}");
        let debug = format!("{err:?}");
        assert!(!display.is_empty());
        assert!(!display.contains(secret));
        assert!(!debug.contains(secret));
    }
}

#[test]
fn rejects_unknown_version_excess_input_and_duplicate_optional_fields() {
    let valid = config_with(fixture_target());
    for version in [0, 2, u32::MAX] {
        assert!(
            Config {
                schema_version: version,
                ..valid.clone()
            }
            .validate()
            .is_err()
        );
    }
    let json = serde_json::to_string(&valid).expect("serialize");
    let oversized = " ".repeat(128 * 1024) + &json;
    assert!(Config::parse(oversized.as_bytes()).is_err());
    for invalid in [
        json.replace(r#""retry_limit":5"#, r#""retry_limit":5,"retry_limit":0"#),
        json.replace(r#""device":null"#, r#""device":null,"device":null"#),
        json.replace(
            r#""video_kbps":6000"#,
            r#""video_kbps":6000,"video_\u006bbps":1"#,
        ),
    ] {
        assert_ne!(invalid, json);
        assert!(Config::parse(invalid.as_bytes()).is_err());
    }
    assert!(Config::parse(br#"[1,0,[],[]]"#).is_err());
    assert!(Config::parse(br#"{"revision":0,"targets":[],"presets":[]}"#).is_err());
}

#[test]
fn target_count_and_identity_are_bounded_before_activation() {
    let mut config = Config::default();
    for i in 1..=33 {
        config.targets.push(Target {
            id: format!("route_{i}"),
            name: format!("송출지 {i}"),
            ..fixture_target()
        });
        assert_eq!(config.validate().is_ok(), i <= 32);
    }
    for name in [
        "",
        "   ",
        " untrimmed",
        "name\u{202e}rtl",
        "line\u{2029}break",
        "<b>노출</b>",
    ] {
        assert!(
            config_with(Target {
                name: name.to_string(),
                ..fixture_target()
            })
            .validate()
            .is_err()
        );
    }
}

#[test]
fn inherited_encoding_cannot_bypass_independent_control() {
    let mut target = fixture_target();
    target.preset_id = Some("main".into());
    let config = Config {
        targets: vec![target.clone()],
        presets: vec![Preset {
            id: "main".into(),
            name: "OBS".into(),
            encoding: Encoding {
                encoder: Encoder::Main,
                ..Encoding::default()
            },
        }],
        ..Config::default()
    };
    assert!(config.validate().is_err());
    assert!(config.effective(&target).is_err());
    assert!(
        config_with(Target {
            auto_start: true,
            ..fixture_target()
        })
        .validate()
        .is_err()
    );
}

#[test]
fn encoding_limits_prevent_host_overflow_and_bad_media_settings() {
    let e = Encoding::default();
    for encoding in [
        Encoding {
            width: u32::MAX - 1,
            height: u32::MAX - 1,
            ..e.clone()
        },
        Encoding {
            width: 8192,
            height: 8192,
            ..e.clone()
        },
        Encoding {
            video_kbps: 0,
            ..e.clone()
        },
        Encoding {
            video_kbps: 1_000_001,
            ..e.clone()
        },
        Encoding {
            audio_kbps: 0,
            ..e.clone()
        },
        Encoding {
            audio_kbps: 1025,
            ..e.clone()
        },
        Encoding {
            keyframe_sec: 0,
            ..e.clone()
        },
        Encoding {
            keyframe_sec: 11,
            ..e.clone()
        },
        Encoding {
            b_frames: 5,
            ..e.clone()
        },
        Encoding {
            device: Some("0".into()),
            ..e.clone()
        },
        Encoding {
            device: Some("256".into()),
            encoder: Encoder::Nvenc,
            ..e.clone()
        },
    ] {
        assert!(
            config_with(Target {
                encoding,
                ..fixture_target()
            })
            .validate()
            .is_err()
        );
    }
    for (width, height) in [(4320, 7680), (7680, 4320)] {
        let valid = Target {
            encoding: Encoding {
                width,
                height,
                ..e.clone()
            },
            ..fixture_target()
        };
        assert!(config_with(valid).validate().is_ok());
    }
}

#[test]
fn old_retry_limit_field_can_be_omitted_but_new_invalid_values_are_rejected() {
    let valid = config_with(fixture_target());
    let json = serde_json::to_string(&valid).expect("serialize");
    assert!(Config::parse(json.replace("\"retry_limit\":5,", "").as_bytes()).is_ok());
    assert!(
        config_with(Target {
            retry_limit: 6,
            ..fixture_target()
        })
        .validate()
        .is_err()
    );
}

#[test]
fn effective_settings_are_checked_before_requesting_an_encoder() {
    let mut target = fixture_target();
    target.encoding.height = 1;
    assert!(Config::default().effective(&target).is_err());

    let mut preset = Preset {
        id: "p".into(),
        name: "Main".into(),
        ..Preset::default()
    };
    preset.encoding.track = 0;
    target.preset_id = Some(preset.id.clone());
    let config = Config {
        presets: vec![preset],
        ..Config::default()
    };
    assert!(config.effective(&target).is_err());
}

#[test]
fn debug_does_not_expose_user_entered_addresses_or_labels() {
    let sample = Target {
        endpoint: "rtmps://test.example/live?token=NON_REAL_SECRET".into(),
        name: "NON_REAL_LABEL".into(),
        ..fixture_target()
    };
    assert!(!format!("{:?}", config_with(sample)).contains("NON_REAL"));
}

#[test]
fn names_reject_invisible_directional_overrides() {
    for name in ["\u{2060}", "A\u{200b}B", "\u{200f}test"] {
        assert!(
            config_with(Target {
                name: name.into(),
                ..fixture_target()
            })
            .validate()
            .is_err()
        );
    }
}

#[test]
fn nested_records_must_use_named_fields() {
    let json = serde_json::to_string(&config_with(fixture_target())).expect("serialize");
    let array = json.replace(
        &serde_json::to_string(&Encoding::default()).expect("serialize"),
        r#"["auto",null,1920,1080,6000,160,1,2,2,1]"#,
    );
    assert_ne!(json, array);
    assert!(Config::parse(array.as_bytes()).is_err());
}

#[test]
fn detached_main_requires_linked_control_even_if_a_preset_is_active() {
    let preset = Preset {
        id: "auto".into(),
        name: "Automatic".into(),
        ..Default::default()
    };
    let mut target = fixture_target();
    target.encoding.encoder = Encoder::Main;
    target.preset_id = Some(preset.id.clone());
    let config = Config {
        targets: vec![target],
        presets: vec![preset],
        ..Default::default()
    };
    assert!(config.validate().is_err());
}

#[test]
fn documented_config_is_accepted_by_the_same_strict_decoder() {
    for manual in [
        include_str!("../../docs/en/settings.md"),
        include_str!("../../docs/ko/settings.ko.md"),
    ] {
        // Git can check out the Markdown examples with CRLF line endings on Windows.
        let normalized = manual.replace("\r\n", "\n");
        let sample = normalized
            .split_once("```json\n")
            .and_then(|(_, part)| part.split_once("\n```"))
            .map(|(json, _)| json)
            .expect("settings example");
        let config =
            obs_multistream_destinations::Config::parse(sample.as_bytes()).expect("v1 config");
        assert_eq!(config.targets.len(), 2);
        for target in &config.targets {
            let encoding = config.effective(target).expect("effective configuration");
            assert_eq!(encoding.track, if target.id == "studio" { 1 } else { 2 });
        }
    }
}

#[test]
fn profile_output_limits_are_optional_bounded_and_named() {
    let original = config_with(fixture_target());
    let mut payload = serde_json::to_value(&original).expect("legacy config");
    assert!(payload.get("limits").is_none());
    let limits = serde_json::json!({"max_kbps": 17_840, "max_video_sessions": 1});
    payload
        .as_object_mut()
        .expect("map")
        .insert("limits".into(), limits.clone());
    let decoded = Config::parse(&serde_json::to_vec(&payload).expect("valid json"))
        .expect("saved plugin-wide limits");
    assert_eq!(
        serde_json::to_value(&decoded)
            .expect("round trip")
            .get("limits"),
        Some(&limits)
    );
    for invalid in [
        serde_json::json!(null),
        serde_json::json!([12000, 2]),
        serde_json::json!({"max_kbps": 8000}),
        serde_json::json!({"max_kbps": -1, "max_video_sessions": 1}),
        serde_json::json!({"max_kbps": 8000, "max_video_sessions": 33}),
        serde_json::json!({"max_kbps": 8000, "max_video_sessions": 1, "enabled": false}),
    ] {
        payload
            .as_object_mut()
            .expect("map")
            .insert("limits".into(), invalid);
        assert!(Config::parse(&serde_json::to_vec(&payload).expect("payload")).is_err());
    }
}

#[test]
fn preset_draft_diagnostics_do_not_disclose_unvalidated_input() {
    let canary = "sensitive-draft-value";
    let config = obs_multistream_destinations::Config {
        presets: vec![obs_multistream_destinations::Preset {
            id: canary.into(),
            name: canary.into(),
            encoding: obs_multistream_destinations::Encoding {
                device: Some(canary.into()),
                ..Default::default()
            },
        }],
        ..Default::default()
    };
    assert!(!format!("{config:?}").contains(canary));
}

#[test]
fn hardware_identity_must_match_the_encoder_and_be_a_canonical_digest() {
    for (encoder, prefix) in [(Encoder::Nvenc, "nv-"), (Encoder::Vaapi, "va-")] {
        let id = format!("{prefix}{}", "c".repeat(64));
        let mut target = fixture_target();
        target.encoding.encoder = encoder;
        target.encoding.device = Some(id.clone());
        config_with(target.clone())
            .validate()
            .expect("detected hardware identity");
        for invalid in [
            format!("{prefix}{}", "C".repeat(64)),
            format!("{prefix}{}", "0".repeat(63)),
            format!("{prefix}{}", "z".repeat(64)),
            format!("{prefix}{}", "0".repeat(65)),
            format!("{prefix}/dev/dri/../../etc/passwd"),
        ] {
            target.encoding.device = Some(invalid);
            assert!(config_with(target.clone()).validate().is_err());
        }
        target.encoding.encoder = if encoder == Encoder::Nvenc {
            Encoder::Vaapi
        } else {
            Encoder::Nvenc
        };
        target.encoding.device = Some(id);
        assert!(config_with(target).validate().is_err());
    }
}

#[test]
fn cime_custom_server_does_not_accept_an_srt_endpoint_or_nvenc_tuning_on_a_different_backend() {
    use obs_multistream_destinations::{NvencTuning, Platform};
    let mut target = fixture_target();
    target.platform = Platform::Cime;
    target.encoding.nvenc_tuning = NvencTuning::P5;
    target.encoding.encoder = Encoder::Qsv;
    assert!(config_with(target.clone()).validate().is_err());
    target.encoding.encoder = Encoder::Nvenc;
    assert!(config_with(target.clone()).validate().is_ok());
    target.protocol = Protocol::Srt;
    target.endpoint = "srt://studio.example.net:9000".into();
    assert!(target.server_url().is_err());
    assert!(config_with(target).validate().is_err());
}

#[test]
fn twitch_public_application_path_cannot_include_a_stream_key() {
    use obs_multistream_destinations::Platform;
    let mut target = fixture_target();
    target.platform = Platform::Twitch;
    target.protocol = Protocol::Rtmps;
    for url in [
        "rtmps://ingest.global-contribute.live-video.net/app",
        "rtmps://relay.example.org:443/app/",
    ] {
        target.endpoint = url.into();
        assert!(target.server_url().is_ok());
        assert!(config_with(target.clone()).validate().is_ok());
    }
    for url in [
        "rtmps://relay.example.org/live",
        "rtmps://relay.example.org/app/live_1234_fake_secret",
        "rtmps://relay.example.org/app?stream_key=fake",
        "rtmps://relay.example.org/app/../app",
    ] {
        target.endpoint = url.into();
        assert!(target.server_url().is_err());
        assert!(config_with(target.clone()).validate().is_err());
    }
    target.endpoint = "srt://relay.example.org:1234".into();
    target.protocol = Protocol::Srt;
    assert!(target.server_url().is_err());
    assert!(config_with(target.clone()).validate().is_err());
    target.endpoint = "rtmp://relay.example.org/app".into();
    target.protocol = Protocol::Rtmp;
    target.allow_plaintext = false;
    assert!(config_with(target.clone()).validate().is_err());
    target.allow_plaintext = true;
    assert!(config_with(target).validate().is_ok());
}

#[test]
fn draft_encoding_never_formats_the_device_reference() {
    let canary = "synthetic-device-reference-951";
    let encoding = Encoding {
        encoder: Encoder::Nvenc,
        device: Some(canary.into()),
        ..Default::default()
    };
    assert!(!format!("{encoding:?}").contains(canary));
}

#[test]
fn dormant_srt_options_must_survive_the_same_validation_as_an_export() {
    let mut target = fixture_target();
    for (latency, timeout) in [(0, 3000), (65_536, 3000), (120, 0), (120, 15_001)] {
        target.srt_latency_ms = latency;
        target.srt_connect_timeout_ms = timeout;
        let config = config_with(target.clone());
        assert!(
            config.validate().is_err(),
            "RTMPS stored invalid dormant SRT settings"
        );
        let wire = serde_json::to_vec(&config).expect("synthetic config");
        assert!(Config::parse(&wire).is_err());
    }
}
