#![allow(clippy::expect_used)]
use super::*;
use obs_multistream_destinations::{Encoding, NvencTuning};

unsafe extern "C" {
    fn obs_data_get_bool(settings: *mut sys::Data, key: *const std::ffi::c_char) -> bool;
}

#[test]
fn nvenc_profiles_have_distinct_hardware_settings_before_capture() {
    for (quality, preset, tuning, multipass, lookahead, b_frames) in [
        (NvencTuning::P5, c"p5", c"hq", c"disabled", false, 0),
        (NvencTuning::P6, c"p6", c"hq", c"qres", true, 2),
        (NvencTuning::Standard, c"p4", c"ull", c"disabled", false, 0),
    ] {
        let settings = Encoding {
            encoder: Encoder::Nvenc,
            nvenc_tuning: quality,
            keyframe_sec: 1,
            b_frames,
            ..Encoding::default()
        };
        let route = Plan::resolve(&Target::default(), &settings, &[Encoder::Nvenc], 1)
            .expect("resolve")
            .pool()
            .expect("pool");
        let value = video_settings(&route.video, None).expect("NVENC settings");
        // SAFETY: The Data wrapper holds a strong settings reference for each synchronous getter.
        unsafe {
            for (key, expected) in [
                (c"preset", preset),
                (c"tune", tuning),
                (c"multipass", multipass),
                (c"profile", c"high"),
                (c"rate_control", c"cbr"),
            ] {
                let actual = sys::obs_data_get_string(value.ptr(), key.as_ptr());
                assert!(!actual.is_null());
                assert_eq!(CStr::from_ptr(actual), expected);
            }
            assert_eq!(
                obs_data_get_bool(value.ptr(), c"lookahead".as_ptr()),
                lookahead
            );
            assert!(!obs_data_get_bool(
                value.ptr(),
                c"adaptive_quantization".as_ptr()
            ));
            assert_eq!(
                sys::obs_data_get_int(value.ptr(), c"bf".as_ptr()),
                i64::from(b_frames)
            );
        }
    }
}
