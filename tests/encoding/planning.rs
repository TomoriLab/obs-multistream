use obs_multistream_destinations::{Control, Encoder, Encoding, Protocol, Target};
use obs_multistream_encoding::{Plan, PlanError, Route, totals};

fn plan(protocol: Protocol, encoding: Encoding) -> Route {
    let target = Target {
        protocol,
        ..Default::default()
    };
    Plan::resolve(&target, &encoding, &[Encoder::Nvenc], 4)
        .ok()
        .and_then(Plan::pool)
        .unwrap_or_else(|| unreachable!())
}

#[test]
fn common_profiles_share_only_compatible_encoders_and_still_count_every_connection() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let tls = plan(Protocol::Rtmps, Encoding::default());
    let srt = plan(
        Protocol::Srt,
        Encoding {
            width: 1280,
            height: 720,
            video_kbps: 3000,
            track: 2,
            ..Default::default()
        },
    );
    let both = totals([&plain, &tls, &srt]);
    assert_eq!((both.video, both.audio, both.kbps), (2, 2, 15480));
    let track = plan(
        Protocol::Rtmps,
        Encoding {
            track: 2,
            ..Default::default()
        },
    );
    let changed = totals([&plain, &track, &srt]);
    assert_eq!((changed.video, changed.audio, changed.kbps), (2, 2, 15480));
    let lower = plan(
        Protocol::Rtmps,
        Encoding {
            video_kbps: 4500,
            ..Default::default()
        },
    );
    let changed = totals([&plain, &lower, &srt]);
    assert_eq!((changed.video, changed.audio, changed.kbps), (3, 2, 13980));
    let alone = totals([&plain, &srt]);
    assert_eq!((alone.video, alone.audio, alone.kbps), (2, 2, 9320));
}

#[test]
fn transport_framing_shares_raw_encoders_but_device_and_source_generation_separate_routes() {
    let default = plan(Protocol::Rtmp, Encoding::default());
    let ts = plan(Protocol::Srt, Encoding::default());
    assert_eq!(default.video, ts.video);
    assert_eq!(default.audio, ts.audio);
    assert_eq!(totals([&default, &ts]).kbps, 12_320);
    let gpu = plan(
        Protocol::Rtmp,
        Encoding {
            encoder: Encoder::Nvenc,
            device: Some("1".into()),
            ..Default::default()
        },
    );
    assert_ne!(default.video, gpu.video);
    assert_eq!(default.audio, gpu.audio);
    let Ok(Plan::Pool(other)) = Plan::resolve(
        &Target::default(),
        &Encoding::default(),
        &[Encoder::Nvenc],
        5,
    ) else {
        unreachable!()
    };
    assert_ne!(other.video, default.video);
    assert_ne!(other.audio, default.audio);
}

#[test]
fn no_cpu_or_unrequested_device_fallback() {
    let target = Target::default();
    let encoding = Encoding::default();
    for devices in [&[][..], &[Encoder::Auto, Encoder::Main]] {
        assert_eq!(
            Plan::resolve(&target, &encoding, devices, 1),
            Err(PlanError::HardwareUnavailable)
        );
    }
    let manual = Encoding {
        encoder: Encoder::Amf,
        ..Default::default()
    };
    assert_eq!(
        Plan::resolve(&target, &manual, &[Encoder::Qsv], 1),
        Err(PlanError::HardwareUnavailable)
    );
    let borrowed = Encoding {
        encoder: Encoder::Main,
        ..Default::default()
    };
    assert_eq!(
        Plan::resolve(&target, &borrowed, &[], 1),
        Err(PlanError::RequiresMain)
    );
    let linked = Target {
        control: Control::Linked,
        ..target
    };
    assert_eq!(Plan::resolve(&linked, &borrowed, &[], 1), Ok(Plan::Main));
}

#[test]
fn track_number_is_one_based_and_pool_limits_use_original_media() {
    let mixed = plan(
        Protocol::Rtmp,
        Encoding {
            track: 6,
            ..Default::default()
        },
    );
    assert_eq!(mixed.audio.mixer, 5);
    for track in [0, 7] {
        assert_eq!(
            Plan::resolve(
                &Target::default(),
                &Encoding {
                    track,
                    ..Default::default()
                },
                &[Encoder::Nvenc],
                0
            ),
            Err(PlanError::InvalidTrack)
        );
    }
}

