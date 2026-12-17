#![allow(clippy::expect_used)]

use obs_multistream_destinations::{Encoder, Encoding, Platform};
use obs_multistream_settings::recommend::{Plan, apply, individual};

fn sample_base(encoder: Encoder) -> Encoding {
    Encoding {
        encoder,
        device: Some(String::from("1")),
        width: 1600,
        height: 900,
        video_kbps: 4_500,
        audio_kbps: 96,
        track: 3,
        keyframe_sec: 4,
        b_frames: 3,
        fps_divisor: 2,
        nvenc_tuning: Default::default(),
    }
}

#[test]
fn plan_apply_updates_profile_and_preserves_hardware_fields() {
    let base = sample_base(Encoder::Nvenc);
    let chzzk = Encoding {
        width: 1920,
        height: 1080,
        video_kbps: 8_000,
        audio_kbps: 192,
        keyframe_sec: 1,
        b_frames: 0,
        fps_divisor: 1,
        ..base.clone()
    };
    for plan in [Plan::Native1080, Plan::Lower720, Plan::Shared1080] {
        assert_eq!(apply(plan, Platform::Chzzk, &base), Some(chzzk.clone()));
    }
    let yt_cases = [
        (Plan::Native1080, 1920, 1080, 17_000, 2, 2),
        (Plan::Lower720, 1280, 720, 8_000, 2, 2),
        (Plan::Shared1080, 1920, 1080, 8_000, 1, 0),
    ];
    for (plan, width, height, video_kbps, keyframe_sec, b_frames) in yt_cases {
        let got = apply(plan, Platform::YouTube, &base).expect("youtube plan");
        assert_eq!(
            got,
            Encoding {
                width,
                height,
                video_kbps,
                audio_kbps: 128,
                keyframe_sec,
                b_frames,
                fps_divisor: 1,
                ..base.clone()
            }
        );
    }
    let main_base = sample_base(Encoder::Main);
    assert_eq!(apply(Plan::Native1080, Platform::Custom, &base), None);
    assert_eq!(apply(Plan::Native1080, Platform::Chzzk, &main_base), None);
    assert_eq!(apply(Plan::Shared1080, Platform::YouTube, &main_base), None);
}

#[test]
fn individual_preserves_fps_divisor_and_validates_modes() {
    let base = sample_base(Encoder::Vaapi);
    let chzzk = Encoding {
        width: 1920,
        height: 1080,
        video_kbps: 8_000,
        audio_kbps: 192,
        keyframe_sec: 1,
        b_frames: 0,
        ..base.clone()
    };
    assert_eq!(
        individual(Platform::Chzzk, 1080, 60, &base),
        Some(chzzk.clone())
    );
    assert_eq!(individual(Platform::Chzzk, 1080, 30, &base), Some(chzzk));
    assert_eq!(individual(Platform::Chzzk, 720, 60, &base), None);
    assert_eq!(individual(Platform::Chzzk, 1080, 24, &base), None);
    let yt_modes = [
        (2160, 60, 3840, 50_000),
        (1440, 30, 2560, 21_000),
        (1080, 60, 1920, 17_000),
        (720, 60, 1280, 8_000),
        (480, 30, 854, 4_000),
        (360, 30, 640, 4_000),
    ];
    for (height, fps, width, video_kbps) in yt_modes {
        let got = individual(Platform::YouTube, height, fps, &base).expect("youtube mode");
        assert_eq!(
            got,
            Encoding {
                width,
                height,
                video_kbps,
                audio_kbps: 128,
                keyframe_sec: 2,
                b_frames: 2,
                ..base.clone()
            }
        );
    }
    assert_eq!(individual(Platform::YouTube, 480, 60, &base), None);
    assert_eq!(individual(Platform::Custom, 1080, 60, &base), None);
    assert_eq!(
        individual(Platform::YouTube, 1080, 60, &sample_base(Encoder::Main)),
        None
    );
}
#[test]
fn bandwidth_inputs_use_checked_decimal_kbps() {
    use obs_multistream_settings::recommend::parse_mbps;
    for (text, expected) in [
        ("0", 0),
        ("6.16", 6160),
        ("15.480", 15480),
        ("0.001", 1),
        ("1000.9", 1000900),
    ] {
        assert_eq!(parse_mbps(text), Some(expected));
    }
    for text in [
        "",
        "-0.1",
        "6.1234",
        "1.",
        "4294967.296",
        "NaN",
        "5e1",
        "7.1.1",
    ] {
        assert_eq!(parse_mbps(text), None);
    }
}
#[test]
fn ui_modes_only_offer_supported_profiles() {
    use obs_multistream_settings::recommend::modes;
    assert_eq!(modes(Platform::Custom).count(), 0);
    assert_eq!(modes(Platform::YouTube).count(), 10);
    assert_eq!(
        modes(Platform::Chzzk)
            .map(|v| (v.height, v.fps))
            .collect::<Vec<_>>(),
        vec![(1080, 60), (1080, 30)]
    );
}

