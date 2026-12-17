pub(crate) mod devices;
pub(crate) mod encoders;
mod frontend;
pub(crate) mod handles;
pub(crate) mod media;
mod publish;
mod sys;
use obs_multistream_i18n::{set_language, tr_cstr};
use std::ffi::{CStr, c_char, c_void};
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicPtr, Ordering};

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe extern "C" {
    fn oms_api_version() -> u32;
    fn oms_init() -> bool;
    fn oms_detach();
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_set_pointer(module: *mut c_void) {
    MODULE.store(module, Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_ver() -> u32 {
    // SAFETY: The bridge returns the SDK's compile-time ABI version without touching OBS.
    unsafe { oms_api_version() }
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_name() -> *const c_char {
    tr_cstr("plugin.title").as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_description() -> *const c_char {
    tr_cstr("plugin.description").as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_load() -> bool {
    catch_unwind(|| {
        // SAFETY: The current OBS locale is a borrowed NUL-terminated string, copied before Qt loads.
        unsafe {
            let tag = sys::obs_get_locale();
            if !tag.is_null() {
                set_language(CStr::from_ptr(tag).to_str().unwrap_or("en"));
            }
            if !oms_init() {
                return false;
            }
            publish::oms_register_capture();
            true
        }
    })
    .unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn obs_module_unload() {
    // SAFETY: Normal shutdown has already detached. A manual unload still has a live UI.
    unsafe { oms_detach() };
    let _ = catch_unwind(frontend::shutdown);
    MODULE.store(std::ptr::null_mut(), Ordering::Release);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oms_tr(key: *const c_char) -> *const c_char {
    catch_unwind(|| {
        if key.is_null() {
            return c"".as_ptr();
        }
        // SAFETY: The bridge passes a terminated static message ID; the result has static storage.
        let key = unsafe { CStr::from_ptr(key) }.to_str().unwrap_or_default();
        tr_cstr(key).as_ptr()
    })
    .unwrap_or(c"".as_ptr())
}
