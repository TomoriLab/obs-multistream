//! Packet callbacks retain encoded references only. Each destination has an independent,
//! cancellable network worker; the worker never calls the OBS frontend.
mod transport_stream;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering},
    mpsc::{Receiver, RecvTimeoutError},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::handles::{MediaError, NativeResult, Output};
use super::sys;
use crate::application::buffer::{Budget, PER_OUTPUT, Packet, Queue};
use obs_multistream_credentials::Secret;
use obs_multistream_destinations::Target;
use obs_multistream_encoding::domain::flv::{PacketKind, Timeline, make_tag};
use obs_multistream_rtmp::{Cancellation, PublishError, Publisher};
use zeroize::Zeroizing;

const CONNECTING: i32 = 0;
const READY: i32 = 1;
const ACTIVE: i32 = 2;
const ENCODING_ERROR: i32 = -8;
const CONGESTED: i32 = -10;

unsafe extern "C" {
    pub(super) fn oms_register_capture();
    fn oms_resolve(
        host: *const std::ffi::c_char,
        token: *const c_void,
        cancel: unsafe extern "C" fn(*const c_void) -> bool,
        buf: *mut u8,
        capacity: usize,
    ) -> i32;
    fn oms_attach(output: *mut sys::Output, sink: *const c_void) -> bool;
    fn oms_signal_failure(output: *mut sys::Output, code: i32);
    fn oms_retain_packet(raw: *mut c_void) -> *mut c_void;
    fn oms_release_packet(raw: *mut c_void);
    fn oms_packet_data(
        raw: *mut c_void,
        bytes: *mut *const u8,
        len: *mut usize,
        dts_us: *mut i64,
        pts: *mut i64,
        dts: *mut i64,
        den: *mut i32,
        key: *mut bool,
        convert_avc: bool,
    ) -> bool;
    fn obs_parse_avc_header(data: *mut *mut u8, source: *const u8, size: usize) -> usize;
    fn obs_output_begin_data_capture(output: *mut sys::Output, flags: u32) -> bool;
    fn obs_output_initialize_encoders(output: *mut sys::Output, flags: u32) -> bool;
    fn obs_encoder_get_frame_rate_divisor(encoder: *const sys::Encoder) -> u32;
    fn obs_encoder_get_width(encoder: *const sys::Encoder) -> u32;
    fn obs_encoder_get_height(encoder: *const sys::Encoder) -> u32;
    fn video_output_get_frame_rate(input: *const sys::Video) -> f64;
}

struct Frame {
    packet: NonNull<c_void>,
    video: bool,
    header: Option<Vec<u8>>,
}

// SAFETY: The SDK packet was retained with obs_encoder_packet_ref. There is exactly one
// owner of this descriptor. Only its reference-counted immutable bytes can be shared.
unsafe impl Send for Frame {}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: The C++ wrapper consumes exactly one reference and its descriptor.
        unsafe { oms_release_packet(self.packet.as_ptr()) }
    }
}

struct Pipe {
    cancel: Cancellation,
    state: AtomicI32,
    bytes: AtomicU64,
    has_video: AtomicBool,
    dropped: AtomicI32,
    tx: Queue<Frame>,
}

impl Pipe {
    fn fail(&self, code: i32) {
        let _ = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                (value >= 0).then_some(code)
            });
    }

    fn push(
        &self,
        source: *mut c_void,
        video: bool,
        bytes: usize,
        header: *const u8,
        header_len: usize,
    ) {
        if self.state.load(Ordering::Acquire) != ACTIVE {
            return;
        }
        if source.is_null()
            || bytes == 0
            || bytes.saturating_add(header_len) > PER_OUTPUT
            || header_len > 65536
            || (header_len > 0 && header.is_null())
        {
            self.fail(ENCODING_ERROR);
            return;
        }
        // SAFETY: The callback provides this borrowed encoder_packet only for this scope.
        let Some(packet) = NonNull::new(unsafe { oms_retain_packet(source) }) else {
            self.fail(ENCODING_ERROR);
            return;
        };
        let mut frame = Frame {
            packet,
            video,
            header: None,
        };
        if header_len != 0 {
            // SAFETY: The encoder retains this extra-data buffer until the callback returns.
            frame.header = Some(unsafe { std::slice::from_raw_parts(header, header_len) }.to_vec());
        }
        if self
            .tx
            .push(Instant::now(), bytes.saturating_add(header_len), frame)
            .is_err()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            self.fail(CONGESTED);
        }
    }
}

