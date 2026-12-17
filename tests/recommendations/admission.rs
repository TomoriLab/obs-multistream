use obs_multistream_recommendations::{
    CHZZK_1080P, Decision, Plan, affordable, available_kbps, chzzk_youtube_60fps,
};

#[test]
fn plan_costs_and_renditions_stay_consistent() {
    let plans = [Plan::Native1080, Plan::Lower720, Plan::Shared1080];
    for plan in plans {
        let cz = plan.chzzk();
        let yt = plan.youtube();
        assert_eq!(cz, CHZZK_1080P);
        assert_eq!(
            plan.additional_kbps(),
            cz.video_kbps + cz.audio_kbps + yt.video_kbps + yt.audio_kbps
        );
    }

    assert_eq!(Plan::Native1080.required_video_sessions(), 2);
    assert_eq!(Plan::Lower720.required_video_sessions(), 2);
    assert_eq!(Plan::Shared1080.required_video_sessions(), 1);

    // Shared1080 must align video GOP/B-frames with CHZZK to share one encoder.
    let shared_yt = Plan::Shared1080.youtube();
    assert_eq!(
        (
            shared_yt.width,
            shared_yt.height,
            shared_yt.video_kbps,
            shared_yt.keyframe_sec,
            shared_yt.b_frames
        ),
        (
            CHZZK_1080P.width,
            CHZZK_1080P.height,
            CHZZK_1080P.video_kbps,
            CHZZK_1080P.keyframe_sec,
            CHZZK_1080P.b_frames
        )
    );
}

#[test]
fn fits_matches_admission_wrapper_and_is_monotonic() {
    let uploads = [
        0,
        20_399,
        20_400,
        28_099,
        28_100,
        31_649,
        31_650,
        39_349,
        39_350,
        u32::MAX,
    ];
    let reserved = [0, 1, 6_160, 20_000, u32::MAX];
    let sessions = [0_u8, 1, 2, 3, u8::MAX];

    for upload in uploads {
        for res in reserved {
            for sess in sessions {
                let expected = if Plan::Native1080.fits(upload, res, sess) {
                    Decision::Both1080p
                } else if Plan::Lower720.fits(upload, res, sess) {
                    Decision::YouTube720p
                } else if Plan::Shared1080.fits(upload, res, sess) {
                    Decision::ReviewSharedVideo
                } else {
                    Decision::Hold
                };
                assert_eq!(chzzk_youtube_60fps(upload, res, sess), expected);

                // Monotonicity: more upload, less reserved, or more sessions never revokes fit.
                for plan in [Plan::Native1080, Plan::Lower720, Plan::Shared1080] {
                    if plan.fits(upload, res, sess) {
                        assert!(plan.fits(upload.saturating_add(1), res, sess));
                        assert!(plan.fits(upload, res.saturating_sub(1), sess));
                        assert!(plan.fits(upload, res, sess.saturating_add(1)));
                    }
                }
            }
        }
    }
}

#[test]
fn affordable_maps_admission_outcomes_and_plan_costs() {
    assert_eq!(affordable(40_000, 6_160, 2), Some(Plan::Native1080));
    assert_eq!(affordable(30_000, 6_160, 2), Some(Plan::Lower720));
    assert_eq!(affordable(30_000, 6_160, 1), Some(Plan::Shared1080));
    assert_eq!(affordable(25_000, 6_160, 2), None);
    assert_eq!(affordable(40_000, 6_160, 0), None);
    assert_eq!(Plan::Native1080.required_video_sessions(), 2);
    assert_eq!(Plan::Lower720.required_video_sessions(), 2);
    assert_eq!(Plan::Shared1080.required_video_sessions(), 1);
    assert_eq!(Plan::Native1080.additional_kbps(), 25_320);
    assert_eq!(Plan::Lower720.additional_kbps(), 16_320);
    assert_eq!(Plan::Shared1080.additional_kbps(), 16_320);
}

#[test]
fn budget_never_counts_reserved_traffic_twice_or_rounds_up() {
    for (upload, reserved, expected) in [
        (40_000, 6_160, 25_840),
        (30_000, 6_160, 17_840),
        (25_000, 6_160, 13_840),
        (9, 1, 6),
        (0, u32::MAX, 0),
        (u32::MAX, 0, 3_435_973_836),
    ] {
        assert_eq!(available_kbps(upload, reserved), expected);
    }
}
