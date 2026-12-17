use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::mem::DropGuard;
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{
    MODULE,
    encoders::{Main, MainStamp},
    sys,
};
use crate::application::Approval;
use crate::presentation::Prompt;
use crate::runtime::{Connection, Input};
use obs_multistream_credentials::Secret;
use obs_multistream_destinations::wire::ProgramFormat;
use zeroize::Zeroizing;

unsafe extern "C" {
    fn oms_display(json: *const c_char);
    fn oms_program_format(
        width: *mut u32,
        height: *mut u32,
        fps_num: *mut u32,
        fps_den: *mut u32,
        sample_rate: *mut u32,
        channels: *mut u32,
        hdr: *mut bool,
    ) -> bool;
    fn oms_prompt(
        token: u64,
        title: *const c_char,
        server: *const c_char,
        srt: bool,
        encrypted: bool,
        has_saved_key: bool,
    );
    fn oms_cancel_prompt();
    fn oms_confirm_forget(token: u64, title: *const c_char, server: *const c_char);
}

struct Host {
    channel: Connection,
    stamp: MainStamp,
    refresh: Option<Instant>,
    last_program: Option<(Instant, Option<ProgramFormat>)>,
}

thread_local! {
    // OBS frontend events and Qt action callbacks are delivered on the same GUI thread.
    static HOST:RefCell<Option<Host>>=const{RefCell::new(None)};
}

fn path(buffer: *mut c_char) -> Option<PathBuf> {
    if buffer.is_null() {
        return None;
    }
    // SAFETY: Only fresh frontend or module path strings allocated by OBS enter this function.
    let owned = DropGuard::new(buffer, |ptr| unsafe { sys::bfree(ptr.cast()) });
    // SAFETY: The allocation remains live through the copy and is terminated by the OBS SDK.
    let value = unsafe { CStr::from_ptr(*owned) }.to_str().ok()?;
    let result = PathBuf::from(value);
    result.is_absolute().then_some(result)
}

fn current_profile() -> Option<PathBuf> {
    // SAFETY: This is invoked only on the frontend thread and before its EXIT event returns.
    path(unsafe { sys::obs_frontend_get_current_profile_path() })
}

impl Host {
    fn init() -> Option<Self> {
        let module = MODULE.load(Ordering::Acquire);
        if module.is_null() {
            return None;
        }
        // SAFETY: The loader's module pointer stays valid until obs_module_unload. The module
        // owns the constant path; config_path returns a new allocation.
        let (config, bin) = unsafe {
            let config = path(sys::obs_module_get_config_path(
                module,
                c"profiles".as_ptr(),
            ))?;
            let name = sys::obs_get_module_binary_path(module);
            if name.is_null() {
                return None;
            }
            (config, PathBuf::from(CStr::from_ptr(name).to_str().ok()?))
        };
        let file = format!("obs-multistream-settings{}", std::env::consts::EXE_SUFFIX);
        let helper = bin.canonicalize().ok()?.with_file_name(file);
        let channel = Connection::new(config, current_profile()?, helper).ok()?;
        Some(Self {
            channel,
            stamp: MainStamp::default(),
            refresh: None,
            last_program: None,
        })
    }
    fn post(&self, input: Input) {
        let _ = self.channel.tx.send(input);
    }
    fn refresh_main(&mut self) {
        let main = Main::capture();
        if main.stamp != self.stamp {
            self.stamp = main.stamp;
            self.post(Input::Main(main));
        }
        self.refresh = Some(Instant::now());
    }
    fn refresh_program(&mut self, force: bool) {
        if !force
            && self
                .last_program
                .is_some_and(|(time, _)| time.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        let mut program = ProgramFormat {
            width: 0,
            height: 0,
            fps_num: 0,
            fps_den: 0,
            sample_rate: 0,
            channels: 0,
            hdr: false,
        };
        // SAFETY: All output fields are disjoint and valid for the duration of this synchronous call.
        let valid = unsafe {
            oms_program_format(
                &mut program.width,
                &mut program.height,
                &mut program.fps_num,
                &mut program.fps_den,
                &mut program.sample_rate,
                &mut program.channels,
                &mut program.hdr,
            )
        };
        let sample = valid.then_some(program);
        if force || self.last_program.is_none_or(|(_, last)| last != sample) {
            self.post(Input::Program(sample));
        }
        self.last_program = Some((Instant::now(), sample));
    }
    fn take_updates(&mut self) -> Option<crate::presentation::Updates> {
        if self.stamp.live
            && self
                .refresh
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.refresh_main();
        }
        let next = {
            let mut queue = self.channel.ui.try_lock().ok()?;
            let settings_open = queue.settings_open;
            let next = std::mem::take(&mut *queue);
            queue.settings_open = settings_open;
            next
        };
        if next.settings_open {
            self.refresh_program(false);
        }
        Some(next)
    }
    fn render(crate::presentation::Updates { status, prompt, .. }: crate::presentation::Updates) {
        if let Some(status) = status
            && let Ok(json) = CString::new(status)
        {
            // SAFETY: The bridge consumes this UTF-8 snapshot synchronously without retaining it.
            unsafe { oms_display(json.as_ptr()) }
        }
        match prompt {
            Some(Prompt::Cancel) => {
                // SAFETY: This call is on the attached Qt thread.
                unsafe { oms_cancel_prompt() }
            }
            Some(Prompt::Open {
                token,
                title,
                endpoint,
                srt,
                encrypted,
                has_saved_key,
                forget,
            }) => {
                if let (Ok(title), Ok(server)) = (CString::new(title), CString::new(endpoint)) {
                    // SAFETY: The nonmodal dialog copies both strings before returning.
                    unsafe {
                        if forget {
                            oms_confirm_forget(token, title.as_ptr(), server.as_ptr())
                        } else {
                            oms_prompt(
                                token,
                                title.as_ptr(),
                                server.as_ptr(),
                                srt,
                                encrypted,
                                has_saved_key,
                            )
                        }
                    }
                }
            }
            None => {}
        }
    }
}