// SAFETY contract for the exported sink callbacks: only the capture bridge calls them,
// with a retained Arc pointer. The bridge releases it once in the OBS destroy callback.
#[unsafe(no_mangle)]
unsafe extern "C" fn oms_sink_release(user: *const Pipe) {
    // SAFETY: This balances the successful Arc::into_raw in attach.
    let _ = catch_unwind(|| drop(unsafe { Arc::from_raw(user) }));
}
#[unsafe(no_mangle)]
unsafe extern "C" fn oms_sink_cancel(user: *const Pipe) {
    // SAFETY: The output retains its Arc throughout the stop callback.
    let _ = catch_unwind(|| unsafe { &*user }.cancel.cancel());
}
#[unsafe(no_mangle)]
unsafe extern "C" fn oms_sink_push(
    user: *const Pipe,
    packet: *mut c_void,
    video: bool,
    bytes: usize,
    header: *const u8,
    len: usize,
) {
    // SAFETY: The callback's lifetime is covered by the containing OBS output.
    let pipe = unsafe { &*user };
    if catch_unwind(AssertUnwindSafe(|| {
        pipe.push(packet, video, bytes, header, len)
    }))
    .is_err()
    {
        pipe.fail(ENCODING_ERROR);
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn oms_sink_bytes(user: *const Pipe) -> u64 {
    // SAFETY: The output retains its Arc throughout the statistics call.
    unsafe { &*user }.bytes.load(Ordering::Relaxed)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn oms_sink_drops(user: *const Pipe) -> i32 {
    // SAFETY: The output retains its Arc throughout the statistics call.
    unsafe { &*user }.dropped.load(Ordering::Relaxed)
}

struct Metadata {
    width: u32,
    height: u32,
    fps: f64,
    video: u32,
    audio: u32,
}
impl Metadata {
    fn read(output: &Output) -> NativeResult<Self> {
        // SAFETY: start initialized both encoders and their strong references are held by output.
        unsafe {
            let v = sys::obs_output_get_video_encoder2(output.ptr(), 0);
            let a = sys::obs_output_get_audio_encoder(output.ptr(), 0);
            let input = sys::obs_get_video();
            if v.is_null() || a.is_null() || input.is_null() {
                return Err(MediaError::Encoder);
            }
            let video = super::handles::Data::adopt(sys::obs_encoder_get_settings(v))?;
            let audio = super::handles::Data::adopt(sys::obs_encoder_get_settings(a))?;
            Ok(Self {
                width: obs_encoder_get_width(v),
                height: obs_encoder_get_height(v),
                fps: video_output_get_frame_rate(input)
                    / f64::from(obs_encoder_get_frame_rate_divisor(v).max(1)),
                video: u32::try_from(sys::obs_data_get_int(video.ptr(), c"bitrate".as_ptr()))
                    .unwrap_or(0),
                audio: u32::try_from(sys::obs_data_get_int(audio.ptr(), c"bitrate".as_ptr()))
                    .unwrap_or(0),
            })
        }
    }
}

pub struct Link {
    pipe: Arc<Pipe>,
    receiver: Option<Receiver<Packet<Frame>>>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    pub fn attach(output: &Output, budget: &Budget) -> NativeResult<Self> {
        let (tx, rx) = budget.queue(256, PER_OUTPUT);
        let pipe = Arc::new(Pipe {
            cancel: Cancellation::default(),
            state: AtomicI32::new(CONNECTING),
            bytes: AtomicU64::new(0),
            has_video: AtomicBool::new(false),
            dropped: AtomicI32::new(0),
            tx,
        });
        let user = Arc::into_raw(pipe.clone());
        // SAFETY: Only called on a fresh instance of this module's private capture type.
        if !unsafe { oms_attach(output.ptr(), user.cast()) } {
            // SAFETY: On failure the bridge did not accept ownership.
            unsafe { drop(Arc::from_raw(user)) };
            return Err(MediaError::Setup);
        }
        Ok(Self {
            pipe,
            receiver: Some(rx),
            thread: None,
        })
    }
    pub fn connect(
        &mut self,
        output: &Output,
        target: &Target,
        secret: &Secret,
    ) -> NativeResult<()> {
        let rx = self.receiver.take().ok_or(MediaError::Setup)?;
        let url = target.server_url().map_err(|_| MediaError::Setup)?;
        let host = target.host_name().map_err(|_| MediaError::Setup)?;
        let meta = Metadata::read(output)?;
        let key = secret.key.clone();
        let pipe = self.pipe.clone();
        if target.protocol == obs_multistream_destinations::Protocol::Srt {
            let options =
                transport_stream::Settings::new(target, meta, key, secret.password.clone())?;
            self.thread = Some(
                thread::Builder::new()
                    .name("oms-srt".into())
                    .spawn(move || transport_stream::run(pipe, rx, host, options))
                    .map_err(|_| MediaError::Setup)?,
            );
            return Ok(());
        }
        let thread = thread::Builder::new()
            .name("oms-rtmp".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    publish(&pipe, rx, &url, &host, key, meta)
                }));
                pipe.fail(match result {
                    Ok(Ok(())) | Ok(Err(PublishError::Cancelled)) => -4,
                    Ok(Err(PublishError::Connection | PublishError::Security)) => -2,
                    Ok(Err(PublishError::Disconnected)) => -5,
                    Ok(Err(PublishError::Rejected | PublishError::Protocol)) => -3,
                    Err(_) => -4,
                });
            })
            .map_err(|_| MediaError::Setup)?;
        self.thread = Some(thread);
        Ok(())
    }
    pub fn cancel(&self) {
        self.pipe.cancel.cancel()
    }
    pub fn queued_bytes(&self) -> u64 {
        self.pipe.tx.bytes() as u64
    }
    pub fn has_video(&self) -> bool {
        self.pipe.has_video.load(Ordering::Acquire)
    }
    pub fn ready(&self) -> bool {
        self.pipe.state.load(Ordering::Acquire) == READY && !self.pipe.cancel.is_cancelled()
    }

    pub fn begin(&self, output: &Output, pair: &super::encoders::Pair, borrowed: bool) {
        // The last previous consumer can leave while this connection is handshaking.
        // libobs retains encoder objects but shuts down their native contexts at that point.
        // Never restart an inactive encoder owned by the main broadcast.
        let initialized = if borrowed {
            pair.active()
        } else {
            // SAFETY: The controller holds both encoders and the inactive output. Reinitialization
            // is idempotent for an active encoder and recreates only a missing native context.
            unsafe { obs_output_initialize_encoders(output.ptr(), 0) }
        };
        if !initialized {
            self.pipe.fail(ENCODING_ERROR);
            return;
        }
        if self.pipe.cancel.is_cancelled()
            || self
                .pipe
                .state
                .compare_exchange(READY, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        // SAFETY: Only the control thread begins capture, once, after publish acceptance.
        if !unsafe { obs_output_begin_data_capture(output.ptr(), 0) } || !pair.active() {
            self.pipe.fail(ENCODING_ERROR)
        }
    }

    pub fn check_failure(&self, output: &Output) {
        let state = self.pipe.state.load(Ordering::Acquire);
        if state < 0 {
            self.cancel();
            // SAFETY: Our custom output type owns the attached pipe through the failure signal.
            unsafe { oms_signal_failure(output.ptr(), state) }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn resolve(host: &str, cancel: &Cancellation) -> Result<Vec<std::net::IpAddr>, PublishError> {
    if let Ok(ip) = host.parse() {
        return Ok(vec![ip]);
    }
    unsafe extern "C" fn stopped(ptr: *const c_void) -> bool {
        // SAFETY: The resolver invokes the callback in the scope of the borrowed token.
        unsafe { &*ptr.cast::<Cancellation>() }.is_cancelled()
    }
    let name = std::ffi::CString::new(host).map_err(|_| PublishError::Rejected)?;
    let mut buf = [0u8; 512];
    // SAFETY: Out buffer, host name and cancellation token remain valid until the
    // timeout-bounded lookup has returned; the bridge never retains them.
    let count = unsafe {
        oms_resolve(
            name.as_ptr(),
            std::ptr::from_ref(cancel).cast(),
            stopped,
            buf.as_mut_ptr(),
            buf.len(),
        )
    };
    if cancel.is_cancelled() {
        return Err(PublishError::Cancelled);
    }
    let n = usize::try_from(count).map_err(|_| PublishError::Connection)?;
    let text = std::str::from_utf8(buf.get(..n).ok_or(PublishError::Connection)?)
        .map_err(|_| PublishError::Connection)?;
    let peers: Vec<_> = text
        .split(',')
        .filter_map(|addr| addr.parse().ok())
        .collect();
    if peers.is_empty() {
        Err(PublishError::Connection)
    } else {
        Ok(peers)
    }
}

fn publish(
    pipe: &Pipe,
    rx: Receiver<Packet<Frame>>,
    url: &str,
    host: &str,
    key: Zeroizing<String>,
    meta: Metadata,
) -> Result<(), PublishError> {
    let peers = resolve(host, &pipe.cancel)?;
    let mut client = Publisher::connect_resolved(url, &key, pipe.cancel.clone(), &peers)?;
    drop(key);
    if pipe.cancel.is_cancelled() {
        return Err(PublishError::Cancelled);
    }
    client.metadata(meta.width, meta.height, meta.fps, meta.video, meta.audio)?;
    pipe.state.store(READY, Ordering::Release);
    let mut timeline = Timeline::default();
    let mut out = Vec::new();
    while !pipe.cancel.is_cancelled() {
        client.poll()?;
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(mut item) => {
                if item.expired(Instant::now()) {
                    pipe.fail(CONGESTED);
                    return Err(PublishError::Disconnected);
                }
                let frame = &mut item.value;
                if let Some(header) = frame.header.take() {
                    if frame.video {
                        let mut ptr = std::ptr::null_mut();
                        // SAFETY: OBS parses our copied H.264 configuration. A nonempty result is
                        // allocated with bmalloc and released on every exit by the guard.
                        let size = unsafe {
                            obs_parse_avc_header(&mut ptr, header.as_ptr(), header.len())
                        };
                        if ptr.is_null() || size == 0 {
                            return Err(PublishError::Protocol);
                        }
                        // SAFETY: The allocation came from obs_parse_avc_header above.
                        let owned =
                            std::mem::DropGuard::new(ptr, |p| unsafe { sys::bfree(p.cast()) });
                        // SAFETY: The header remains owned by the guard until make_tag copies it.
                        let bytes = unsafe { std::slice::from_raw_parts(*owned, size) };
                        if !make_tag(&mut out, PacketKind::VideoHeader, bytes) {
                            return Err(PublishError::Protocol);
                        }
                        client.send_video(0, &out)?;
                    } else {
                        if !make_tag(&mut out, PacketKind::AudioHeader, &header) {
                            return Err(PublishError::Protocol);
                        }
                        client.send_audio(0, &out)?;
                    }
                    pipe.bytes.fetch_add(out.len() as u64, Ordering::Relaxed);
                }
                let timestamp = frame.encode(&mut timeline, &mut out)?;
                if frame.video {
                    client.send_video(timestamp, &out)?;
                    pipe.has_video.store(true, Ordering::Release);
                } else {
                    client.send_audio(timestamp, &out)?
                }
                pipe.bytes.fetch_add(out.len() as u64, Ordering::Relaxed);
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    Ok(())
}

struct PacketData<'a> {
    bytes: &'a [u8],
    usec: i64,
    pts: i64,
    dts: i64,
    den: i32,
    key: bool,
}

impl Frame {
    fn data(&mut self, convert_avc: bool) -> Result<PacketData<'_>, PublishError> {
        let (mut data, mut len) = (std::ptr::null(), 0);
        let (mut usec, mut pts, mut dts, mut den, mut key) = (0, 0, 0, 0, false);
        // SAFETY: All out-pointers point into this frame on the worker stack. The wrapper owns
        // one retained packet. Only an RTMP sender needs a length-prefixed copy.
        if !unsafe {
            oms_packet_data(
                self.packet.as_ptr(),
                &mut data,
                &mut len,
                &mut usec,
                &mut pts,
                &mut dts,
                &mut den,
                &mut key,
                convert_avc,
            )
        } || len > 0xff_ffff
            || den <= 0
        {
            return Err(PublishError::Protocol);
        }
        // SAFETY: The bridge validated the size and pointer. The lifetime of bytes is
        // limited by the unique frame borrow, including when the original was converted.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        Ok(PacketData {
            bytes,
            usec,
            pts,
            dts,
            den,
            key,
        })
    }

    fn encode(&mut self, timeline: &mut Timeline, out: &mut Vec<u8>) -> Result<u32, PublishError> {
        let video = self.video;
        let PacketData {
            bytes,
            usec,
            pts,
            dts,
            den,
            key,
        } = self.data(true)?;
        let (timestamp, kind) = if video {
            let (timestamp, offset_ms) = timeline
                .video_timestamp(usec, pts, dts, den)
                .ok_or(PublishError::Protocol)?;
            (timestamp, PacketKind::Video { key, offset_ms })
        } else {
            (timeline.timestamp(usec), PacketKind::Audio)
        };
        if !make_tag(out, kind, bytes) {
            return Err(PublishError::Protocol);
        }
        Ok(timestamp)
    }
}