#[test]
fn plugin_limits_deduct_headroom_and_external_reservations_once() {
    use obs_multistream_settings::recommend::output_limits;
    let limits = output_limits("30", "6.160", "1").expect("exact decimal values");
    assert_eq!((limits.max_kbps, limits.max_video_sessions), (17_840, 1));
    assert_eq!(
        output_limits("10", "11", "0").expect("hold all").max_kbps,
        0
    );
    for invalid in [
        ("", "1", "1"),
        ("10", "1", "33"),
        ("1", "-1", "1"),
        ("5", "2", "1.0"),
    ] {
        assert!(output_limits(invalid.0, invalid.1, invalid.2).is_none());
    }
}

fn sample_program(
    width: u32,
    height: u32,
    fps_num: u32,
    fps_den: u32,
) -> obs_multistream_destinations::wire::ProgramFormat {
    obs_multistream_destinations::wire::ProgramFormat {
        width,
        height,
        fps_num,
        fps_den,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    }
}

#[test]
fn divisor_enforces_exact_rational_rates_and_u64_overflow_edges() {
    use obs_multistream_settings::recommend::divisor;

    // Unreduced ratios near u32::MAX must stay exact even when intermediate products exceed u32.
    for (num, den, at_60, at_30) in [
        (60, 1, Some(1), Some(2)),
        (30, 1, None, Some(1)),
        (60_000, 1_001, Some(1), Some(2)),
        (30_000, 1_001, None, Some(1)),
        (4_294_967_280, 71_582_788, Some(1), Some(2)),
        (4_294_920_000, 71_653_582, Some(1), Some(2)),
        (4_294_920_000, 35_826_791, Some(2), None),
    ] {
        let program = Some(sample_program(1920, 1080, num, den));
        assert_eq!(divisor(program, 1920, 1080, 60), at_60, "{num}/{den}");
        assert_eq!(divisor(program, 1920, 1080, 30), at_30, "{num}/{den}");
    }

    // Adversarial near-match and wrapping-u32 collision ratios must be rejected.
    for (num, den) in [
        (u32::MAX, 71_582_788),
        (44, 71_582_789),
        (u32::MAX, u32::MAX),
        (u32::MAX, 1),
        (60, u32::MAX),
        // Decimal approximations like 59.94 and 29.97 are not 60000/1001 or 30000/1001.
        (5_994, 100),
        (59_940, 1_000),
        (2_997, 100),
        (24, 1),
        (24_000, 1_001),
        (25, 1),
        (50, 1),
        (59, 1),
        (61, 1),
    ] {
        let unsupported = sample_program(1920, 1080, num, den);
        assert_eq!(divisor(Some(unsupported), 1920, 1080, 60), None);
        assert_eq!(divisor(Some(unsupported), 1920, 1080, 30), None);
    }

    for bad_fps in [0, 15, 24, 25, 50, 120] {
        for fps in [30, 60] {
            let p = Some(sample_program(1920, 1080, fps, 1));
            assert_eq!(divisor(p, 1920, 1080, bad_fps), None);
        }
    }
}

#[test]
fn divisor_and_project_mode_prevent_30_to_15_regression() {
    use obs_multistream_settings::recommend::{divisor, project_mode};

    let base = sample_base(Encoder::Nvenc);
    assert_eq!(base.fps_divisor, 2);

    // Projecting a 30 fps mode onto a 30 fps source must reset a previous divisor of two.
    for (num, den) in [(30, 1), (30_000, 1_001)] {
        let p = Some(sample_program(1920, 1080, num, den));
        assert_eq!(divisor(p, 1920, 1080, 15), None);
        for (platform, height) in [(Platform::Chzzk, 1080), (Platform::YouTube, 480)] {
            let mut expected = individual(platform, height, 30, &base).expect("allowed mode");
            expected.fps_divisor = 1;
            assert_eq!(project_mode(p, platform, height, 30, &base), Some(expected));
        }
        assert_eq!(project_mode(p, Platform::Chzzk, 1080, 60, &base), None);
    }
}

