use obs_multistream_recommendations::domain::platforms::twitch as twitch_domain;
use obs_multistream_recommendations::{TWITCH_H264_RULES, TWITCH_MAX_AUDIO_KBPS, twitch};

#[test]
fn twitch_catalogue_satisfies_structural_invariants() {
    assert_eq!(TWITCH_H264_RULES.len(), 8);
    assert_eq!(TWITCH_MAX_AUDIO_KBPS, 160);
    assert_eq!(
        twitch_domain::TWITCH_RTMPS_SERVER,
        "rtmps://ingest.global-contribute.live-video.net/app"
    );

    for (idx, rendition) in TWITCH_H264_RULES.iter().enumerate() {
        assert!(rendition.width > rendition.height);
        assert!(matches!(rendition.height, 720 | 1080));
        assert!(matches!(rendition.fps, 25 | 30 | 50 | 60));
        assert!((3_000..=6_000).contains(&rendition.video_kbps));
        assert_eq!(rendition.audio_kbps, 96);
        assert!(rendition.audio_kbps <= TWITCH_MAX_AUDIO_KBPS);
        assert_eq!((rendition.keyframe_sec, rendition.b_frames), (2, 2));

        // Every (height, fps) key in the official catalogue must be unique.
        for other in TWITCH_H264_RULES.iter().skip(idx + 1) {
            assert_ne!((rendition.height, rendition.fps), (other.height, other.fps));
        }
    }
}

#[test]
fn twitch_table_preserves_order_tier_limits_and_totals() {
    let expected = [
        (1920, 1080, 60, 6_000, 6_096),
        (1920, 1080, 50, 6_000, 6_096),
        (1920, 1080, 30, 4_500, 4_596),
        (1920, 1080, 25, 4_500, 4_596),
        (1280, 720, 60, 4_500, 4_596),
        (1280, 720, 50, 4_500, 4_596),
        (1280, 720, 30, 3_000, 3_096),
        (1280, 720, 25, 3_000, 3_096),
    ];

    assert_eq!(TWITCH_H264_RULES.len(), expected.len());
    for (rendition, (width, height, fps, video_kbps, total_kbps)) in
        TWITCH_H264_RULES.into_iter().zip(expected)
    {
        assert_eq!(rendition.width, width);
        assert_eq!(rendition.height, height);
        assert_eq!(rendition.fps, fps);
        assert_eq!(rendition.video_kbps, video_kbps);
        assert_eq!(rendition.total_kbps(), total_kbps);
    }
}

#[test]
fn twitch_lookup_is_source_independent_for_all_tiers() {
    assert_eq!(TWITCH_H264_RULES, twitch_domain::TWITCH_H264_RULES);
    assert_eq!(TWITCH_MAX_AUDIO_KBPS, twitch_domain::TWITCH_MAX_AUDIO_KBPS);

    for expected in TWITCH_H264_RULES {
        let from_root = twitch(expected.height, expected.fps);
        let from_domain = twitch_domain::twitch(expected.height, expected.fps);
        assert_eq!(from_root, Some(expected));
        assert_eq!(from_root, from_domain);
    }
}

#[test]
fn twitch_rejects_invalid_resolutions_and_framerates() {
    let unsupported = [
        (2160, 60),
        (1440, 60),
        (1080, 120),
        (1080, 48),
        (1080, 24),
        (1080, 0),
        (936, 60),
        (900, 60),
        (864, 60),
        (720, 24),
        (720, 0),
        (480, 30),
        (360, 30),
        (0, 60),
    ];

    for (height, fps) in unsupported {
        assert_eq!(twitch(height, fps), None);
        assert_eq!(twitch_domain::twitch(height, fps), None);
    }
}
