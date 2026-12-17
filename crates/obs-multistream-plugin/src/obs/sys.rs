//! Narrow libobs 33 C ABI. No C structures are instantiated or interpreted in Rust.
use std::ffi::{c_char, c_int, c_void};

macro_rules! opaque {
    ($($name:ident),*) => {$(
        #[repr(C)]
        pub struct $name { _opaque: [u8; 0] }
    )*}
}
opaque!(Data, Output, Encoder, Signals, Call, Video, Audio);
pub type Callback = unsafe extern "C" fn(*mut c_void, *mut Call);

unsafe extern "C" {
    pub fn obs_get_locale() -> *const c_char;
    pub fn obs_frontend_get_current_profile_path() -> *mut c_char;
    pub fn obs_frontend_get_streaming_output() -> *mut Output;
    pub fn obs_frontend_streaming_active() -> bool;
    pub fn obs_module_get_config_path(module: *mut c_void, file: *const c_char) -> *mut c_char;
    pub fn obs_get_module_binary_path(module: *mut c_void) -> *const c_char;
    pub fn bfree(data: *mut c_void);

    pub fn obs_encoder_get_settings(encoder: *const Encoder) -> *mut Data;
    pub fn obs_data_get_int(settings: *mut Data, key: *const c_char) -> i64;
    pub fn obs_data_get_string(settings: *mut Data, key: *const c_char) -> *const c_char;
    pub fn obs_data_create() -> *mut Data;
    pub fn obs_data_release(settings: *mut Data);
    pub fn obs_data_set_string(settings: *mut Data, key: *const c_char, value: *const c_char);
    pub fn obs_data_set_int(settings: *mut Data, key: *const c_char, value: i64);
    pub fn obs_data_set_bool(settings: *mut Data, key: *const c_char, value: bool);

    pub fn obs_get_encoder_caps(id: *const c_char) -> u32;
    pub fn obs_get_encoder_codec(id: *const c_char) -> *const c_char;
    pub fn obs_encoder_get_codec(encoder: *const Encoder) -> *const c_char;
    pub fn obs_encoder_get_id(encoder: *const Encoder) -> *const c_char;
    pub fn obs_encoder_get_ref(encoder: *mut Encoder) -> *mut Encoder;
    pub fn obs_encoder_active(encoder: *const Encoder) -> bool;
    pub fn obs_encoder_release(encoder: *mut Encoder);
    pub fn obs_video_encoder_create(
        id: *const c_char,
        name: *const c_char,
        settings: *mut Data,
        hotkeys: *mut Data,
    ) -> *mut Encoder;
    pub fn obs_audio_encoder_create(
        id: *const c_char,
        name: *const c_char,
        settings: *mut Data,
        mixer: usize,
        hotkeys: *mut Data,
    ) -> *mut Encoder;
    pub fn obs_encoder_set_scaled_size(encoder: *mut Encoder, width: u32, height: u32);
    pub fn obs_encoder_set_gpu_scale_type(encoder: *mut Encoder, scale_type: c_int);
    pub fn obs_encoder_set_frame_rate_divisor(encoder: *mut Encoder, divisor: u32) -> bool;
    pub fn obs_encoder_set_video(encoder: *mut Encoder, video: *mut Video);
    pub fn obs_encoder_set_audio(encoder: *mut Encoder, audio: *mut Audio);
    pub fn obs_get_video() -> *mut Video;
    pub fn obs_get_audio() -> *mut Audio;
    pub fn video_output_get_width(video: *const Video) -> u32;
    pub fn video_output_get_height(video: *const Video) -> u32;

    pub fn obs_output_create(
        id: *const c_char,
        name: *const c_char,
        settings: *mut Data,
        hotkeys: *mut Data,
    ) -> *mut Output;
    pub fn obs_output_release(output: *mut Output);
    pub fn obs_output_get_id(output: *const Output) -> *const c_char;
    pub fn obs_output_set_video_encoder(output: *mut Output, encoder: *mut Encoder);
    pub fn obs_output_set_audio_encoder(output: *mut Output, encoder: *mut Encoder, index: usize);
    pub fn obs_output_get_video_encoder2(output: *const Output, index: usize) -> *mut Encoder;
    pub fn obs_output_get_audio_encoder(output: *const Output, index: usize) -> *mut Encoder;
    pub fn obs_output_set_reconnect_settings(output: *mut Output, count: c_int, delay: c_int);
    pub fn obs_output_get_delay(output: *const Output) -> u32;
    pub fn obs_output_get_active_delay(output: *const Output) -> u32;
    pub fn obs_output_start(output: *mut Output) -> bool;
    pub fn obs_output_active(output: *const Output) -> bool;
    pub fn obs_output_reconnecting(output: *const Output) -> bool;
    pub fn obs_output_force_stop(output: *mut Output);
    pub fn obs_output_get_total_bytes(output: *const Output) -> u64;
    pub fn obs_output_get_frames_dropped(output: *const Output) -> c_int;
    pub fn obs_output_get_signal_handler(output: *const Output) -> *mut Signals;
    pub fn signal_handler_connect(
        handler: *mut Signals,
        name: *const c_char,
        callback: Callback,
        user: *mut c_void,
    );
    pub fn signal_handler_disconnect(
        handler: *mut Signals,
        name: *const c_char,
        callback: Callback,
        user: *mut c_void,
    );
    pub fn calldata_get_data(
        data: *const Call,
        name: *const c_char,
        out: *mut c_void,
        size: usize,
    ) -> bool;
}
