//! Strong libobs references are released exactly once and never borrowed across an event.
use super::sys;
use std::ffi::{CStr, c_char};
use std::ptr::NonNull;
use zeroize::Zeroizing;

pub type NativeResult<T> = Result<T, MediaError>;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    Hardware,
    Encoder,
    Protocol,
    Setup,
    Main,
    Incompatible,
}

macro_rules! owned {
    ($handle:ident, $raw:ident, $release:ident) => {
        pub struct $handle(NonNull<sys::$raw>);
        impl $handle {
            /// Takes ownership of exactly one reference returned by libobs.
            pub unsafe fn adopt(raw: *mut sys::$raw) -> NativeResult<Self> {
                NonNull::new(raw).map(Self).ok_or(MediaError::Setup)
            }
            pub fn ptr(&self) -> *mut sys::$raw {
                self.0.as_ptr()
            }
        }
        impl Drop for $handle {
            fn drop(&mut self) {
                // SAFETY: Each handle owns one reference until its destructor runs.
                unsafe { sys::$release(self.ptr()) }
            }
        }
    };
}
owned!(Data, Data, obs_data_release);
owned!(EncoderRef, Encoder, obs_encoder_release);
owned!(Output, Output, obs_output_release);

impl EncoderRef {
    /// Only use a known CBR setting to reserve traffic for a borrowed video encoder.
    pub fn configured_kbps(&self, require_cbr: bool) -> Option<u64> {
        // SAFETY: The strong encoder reference protects the settings acquisition. The
        // owned settings object remains live for both getters and the C string comparison.
        unsafe {
            let data = Data::adopt(sys::obs_encoder_get_settings(self.ptr())).ok()?;
            if require_cbr {
                let control = sys::obs_data_get_string(data.ptr(), c"rate_control".as_ptr());
                if control.is_null()
                    || !CStr::from_ptr(control)
                        .to_bytes()
                        .eq_ignore_ascii_case(b"CBR")
                {
                    return None;
                }
            }
            u64::try_from(sys::obs_data_get_int(data.ptr(), c"bitrate".as_ptr()))
                .ok()
                .filter(|&rate| rate > 0)
        }
    }
}

impl Data {
    pub fn new() -> NativeResult<Self> {
        // SAFETY: A successfully created data object supplies an owned reference.
        unsafe { Self::adopt(sys::obs_data_create()) }
    }
    pub fn integer(&self, key: &CStr, value: impl Into<i64>) {
        // SAFETY: The strings live until the setter has copied its arguments.
        unsafe { sys::obs_data_set_int(self.ptr(), key.as_ptr(), value.into()) }
    }
    pub fn boolean(&self, key: &CStr, value: bool) {
        // SAFETY: The data handle and key stay alive for the call.
        unsafe { sys::obs_data_set_bool(self.ptr(), key.as_ptr(), value) }
    }
    pub fn text(&self, key: &CStr, value: &CStr) {
        // SAFETY: OBS copies the string before returning.
        unsafe { sys::obs_data_set_string(self.ptr(), key.as_ptr(), value.as_ptr()) }
    }
    pub fn string(&self, key: &CStr, value: &str) -> NativeResult<()> {
        // One zeroized, terminated buffer avoids leaving an extra CString allocation behind.
        let mut bytes = Zeroizing::new(Vec::with_capacity(value.len().saturating_add(1)));
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
        let value = CStr::from_bytes_with_nul(&bytes).map_err(|_| MediaError::Setup)?;
        self.text(key, value);
        Ok(())
    }
}

/// Native IDs are immutable and NUL-terminated for the reference's lifetime.
pub unsafe fn equals(value: *const c_char, expected: &CStr) -> bool {
    // SAFETY: Callers provide a live identifier from an OBS-owned object or the type registry.
    !value.is_null() && unsafe { CStr::from_ptr(value) } == expected
}

impl Output {
    pub fn new(name: &CStr, video: &EncoderRef, audio: &EncoderRef) -> NativeResult<Self> {
        let config = Data::new()?;
        // SAFETY: The private output holds both encoders. No server address or credential
        // is sent to a native service or a built-in transport.
        unsafe {
            let output = Self::adopt(sys::obs_output_create(
                c"obs_multistream_capture".as_ptr(),
                name.as_ptr(),
                config.ptr(),
                std::ptr::null_mut(),
            ))
            .map_err(|_| MediaError::Protocol)?;
            let ptr = output.ptr();
            sys::obs_output_set_reconnect_settings(ptr, 0, 0);
            sys::obs_output_set_video_encoder(ptr, video.ptr());
            sys::obs_output_set_audio_encoder(ptr, audio.ptr(), 0);
            if sys::obs_output_get_video_encoder2(ptr, 0) != video.ptr()
                || sys::obs_output_get_audio_encoder(ptr, 0) != audio.ptr()
            {
                return Err(MediaError::Setup);
            }
            Ok(output)
        }
    }
}