#[test]
fn explicit_shared_profile_uses_one_video_and_separate_platform_audio() {
    use obs_multistream_destinations::Platform;
    let settings = Encoding {
        video_kbps: 8000,
        keyframe_sec: 1,
        b_frames: 0,
        audio_kbps: 192,
        ..Encoding::default()
    };
    let a = Plan::resolve(
        &Target {
            platform: Platform::Chzzk,
            protocol: Protocol::Rtmp,
            ..Target::default()
        },
        &settings,
        &[Encoder::Nvenc],
        1,
    );
    let b = Plan::resolve(
        &Target {
            platform: Platform::YouTube,
            ..Target::default()
        },
        &Encoding {
            audio_kbps: 128,
            ..settings
        },
        &[Encoder::Nvenc],
        1,
    );
    let routes: Vec<_> = [a, b]
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(Plan::pool)
        .collect();
    let usage = totals(&routes);
    assert_eq!((usage.video, usage.audio, usage.kbps), (1, 2, 16320));
    assert!(routes.iter().all(|r| r.video.ultra_low_latency));
}

#[test]
fn qsv_target_kbps_cannot_wrap_at_the_native_u16_boundary() {
    let target = Target::default();
    let mut settings = Encoding {
        video_kbps: 65535,
        ..Encoding::default()
    };
    assert!(Plan::resolve(&target, &settings, &[Encoder::Qsv], 1).is_ok());
    settings.video_kbps = 65536;
    assert!(Plan::resolve(&target, &settings, &[Encoder::Qsv], 1).is_err());
    assert!(Plan::resolve(&target, &settings, &[Encoder::Nvenc], 1).is_ok());
}

use obs_multistream_destinations::OutputLimits;
use obs_multistream_encoding::application::capacity::{
    AdmissionError, Demand, Usage, admit, usage,
};

#[test]
fn admission_counts_shared_video_once_and_full_bandwidth_per_destination() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let tls = plan(Protocol::Rtmps, Encoding::default());
    let track2 = plan(
        Protocol::Rtmps,
        Encoding {
            track: 2,
            ..Default::default()
        },
    );

    let tight = OutputLimits {
        max_kbps: 12_320,
        max_video_sessions: 1,
    };
    assert_eq!(
        admit([Demand::Pool(&plain)], Demand::Pool(&tls), tight),
        Ok(Usage {
            video_sessions: 1,
            audio_sessions: 1,
            kbps: Some(12_320),
        })
    );
    assert_eq!(
        admit([Demand::Pool(&plain)], Demand::Pool(&track2), tight),
        Ok(Usage {
            video_sessions: 1,
            audio_sessions: 2,
            kbps: Some(12_320),
        })
    );

    let under_kbps = OutputLimits {
        max_kbps: 12_319,
        max_video_sessions: 1,
    };
    assert_eq!(
        admit([Demand::Pool(&plain)], Demand::Pool(&tls), under_kbps),
        Err(AdmissionError::BandwidthExceeded {
            required_kbps: 12_320,
            max_kbps: 12_319,
        })
    );
}

#[test]
fn admission_distinguishes_pool_video_session_refusal_from_bandwidth() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let srt = plan(
        Protocol::Srt,
        Encoding {
            width: 1280,
            height: 720,
            video_kbps: 3000,
            track: 2,
            ..Default::default()
        },
    );

    assert_eq!(
        admit(
            [Demand::Pool(&plain)],
            Demand::Pool(&srt),
            OutputLimits {
                max_kbps: 20_000,
                max_video_sessions: 1,
            },
        ),
        Err(AdmissionError::VideoSessionsExceeded {
            required: 2,
            max: 1,
        })
    );
    assert_eq!(
        admit(
            [Demand::Pool(&plain)],
            Demand::Pool(&srt),
            OutputLimits {
                max_kbps: 20_000,
                max_video_sessions: 2,
            },
        ),
        Ok(Usage {
            video_sessions: 2,
            audio_sessions: 2,
            kbps: Some(9_320),
        })
    );
}

