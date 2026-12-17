use obs_multistream_recommendations::domain::{
    platforms::chzzk::{CHZZK_1080P, CHZZK_H264_RULES, chzzk},
    rendition::Rendition,
};

#[test]
fn only_the_two_documented_modes_are_available() {
    assert!(chzzk(720, 60).is_none());
    assert!(chzzk(1080, 59).is_none());
    assert_eq!(chzzk(1080, 30).map(|r| r.fps), Some(30));
    assert_eq!(chzzk(1080, 60), Some(CHZZK_1080P));
    assert_eq!(CHZZK_H264_RULES.len(), 2);
    for mode in CHZZK_H264_RULES {
        let expected = Rendition {
            width: 1920,
            height: 1080,
            fps: mode.fps,
            video_kbps: 8000,
            audio_kbps: 192,
            keyframe_sec: 1,
            b_frames: 0,
        };
        assert_eq!(mode, expected);
        assert_eq!(
            obs_multistream_recommendations::chzzk(1080, mode.fps),
            Some(expected)
        );
        assert_eq!(
            obs_multistream_recommendations::domain::profiles::chzzk(1080, mode.fps),
            Some(expected)
        );
    }
}