#[test]
fn ntsc_119_88_and_120_only_allow_60_fps_via_divisor_2() {
    use obs_multistream_settings::recommend::{divisor, project_mode, project_plan, suggestions};

    let base = sample_base(Encoder::Vaapi);
    let p120 = sample_program(1920, 1080, 120, 1);
    let p11988 = sample_program(1920, 1080, 120_000, 1_001);
    let bad_11988 = sample_program(1920, 1080, 11_988, 100);

    for program in [p120, p11988] {
        assert_eq!(divisor(Some(program), 1920, 1080, 60), Some(2));
        assert_eq!(divisor(Some(program), 1920, 1080, 30), None);

        assert_eq!(
            suggestions(Some(program), Platform::Chzzk)
                .map(|r| (r.height, r.fps))
                .collect::<Vec<_>>(),
            vec![(1080, 60)]
        );
        let mut yt_modes: Vec<_> = suggestions(Some(program), Platform::YouTube)
            .map(|r| (r.height, r.fps))
            .collect();
        yt_modes.sort_unstable();
        assert_eq!(yt_modes, vec![(720, 60), (1080, 60)]);

        let mut expected_plan =
            apply(Plan::Lower720, Platform::YouTube, &base).expect("youtube lower 720");
        expected_plan.fps_divisor = 2;
        assert_eq!(
            project_plan(Some(program), Plan::Lower720, Platform::YouTube, &base),
            Some(expected_plan)
        );

        let mut expected_mode =
            individual(Platform::YouTube, 1080, 60, &base).expect("youtube 1080p60");
        expected_mode.fps_divisor = 2;
        assert_eq!(
            project_mode(Some(program), Platform::YouTube, 1080, 60, &base),
            Some(expected_mode)
        );
        assert_eq!(
            project_mode(Some(program), Platform::YouTube, 1080, 30, &base),
            None
        );
    }

    assert_eq!(divisor(Some(bad_11988), 1920, 1080, 60), None);
    assert_eq!(suggestions(Some(bad_11988), Platform::Chzzk).count(), 0);
    assert_eq!(
        project_plan(Some(bad_11988), Plan::Native1080, Platform::Chzzk, &base),
        None
    );
}

#[test]
fn no_upscaling_dual_plan_requirements_and_unsupported_rules() {
    use obs_multistream_settings::recommend::{divisor, project_mode, project_plan, suggestions};

    let base = sample_base(Encoder::Nvenc);
    let main_base = sample_base(Encoder::Main);

    let p720 = sample_program(1280, 720, 60, 1);
    let ultrawide = sample_program(2560, 1080, 60, 1);
    let vertical = sample_program(1080, 1920, 60, 1);
    let p1080_30 = sample_program(1920, 1080, 30, 1);
    let p1080_60 = sample_program(1920, 1080, 60, 1);

    assert_eq!(divisor(Some(p720), 1920, 1080, 60), None);
    assert_eq!(divisor(Some(ultrawide), 1920, 1080, 60), Some(1));
    assert_eq!(divisor(Some(ultrawide), 2560, 1440, 60), None);
    assert_eq!(divisor(Some(vertical), 1280, 720, 60), None);
    assert_eq!(divisor(Some(vertical), 854, 480, 30), Some(2));

    assert_eq!(suggestions(Some(p720), Platform::Chzzk).count(), 0);
    let mut yt_720: Vec<_> = suggestions(Some(p720), Platform::YouTube)
        .map(|r| (r.height, r.fps))
        .collect();
    yt_720.sort_unstable();
    assert_eq!(yt_720, vec![(360, 30), (480, 30), (720, 30), (720, 60)]);

    assert_eq!(suggestions(Some(vertical), Platform::Chzzk).count(), 0);
    let mut yt_vertical: Vec<_> = suggestions(Some(vertical), Platform::YouTube)
        .map(|r| (r.height, r.fps))
        .collect();
    yt_vertical.sort_unstable();
    assert_eq!(yt_vertical, vec![(360, 30), (480, 30)]);

    // Dual plan cards require both CHZZK and YouTube profiles to fit the source.
    for plan in [Plan::Native1080, Plan::Lower720, Plan::Shared1080] {
        assert_eq!(
            project_plan(Some(p720), plan, Platform::YouTube, &base),
            None
        );
        assert_eq!(project_plan(Some(p720), plan, Platform::Chzzk, &base), None);
        assert_eq!(
            project_plan(Some(p1080_30), plan, Platform::YouTube, &base),
            None
        );
        assert_eq!(
            project_plan(Some(p1080_60), plan, Platform::Custom, &base),
            None
        );
        assert_eq!(
            project_plan(Some(p1080_60), plan, Platform::Chzzk, &main_base),
            None
        );
    }

    assert_eq!(suggestions(Some(p1080_60), Platform::Custom).count(), 0);
    assert_eq!(
        project_mode(Some(p1080_60), Platform::Chzzk, 720, 60, &base),
        None
    );
    assert_eq!(
        project_mode(Some(p1080_60), Platform::YouTube, 480, 60, &base),
        None
    );
    assert_eq!(
        project_mode(Some(p1080_60), Platform::Custom, 1080, 60, &base),
        None
    );
    assert_eq!(
        project_mode(Some(p1080_60), Platform::YouTube, 1080, 60, &main_base),
        None
    );
}