pub fn shutdown() {
    let host = HOST.with(|slot| slot.borrow_mut().take());
    drop(host);
}

fn with_host(f: impl FnOnce(&mut Host)) {
    HOST.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(host) = slot.as_mut()
        {
            f(host)
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn oms_event(event: i32) {
    let _ = catch_unwind(|| {
        if event == 7 {
            shutdown();
            return;
        }
        if event == 1 {
            HOST.with(|slot| *slot.borrow_mut() = Host::init());
        }
        with_host(|host| match event {
            1 | 2 => host.refresh_main(),
            3 | 4 => {
                host.stamp = MainStamp::default();
                host.post(Input::EndMain)
            }
            5 => {
                host.stamp = MainStamp::default();
                host.post(Input::Suspend)
            }
            6 => {
                if let Some(path) = current_profile() {
                    host.post(Input::Reload(path));
                } else {
                    host.post(Input::Suspend)
                }
            }
            8 => {
                host.refresh_program(true);
                host.post(Input::Show);
            }
            9 => host.post(Input::StopAll),
            _ => {}
        });
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn oms_tick() {
    let _ = catch_unwind(|| {
        let mut next = None;
        with_host(|host| next = host.take_updates());
        // Rendering can synchronously deliver another Qt event; release the TLS borrow first.
        if let Some(updates) = next {
            Host::render(updates)
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oms_action(
    id: *const c_char,
    start: bool,
    epoch: u64,
    serial: u64,
    revision: u64,
) {
    let _ = catch_unwind(|| {
        if id.is_null() {
            return;
        }
        // SAFETY: Qt retains the terminated target identifier through this call only.
        if let Ok(id) = unsafe { CStr::from_ptr(id) }.to_str() {
            with_host(|host| {
                host.post(Input::Individual {
                    approval: Approval {
                        epoch,
                        serial,
                        revision,
                    },
                    id: id.to_owned(),
                    start,
                })
            })
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn oms_key_reply(
    token: u64,
    mode: i32,
    key: *const c_char,
    password: *const c_char,
) {
    let _ = catch_unwind(|| {
        let copy = |ptr: *const c_char| {
            if ptr.is_null() {
                return Some(Zeroizing::new(String::new()));
            }
            // SAFETY: The calling bridge retains the terminated QByteArray until return.
            unsafe { CStr::from_ptr(ptr) }
                .to_str()
                .ok()
                .map(|v| Zeroizing::new(v.to_owned()))
        };
        if let (Some(key), Some(password)) = (copy(key), copy(password)) {
            with_host(|host| host.post(Input::Prompt(token, mode, Secret { key, password })))
        }
    });
}
