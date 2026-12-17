//! Copy supported device names and resolve stable identities off the OBS and control threads.
use super::encoders::backend_id;
use crate::application::devices::{Inventory, NativeDevice};
use obs_multistream_destinations::{Encoder, wire::HardwareDevice};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{Builder, JoinHandle};

type Callback =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_char) -> bool;
unsafe extern "C" {
    fn oms_nvenc_devices(add: Callback, user: *mut c_void) -> c_int;
    fn oms_vaapi_devices(encoder: *const c_char, add: Callback, user: *mut c_void) -> c_int;
}

struct Collector {
    backend: Encoder,
    entries: Vec<NativeDevice>,
}

unsafe extern "C" fn add_device(
    user: *mut c_void,
    name: *const c_char,
    id: *const c_char,
    selector: *const c_char,
) -> bool {
    if user.is_null() || name.is_null() || id.is_null() || selector.is_null() {
        return false;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: The bridge invokes this callback synchronously and serially on the probing
        // thread. The borrowed, NUL-terminated strings and collector remain valid for this call.
        let (collector, name, id, selector) = unsafe {
            (
                &mut *user.cast::<Collector>(),
                CStr::from_ptr(name),
                CStr::from_ptr(id),
                CStr::from_ptr(selector),
            )
        };
        if collector.entries.len() >= 32
            || name.to_bytes().len() > 128
            || id.to_bytes().len() != 67
            || selector.to_bytes().len() > 64
        {
            return false;
        }
        let (Ok(name), Ok(id), Ok(selector)) = (name.to_str(), id.to_str(), selector.to_str())
        else {
            return false;
        };
        let public = HardwareDevice {
            encoder: collector.backend,
            id: id.to_owned(),
            name: name.to_owned(),
        };
        let Some(device) = NativeDevice::checked(public, selector) else {
            return false;
        };
        collector.entries.push(device);
        true
    }))
    .unwrap_or(false)
}

fn discover(encoders: &[Encoder]) -> Inventory {
    let mut result = Inventory::default();
    for &backend in encoders {
        let mut collector = Collector {
            backend,
            entries: Vec::new(),
        };
        let context = (&raw mut collector).cast();
        // SAFETY: Both bridge calls use a borrowed collector, report only complete entries,
        // and return before their backing storage or loaded driver can be released.
        let count = unsafe {
            match backend {
                Encoder::Nvenc => oms_nvenc_devices(add_device, context),
                Encoder::Vaapi => {
                    let Some(id) = backend_id(backend) else {
                        continue;
                    };
                    oms_vaapi_devices(id.as_ptr(), add_device, context)
                }
                _ => continue,
            }
        };
        if usize::try_from(count).ok() == Some(collector.entries.len()) {
            // A conflicting result never leaves behind partially accepted selectors.
            let _ = result.replace(backend, collector.entries);
        }
    }
    result
}

#[derive(Default)]
pub(crate) struct Probe(Option<JoinHandle<Inventory>>);

impl Probe {
    pub fn busy(&self) -> bool {
        self.0.is_some()
    }
    pub fn request(&mut self, available: &[Encoder]) -> std::io::Result<()> {
        if !self.busy() {
            let encoders = available.to_vec();
            self.0 = Some(
                Builder::new()
                    .name("oms-devices".into())
                    .spawn(move || discover(&encoders))?,
            );
        }
        Ok(())
    }
    pub fn complete(&mut self) -> Option<Inventory> {
        if !self.0.as_ref().is_some_and(JoinHandle::is_finished) {
            return None;
        }
        Some(self.0.take()?.join().unwrap_or_default())
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // The module must not unload while an OBS property getter is executing.
        if let Some(thread) = self.0.take() {
            let _ = thread.join();
        }
    }
}