#[test]
fn rejects_unknown_program_zero_data_hdr_and_non_stereo_audio() {
    use obs_multistream_destinations::wire::ProgramFormat;
    use obs_multistream_settings::recommend::{divisor, project_mode, project_plan, suggestions};

    let base = sample_base(Encoder::Nvenc);

    let p = sample_program(1920, 1080, 60, 1);
    for bad in [
        None,
        Some(ProgramFormat { width: 0, ..p }),
        Some(ProgramFormat { height: 0, ..p }),
        Some(ProgramFormat { fps_num: 0, ..p }),
        Some(ProgramFormat { fps_den: 0, ..p }),
        Some(ProgramFormat {
            sample_rate: 0,
            ..p
        }),
        Some(ProgramFormat { channels: 0, ..p }),
        Some(ProgramFormat { channels: 1, ..p }),
        Some(ProgramFormat { channels: 6, ..p }),
        Some(ProgramFormat { hdr: true, ..p }),
    ] {
        assert_eq!(divisor(bad, 1920, 1080, 60), None);
        assert_eq!(suggestions(bad, Platform::Chzzk).count(), 0);
        assert_eq!(suggestions(bad, Platform::YouTube).count(), 0);
        assert_eq!(
            project_plan(bad, Plan::Native1080, Platform::YouTube, &base),
            None
        );
        assert_eq!(project_mode(bad, Platform::YouTube, 1080, 60, &base), None);
    }

    // Both 44.1 kHz and 48 kHz SDR stereo are supported and preserve track, device, and encoder.
    for sample_rate in [44_100, 48_000] {
        let valid = ProgramFormat {
            sample_rate,
            ..sample_program(1920, 1080, 60, 1)
        };
        let planned =
            project_plan(Some(valid), Plan::Shared1080, Platform::YouTube, &base).expect("plan");
        assert_eq!(planned.encoder, base.encoder);
        assert_eq!(planned.device, base.device);
        assert_eq!(planned.track, base.track);
        assert_eq!(planned.fps_divisor, 1);

        let projected =
            project_mode(Some(valid), Platform::Chzzk, 1080, 30, &base).expect("chzzk 1080p30");
        assert_eq!(projected.encoder, base.encoder);
        assert_eq!(projected.device, base.device);
        assert_eq!(projected.track, base.track);
        assert_eq!(projected.fps_divisor, 2);
    }
}

#[test]
fn missing_source_values_never_become_visible_zeroes_or_eligible_plans() {
    use obs_multistream_settings::recommend::{Budget, program_data};
    let full = sample_program(1920, 1080, 60_000, 1_001);
    let budget = Budget::parse("40", "6.16", "2").expect("valid budget");
    assert_eq!(program_data(Some(full)), Some(full));
    assert_eq!(budget.preferred(Some(full)), Some(Plan::Native1080));
    assert!(
        budget
            .preferred(Some(sample_program(1280, 720, 60, 1)))
            .is_none()
    );
    for source in [
        None,
        Some(sample_program(0, 1080, 30, 1)),
        Some(sample_program(1920, 1080, 30, 0)),
    ] {
        assert_eq!(program_data(source), None);
        assert_eq!(budget.preferred(source), None);
    }
}

