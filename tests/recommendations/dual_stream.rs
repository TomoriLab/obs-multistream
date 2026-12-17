#![allow(clippy::expect_used)]

use obs_multistream_recommendations::{Decision, chzzk_youtube_60fps};

#[test]
fn platform_profiles_prefer_the_highest_quality_that_fits() {
    let reserved = 6_160;
    assert_eq!(
        chzzk_youtube_60fps(40_000, reserved, 2),
        Decision::Both1080p
    );
    assert_eq!(
        chzzk_youtube_60fps(30_000, reserved, 2),
        Decision::YouTube720p
    );
    assert_eq!(chzzk_youtube_60fps(25_000, reserved, 2), Decision::Hold);
}

#[test]
fn sharing_requires_review_even_when_bandwidth_is_ample() {
    assert_eq!(
        chzzk_youtube_60fps(40_000, 6_160, 1),
        Decision::ReviewSharedVideo
    );
    assert_eq!(chzzk_youtube_60fps(40_000, 6_160, 0), Decision::Hold);
}

#[test]
fn keep_twenty_percent_headroom_and_include_both_audio_tracks() {
    for (upload, expected) in [
        (39_350, Decision::Both1080p),
        (39_349, Decision::YouTube720p),
        (28_100, Decision::YouTube720p),
        (28_099, Decision::Hold),
    ] {
        assert_eq!(chzzk_youtube_60fps(upload, 6_160, 2), expected);
    }
}

#[test]
fn extreme_rates_cannot_wrap_or_create_capacity() {
    assert_eq!(chzzk_youtube_60fps(u32::MAX, 0, 2), Decision::Both1080p);
    assert_eq!(chzzk_youtube_60fps(0, u32::MAX, 2), Decision::Hold);
    assert_eq!(chzzk_youtube_60fps(28_099, 6_160, 1), Decision::Hold);
}

#[test]
fn shared_scenarios_match_the_platform_guide() {
    let cases = include_str!(concat!(
        env!("OBS_MULTISTREAM_FIXTURES"),
        "/dual-stream.tsv"
    ));
    let mut checked = 0;
    for row in cases
        .lines()
        .filter(|row| !row.starts_with('#') && !row.is_empty())
    {
        let mut fields = row.split('\t');
        let upload = fields.next().expect("upload").parse().expect("upload kbps");
        let reserved = fields
            .next()
            .expect("reserved")
            .parse()
            .expect("reserved kbps");
        let sessions = fields
            .next()
            .expect("sessions")
            .parse()
            .expect("free sessions");
        let expected = fields.next().expect("expected decision");
        assert!(fields.next().is_none());
        assert_eq!(
            format!("{:?}", chzzk_youtube_60fps(upload, reserved, sessions)),
            expected,
            "{row}"
        );
        checked += 1;
    }
    assert!(checked > 0);
}
