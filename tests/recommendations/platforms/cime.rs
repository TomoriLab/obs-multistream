use std::collections::HashSet;

use obs_multistream_recommendations::domain::{
    platforms::cime::{CimeMode, CimeStandard},
    rendition::Rendition,
};

const PREMIUM_RENDITION: Rendition = CimeMode::Premium.rendition();
const UHD_MAX_BUDGET: u32 = CimeMode::UhdMax.media_budget_kbps();

#[test]
fn standard_metadata_exposes_adaptive_ivs_contract_without_fixed_video_bitrate() {
    let standard = CimeStandard::OFFICIAL;
    assert_eq!(standard.max_width, 1920);
    assert_eq!(standard.max_height, 1080);
    assert_eq!(standard.max_fps, 60);
    assert_eq!(standard.keyframe_sec, 1);
    assert_eq!(standard.max_audio_kbps, 160);
    assert!(standard.uses_ivs_multitrack);
}

#[test]
fn direct_modes_match_documented_cbr_renditions() {
    assert_eq!(
        PREMIUM_RENDITION,
        Rendition {
            width: 1920,
            height: 1080,
            fps: 60,
            video_kbps: 8_500,
            audio_kbps: 320,
            keyframe_sec: 1,
            b_frames: 2,
        }
    );
    assert!(CimeMode::Premium.preserves_caller_b_frames());
    assert_eq!(CimeMode::AUDIO_SAMPLE_RATE_HZ, 48_000);

    let expected_uhd = [
        (CimeMode::UhdStable, 25_000, 0),
        (CimeMode::UhdBalanced, 28_000, 2),
        (CimeMode::UhdQuality, 32_000, 2),
        (CimeMode::UhdMax, 35_000, 2),
    ];

    for (mode, video_kbps, b_frames) in expected_uhd {
        assert!(!mode.preserves_caller_b_frames());
        assert!(mode.is_uhd());
        assert_eq!(
            mode.rendition(),
            Rendition {
                width: 3840,
                height: 2160,
                fps: 60,
                video_kbps,
                audio_kbps: 320,
                keyframe_sec: 1,
                b_frames,
            }
        );
    }

    assert_eq!(
        CimeMode::UhdMax.rendition().video_kbps,
        CimeMode::MAX_UHD_VIDEO_KBPS
    );
    assert_eq!(UHD_MAX_BUDGET, 35_320);
}

#[test]
fn media_budget_and_advisory_line_floor_stay_separate() {
    assert_eq!(CimeMode::Premium.media_budget_kbps(), 8_820);
    assert_eq!(CimeMode::Premium.guide_min_symmetric_line_mbps(), None);
    assert_eq!(
        CimeMode::UhdStable.guide_min_symmetric_line_mbps(),
        Some(500)
    );

    // A 36 Mbps media budget admits UhdMax even without enforcing the 500 Mbps line guideline.
    assert!(CimeMode::UhdMax.fits_media_budget(36_000));
    assert!(!CimeMode::UhdMax.fits_media_budget(35_319));
    assert_eq!(CimeMode::highest_for_media_budget(8_819), None);
    assert_eq!(
        CimeMode::highest_for_media_budget(8_820),
        Some(CimeMode::Premium)
    );
    assert_eq!(
        CimeMode::highest_for_media_budget(28_320),
        Some(CimeMode::UhdBalanced)
    );
    assert_eq!(
        CimeMode::highest_for_media_budget(35_320),
        Some(CimeMode::UhdMax)
    );

    let mut previous_budget = 0;
    let mut unique_modes = HashSet::new();
    for mode in CimeMode::ALL {
        let budget = mode.media_budget_kbps();
        assert!(budget > previous_budget);
        previous_budget = budget;
        assert!(unique_modes.insert(mode));
    }
    assert_eq!(unique_modes.len(), 5);
}