#[test]
fn cime_direct_modes_check_source_gpu_and_leave_credentials_and_audio_routing_alone() {
    use obs_multistream_destinations::NvencTuning;
    use obs_multistream_settings::recommend::{CimeMode, project_cime, project_plan};
    let mut settings = sample_base(Encoder::Nvenc);
    settings.b_frames = 1;
    settings.device = Some(format!("nv-{}", "a".repeat(64)));
    let live = Some(sample_program(3840, 2160, 60_000, 1001));
    let hw = [Encoder::Nvenc];
    let premium = project_cime(live, CimeMode::Premium, &settings, &hw).expect("direct");
    assert_eq!(
        (
            premium.width,
            premium.height,
            premium.video_kbps,
            premium.audio_kbps,
            premium.keyframe_sec,
            premium.b_frames
        ),
        (1920, 1080, 8500, 320, 1, 1)
    );
    assert_eq!(
        (premium.device, premium.track),
        (settings.device.clone(), 3)
    );
    for (mode, kbps, tuning, b) in [
        (CimeMode::UhdStable, 25000, NvencTuning::P5, 0),
        (CimeMode::UhdBalanced, 28000, NvencTuning::P6, 2),
        (CimeMode::UhdQuality, 32000, NvencTuning::P6, 2),
        (CimeMode::UhdMax, 35000, NvencTuning::P6, 2),
    ] {
        let plan = project_cime(live, mode, &settings, &hw).expect("supported UHD");
        assert_eq!(
            (
                plan.width,
                plan.height,
                plan.video_kbps,
                plan.audio_kbps,
                plan.nvenc_tuning,
                plan.b_frames
            ),
            (3840, 2160, kbps, 320, tuning, b)
        );
        assert_eq!(
            (plan.fps_divisor, plan.track, &plan.device),
            (1, 3, &settings.device)
        );
        assert!(project_cime(live, mode, &settings, &[]).is_none());
        assert!(
            project_cime(
                live,
                mode,
                &Encoding {
                    encoder: Encoder::Amf,
                    ..Default::default()
                },
                &hw
            )
            .is_none()
        );
        for invalid in [
            sample_program(4096, 2160, 60, 1),
            sample_program(1920, 1080, 60, 1),
            sample_program(3840, 2160, 30, 1),
        ] {
            assert!(project_cime(Some(invalid), mode, &settings, &hw).is_none());
        }
    }
    assert!(project_plan(live, Plan::Native1080, Platform::Cime, &settings).is_none());
    assert!(individual(Platform::Cime, 1080, 60, &settings).is_none());
}

#[test]
fn twitch_matches_only_documented_rates_without_replacing_the_device_or_audio_route() {
    use obs_multistream_destinations::NvencTuning;
    use obs_multistream_settings::recommend::{
        TWITCH_RTMPS_SERVER, project_mode, project_plan, suggestions,
    };
    let base = sample_base(Encoder::Nvenc);
    assert_eq!(
        TWITCH_RTMPS_SERVER,
        "rtmps://ingest.global-contribute.live-video.net/app"
    );
    for (num, den, rates) in [
        (50, 1, vec![50, 25]),
        (100, 2, vec![50, 25]),
        (25, 1, vec![25]),
        (100, 1, vec![50]),
        (60, 1, vec![60, 30]),
        (60_000, 1_001, vec![60, 30]),
        (120, 1, vec![60]),
        (30_000, 1_001, vec![30]),
        (50_000, 1_001, vec![]),
        (24, 1, vec![]),
        (48, 1, vec![]),
        (144, 1, vec![]),
    ] {
        let program = Some(sample_program(1920, 1080, num, den));
        let choices = suggestions(program, Platform::Twitch).collect::<Vec<_>>();
        assert_eq!(
            choices.iter().map(|r| r.fps).collect::<Vec<_>>(),
            rates.repeat(2)
        );
        for mode in choices {
            let proposed = project_mode(program, Platform::Twitch, mode.height, mode.fps, &base)
                .expect("listed Twitch output");
            assert_eq!(proposed.track, base.track);
            assert_eq!(proposed.encoder, base.encoder);
            assert_eq!(proposed.device, base.device);
            assert_eq!(proposed.nvenc_tuning, NvencTuning::P5);
            assert_eq!(proposed.audio_kbps, 96);
            assert_eq!(proposed.video_kbps, mode.video_kbps);
            let actual = u64::from(mode.fps) * u64::from(den) * u64::from(proposed.fps_divisor);
            assert!(actual == u64::from(num) || actual * 1000 == u64::from(num) * 1001);
        }
        assert!(project_plan(program, Plan::Native1080, Platform::Twitch, &base).is_none());
    }
    for peer in [Platform::Chzzk, Platform::YouTube, Platform::Cime] {
        assert_eq!(
            suggestions(Some(sample_program(1920, 1080, 50, 1)), peer).count(),
            0
        );
    }
    let program = Some(sample_program(1280, 720, 60, 1));
    assert!(project_mode(program, Platform::Twitch, 1080, 60, &base).is_none());
    let mut other = sample_base(Encoder::Qsv);
    other.device = None;
    let mode = project_mode(program, Platform::Twitch, 720, 60, &other).expect("QSV");
    assert_eq!(mode.encoder, Encoder::Qsv);
    assert_eq!(mode.nvenc_tuning, NvencTuning::Standard);
    assert!(individual(Platform::Twitch, 720, 60, &sample_base(Encoder::Main)).is_none());
}
