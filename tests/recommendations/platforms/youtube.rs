use obs_multistream_recommendations::domain::platforms::youtube::{
    YOUTUBE_H264_RULES, youtube, youtube_kbps,
};

#[test]
fn youtube_catalogue_satisfies_structural_invariants() {
    assert_eq!(YOUTUBE_H264_RULES.len(), 10);

    for (idx, rule) in YOUTUBE_H264_RULES.iter().enumerate() {
        let r = rule.rendition;
        assert!(r.width > r.height && r.height >= 360);
        assert!(matches!(r.fps, 30 | 60));
        assert!(rule.min_kbps > 0 && rule.min_kbps <= r.video_kbps);
        assert_eq!((r.audio_kbps, r.keyframe_sec, r.b_frames), (128, 2, 2));

        // Every (height, fps) key in the official catalogue must be unique.
        for other in YOUTUBE_H264_RULES.iter().skip(idx + 1) {
            assert_ne!(
                (r.height, r.fps),
                (other.rendition.height, other.rendition.fps)
            );
        }
    }
}

#[test]
fn youtube_table_matches_official_h264_entries() {
    let cases = [
        (2160, 60, (14_000, 50_000)),
        (2160, 30, (11_000, 42_000)),
        (1440, 60, (8_000, 34_000)),
        (1440, 30, (7_000, 21_000)),
        (1080, 60, (6_000, 17_000)),
        (1080, 30, (5_000, 14_000)),
        (720, 60, (3_000, 8_000)),
        (720, 30, (3_000, 8_000)),
        (480, 30, (400, 4_000)),
        (360, 30, (400, 4_000)),
    ];
    for (height, fps, rates) in cases {
        assert_eq!(youtube_kbps(height, fps), Some(rates));
    }
    for (height, fps) in [(480, 60), (360, 60), (1080, 24), (900, 60)] {
        assert_eq!(youtube_kbps(height, fps), None);
    }
}

#[test]
fn unsupported_rates_are_not_interpolated() {
    assert!(youtube(1080, 24).is_none());
    assert_eq!(
        youtube(1080, 60),
        obs_multistream_recommendations::youtube(1080, 60)
    );
    assert_eq!(
        youtube(1080, 60),
        obs_multistream_recommendations::domain::profiles::youtube(1080, 60)
    );
}