#[test]
fn borrowed_main_uses_no_pool_video_session_but_counts_full_destination_bandwidth() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let linked = Target {
        control: Control::Linked,
        ..Target::default()
    };
    let borrowed = Encoding {
        encoder: Encoder::Main,
        ..Encoding::default()
    };
    let Ok(main_plan) = Plan::resolve(&linked, &borrowed, &[], 4) else {
        unreachable!()
    };
    let pool_plan = Plan::Pool(plain.clone());

    assert_eq!(
        admit(
            [Demand::Pool(&plain)],
            Demand::from_plan(&main_plan, Some(6_000)),
            OutputLimits {
                max_kbps: 12_160,
                max_video_sessions: 1,
            },
        ),
        Ok(Usage {
            video_sessions: 1,
            audio_sessions: 1,
            kbps: Some(12_160),
        })
    );
    assert_eq!(
        admit(
            [Demand::Pool(&plain)],
            Demand::from_plan(&main_plan, Some(6_000)),
            OutputLimits {
                max_kbps: 12_159,
                max_video_sessions: 1,
            },
        ),
        Err(AdmissionError::BandwidthExceeded {
            required_kbps: 12_160,
            max_kbps: 12_159,
        })
    );
    assert_eq!(
        admit(
            [Demand::Main { kbps: Some(6_000) }],
            Demand::Main { kbps: Some(6_000) },
            OutputLimits {
                max_kbps: 11_999,
                max_video_sessions: 1,
            },
        ),
        Err(AdmissionError::BandwidthExceeded {
            required_kbps: 12_000,
            max_kbps: 11_999,
        })
    );
    // Pool plans do not depend on main bitrate, so an absent main observation must not block them.
    assert_eq!(
        admit(
            [],
            Demand::from_plan(&pool_plan, None),
            OutputLimits {
                max_kbps: 6_160,
                max_video_sessions: 1,
            },
        ),
        Ok(Usage {
            video_sessions: 1,
            audio_sessions: 1,
            kbps: Some(6_160),
        })
    );
}

#[test]
fn unknown_main_bitrate_prevents_admission() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let capped = OutputLimits {
        max_kbps: 20_000,
        max_video_sessions: 2,
    };
    assert_eq!(
        admit([], Demand::Main { kbps: None }, capped),
        Err(AdmissionError::UnknownMainBitrate)
    );
    assert_eq!(
        admit([Demand::Main { kbps: None }], Demand::Pool(&plain), capped),
        Err(AdmissionError::UnknownMainBitrate)
    );
}

#[test]
fn bandwidth_accounting_saturates_without_wrapping() {
    let plain = plan(Protocol::Rtmp, Encoding::default());
    let huge = Demand::Main {
        kbps: Some(u64::MAX - 100),
    };

    assert_eq!(
        usage([huge, Demand::Pool(&plain)]),
        Usage {
            video_sessions: 1,
            audio_sessions: 1,
            kbps: Some(u64::MAX),
        }
    );
    assert_eq!(
        admit(
            [huge],
            Demand::Pool(&plain),
            OutputLimits {
                max_kbps: u32::MAX,
                max_video_sessions: 0,
            },
        ),
        Err(AdmissionError::BandwidthExceeded {
            required_kbps: u64::MAX,
            max_kbps: u32::MAX,
        })
    );
}

#[test]
fn zero_capacity_is_not_a_request_to_disable_a_limit() {
    let pool = plan(Protocol::Rtmp, Encoding::default());
    let limits = OutputLimits {
        max_kbps: 6_160,
        max_video_sessions: 0,
    };
    assert!(matches!(
        admit([], Demand::Pool(&pool), limits),
        Err(AdmissionError::VideoSessionsExceeded { .. })
    ));
    assert!(admit([], Demand::Main { kbps: Some(6_160) }, limits).is_ok());
    assert!(matches!(
        admit(
            [],
            Demand::Main { kbps: Some(1) },
            OutputLimits {
                max_kbps: 0,
                ..limits
            }
        ),
        Err(AdmissionError::BandwidthExceeded { .. })
    ));
}

#[test]
fn cime_quality_and_low_load_options_do_not_share_incompatible_video_sessions() {
    use obs_multistream_destinations::NvencTuning;
    let settings = Encoding {
        encoder: Encoder::Nvenc,
        width: 3840,
        height: 2160,
        video_kbps: 28_000,
        audio_kbps: 320,
        keyframe_sec: 1,
        b_frames: 0,
        ..Default::default()
    };
    let regular = plan(Protocol::Rtmps, settings.clone());
    let p5 = plan(
        Protocol::Rtmp,
        Encoding {
            nvenc_tuning: NvencTuning::P5,
            ..settings.clone()
        },
    );
    let p6 = plan(
        Protocol::Rtmps,
        Encoding {
            nvenc_tuning: NvencTuning::P6,
            ..settings
        },
    );
    assert!(!p5.video.ultra_low_latency && !p6.video.ultra_low_latency);
    let counts = totals([&regular, &p5, &p6]);
    assert_eq!((counts.video, counts.audio), (3, 1));
}
