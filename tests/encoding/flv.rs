use obs_multistream_encoding::domain::flv::{PacketKind, Timeline, make_tag};
#[test]
fn decode_time_is_relative_and_composition_time_keeps_negative_offsets() {
    let mut clock = Timeline::default();
    assert_eq!(clock.timestamp(-66_666), 0);
    assert_eq!(clock.timestamp(-33_333), 33);
    assert_eq!(clock.timestamp(0), 66);
    assert_eq!(clock.timestamp(1_000_000), 1066);
    let mut out = Vec::new();
    assert!(make_tag(
        &mut out,
        PacketKind::Video {
            key: false,
            offset_ms: -33
        },
        &[1, 3, 4]
    ));
    assert_eq!(out, [0x27, 1, 0xff, 0xff, 0xdf, 1, 3, 4]);
    assert!(make_tag(
        &mut out,
        PacketKind::Video {
            key: true,
            offset_ms: 150
        },
        &[5]
    ));
    assert_eq!(out, [0x17, 1, 0, 0, 150, 5]);
}

#[test]
fn headers_use_sequence_markers_and_reuse_the_output_buffer() {
    let mut out = Vec::with_capacity(80);
    let ptr = out.as_ptr();
    assert!(make_tag(&mut out, PacketKind::VideoHeader, &[1, 2, 3]));
    assert_eq!(out, [0x17, 0, 0, 0, 0, 1, 2, 3]);
    assert!(make_tag(&mut out, PacketKind::AudioHeader, &[0x12, 0x10]));
    assert_eq!(out, [0xaf, 0, 0x12, 0x10]);
    assert!(make_tag(&mut out, PacketKind::Audio, &[10, 9]));
    assert_eq!(out, [0xaf, 1, 10, 9]);
    assert_eq!(out.as_ptr(), ptr);
    assert!(!make_tag(
        &mut out,
        PacketKind::Video {
            key: false,
            offset_ms: 8_388_608
        },
        &[1]
    ));
    assert!(out.is_empty());
    assert!(!make_tag(&mut out, PacketKind::Audio, &[]));
}

#[test]
fn long_running_flv_uses_the_extended_timestamp_and_wraps_only_at_32_bits() {
    let mut timeline = Timeline::default();
    let start_us = -66_666_i64;
    assert_eq!(timeline.timestamp(start_us), 0);
    for millis in [
        0x00ff_fffe_u32,
        0x00ff_ffff,
        0x0100_0000,
        28_800_000,
        u32::MAX,
    ] {
        assert_eq!(
            timeline.timestamp(start_us + i64::from(millis) * 1_000),
            millis
        );
    }
    let rollover = start_us + (1_i64 << 32) * 1_000;
    assert_eq!(timeline.timestamp(rollover), 0);
    assert_eq!(timeline.timestamp(rollover + 33_999), 33);
}

#[test]
fn video_pts_stays_jitter_free_for_30fps_b_frame_gop() {
    const TIMEBASE_DEN: i32 = 30;
    // Decode-order (dts, pts) ticks for a 30 fps IBBPBBP sequence with negative initial DTS.
    let decode_order = [
        (-2_i64, 0_i64),
        (-1, 3),
        (0, 1),
        (1, 2),
        (2, 6),
        (3, 4),
        (4, 5),
        (5, 9),
    ];
    let expected = [
        (0_u32, 66_i32),
        (33, 133),
        (66, 33),
        (99, 34),
        (133, 133),
        (166, 33),
        (199, 34),
        (233, 133),
    ];

    let mut video_timeline = Timeline::default();
    let mut reference_dts_timeline = Timeline::default();
    let mut presentation_times = Vec::new();
    for ((dts, pts), (expected_dts, expected_offset)) in decode_order.into_iter().zip(expected) {
        let usec = dts * 1_000_000 / i64::from(TIMEBASE_DEN);
        let actual = video_timeline.video_timestamp(usec, pts, dts, TIMEBASE_DEN);
        assert_eq!(actual, Some((expected_dts, expected_offset)));
        if let Some((time, offset)) = actual {
            assert_eq!(time, reference_dts_timeline.timestamp(usec));
            presentation_times.push(i64::from(time) + i64::from(offset));
        }
    }
    presentation_times.sort_unstable();
    // A stream stopped after a reference frame may not deliver its trailing B-frames.
    // Three 30 fps ticks must still span precisely 100 ms on the wire.
    assert_eq!(presentation_times, [66, 99, 133, 166, 199, 233, 266, 366]);
}

#[test]
fn video_timestamp_preserves_audio_clock_and_negative_composition_offsets() {
    let mut timeline = Timeline::default();
    assert_eq!(timeline.video_timestamp(-66_666, 0, -2, 30), Some((0, 66)));
    // Interleaved audio must continue using the same origin and millisecond rounding.
    assert_eq!(timeline.timestamp(-43_444), 23);
    assert_eq!(timeline.video_timestamp(0, -1, 0, 30), Some((66, -33)));

    // Negative relative PTS microseconds must floor via div_euclid rather than truncate toward zero.
    let mut negative_pts_timeline = Timeline::default();
    assert_eq!(
        negative_pts_timeline.video_timestamp(0, -1, 0, 30),
        Some((0, -34))
    );
}

#[test]
fn video_timestamp_keeps_unwrapped_offset_across_32bit_wraparound() {
    const TIMEBASE_DEN: i32 = 30;
    let mut timeline = Timeline::default();
    let origin_dts = -2_i64;
    let origin_usec = origin_dts * 1_000_000 / i64::from(TIMEBASE_DEN);
    assert_eq!(
        timeline.video_timestamp(origin_usec, 0, origin_dts, TIMEBASE_DEN),
        Some((0, 66))
    );

    // PTS crosses the 32-bit boundary while DTS is still 29 ms below u32::MAX.
    let pre_wrap_dts = 128_849_016_i64;
    let pre_wrap_usec = pre_wrap_dts * 1_000_000 / i64::from(TIMEBASE_DEN);
    assert_eq!(
        timeline.video_timestamp(pre_wrap_usec, pre_wrap_dts + 4, pre_wrap_dts, TIMEBASE_DEN),
        Some((u32::MAX - 29, 133))
    );

    // After rollover, only the wire timestamp wraps and the offset stays at 133 ms.
    let post_wrap_dts = 128_849_018_i64;
    let post_wrap_usec = post_wrap_dts * 1_000_000 / i64::from(TIMEBASE_DEN);
    assert_eq!(
        timeline.video_timestamp(
            post_wrap_usec,
            post_wrap_dts + 4,
            post_wrap_dts,
            TIMEBASE_DEN
        ),
        Some((37, 133))
    );
}

#[test]
fn video_timestamp_rejects_invalid_timebase_without_locking_origin() {
    let mut timeline = Timeline::default();
    assert_eq!(timeline.video_timestamp(100_000, 1, 0, 0), None);
    assert_eq!(timeline.video_timestamp(100_000, 1, 0, -30), None);
    // A rejected first packet must not have initialized the timeline origin.
    assert_eq!(timeline.video_timestamp(-66_666, 0, -2, 30), Some((0, 66)));
}

#[test]
fn a_late_video_header_uses_the_same_origin_as_the_first_audio_packet() {
    let mut timeline = Timeline::default();
    assert_eq!(timeline.timestamp(0), 0);
    assert_eq!(timeline.video_timestamp(-66_666, 0, -2, 30), Some((0, 0)));
    assert_eq!(timeline.video_timestamp(-33_333, 3, -1, 30), Some((0, 100)));
}

#[test]
fn fractional_obs_clocks_and_divisors_keep_a_single_time_origin() {
    for (step, den) in [
        (1_i64, 30),
        (1001, 30000),
        (1001, 60000),
        (2002, 60000),
        (2, 50),
    ] {
        let ticks_to_us = |n: i64| n * 1_000_000 / i64::from(den);
        let mut timeline = Timeline::default();
        let origin = ticks_to_us(-2 * step);
        for frame in 0..300 {
            // OBS advances the packet tick value by timebase_num, including a frame rate divisor.
            let dts = (frame - 2) * step;
            let pts = if frame == 0 {
                0
            } else if frame % 3 == 1 {
                (frame + 2) * step
            } else {
                (frame - 1) * step
            };
            let time = timeline.video_timestamp(ticks_to_us(dts), pts, dts, den);
            assert_eq!(
                time.map(|(wire, offset)| i64::from(wire) + i64::from(offset)),
                Some((ticks_to_us(pts) - origin) / 1000)
            );
        }
    }
}

#[test]
fn invalid_signed_flv_fields_fail_before_binding_the_clock() {
    let mut timeline = Timeline::default();
    assert_eq!(timeline.video_timestamp(0, i64::MAX, i64::MIN, 1), None);
    assert_eq!(timeline.video_timestamp(0, 8_388_608, 0, 1_000), None);
    assert_eq!(timeline.video_timestamp(0, -8_388_609, 0, 1_000), None);
    assert_eq!(timeline.timestamp(999_000), 0);
}
