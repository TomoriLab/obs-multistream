//! The worker owns the pools. References cross threads only at the frontend handoff.
use super::{
    handles::{Data, EncoderRef, MediaError, NativeResult, Output, equals},
    sys,
};
use crate::application::devices::{Inventory, Selector};
use obs_multistream_destinations::{Encoder, NvencTuning, Protocol, Target};
use obs_multistream_encoding::{Audio, Plan, Route, Video};
use obs_multistream_streaming::Ticket;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::ptr::null_mut;
use std::rc::{Rc, Weak};

const BACKENDS: &[(Encoder, &CStr)] = &[
    (Encoder::Nvenc, c"obs_nvenc_h264_tex"),
    (Encoder::Qsv, c"obs_qsv11_v2"),
    (Encoder::Amf, c"h264_texture_amf"),
    (Encoder::Vaapi, c"ffmpeg_vaapi_tex"),
    (Encoder::Vaapi, c"ffmpeg_vaapi"),
    (
        Encoder::VideoToolbox,
        c"com.apple.videotoolbox.videoencoder.ave.avc",
    ),
];

pub(super) fn backend_id(backend: Encoder) -> Option<&'static CStr> {
    BACKENDS.iter().find_map(|(kind, id)| {
        if backend != *kind {
            return None;
        }
        // SAFETY: Registered encoder IDs and codecs are borrowed from libobs until shutdown.
        unsafe {
            if equals(sys::obs_get_encoder_codec(id.as_ptr()), c"h264")
                && sys::obs_get_encoder_caps(id.as_ptr()) & (1 | 8) == 0
            {
                Some(*id)
            } else {
                None
            }
        }
    })
}

pub fn hardware() -> Vec<Encoder> {
    let mut available = Vec::new();
    for &(kind, _) in BACKENDS {
        if !available.contains(&kind) && backend_id(kind).is_some() {
            available.push(kind)
        }
    }
    available
}

fn audio_id() -> Option<&'static CStr> {
    [c"libfdk_aac", c"ffmpeg_aac", c"CoreAudio_AAC"]
        .into_iter()
        .find(|kind| {
            // SAFETY: Only non-deprecated, public AAC encoders can be selected.
            unsafe {
                equals(sys::obs_get_encoder_codec(kind.as_ptr()), c"aac")
                    && sys::obs_get_encoder_caps(kind.as_ptr()) & (1 | 8) == 0
            }
        })
}

// The tuple describes one frontend sample; numeric addresses are only equality tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MainStamp {
    pub live: bool,
    pub delayed: bool,
    identity: Option<(usize, usize, usize)>,
}

#[derive(Default)]
pub struct Main {
    pub stamp: MainStamp,
    pair: Option<(EncoderRef, EncoderRef, bool)>,
}

// SAFETY: This transfer moves strong libobs references, never Qt pointers or borrowed handles.
// libobs synchronizes refcounts and registration; no encoder settings are mutated through Main.
unsafe impl Send for Main {}

impl Main {
    pub fn capture() -> Self {
        // SAFETY: Called only from the OBS UI thread with an active frontend. The strong output
        // reference bounds all reads, and both encoder refs are acquired before returning.
        unsafe {
            if !sys::obs_frontend_streaming_active() {
                return Self::default();
            }
            let Ok(output) = Output::adopt(sys::obs_frontend_get_streaming_output()) else {
                return Self::default();
            };
            let ptr = output.ptr();
            let video = sys::obs_output_get_video_encoder2(ptr, 0);
            let audio = sys::obs_output_get_audio_encoder(ptr, 0);
            let mut main = Self {
                stamp: MainStamp {
                    live: true,
                    delayed: sys::obs_output_get_delay(ptr) != 0
                        || sys::obs_output_get_active_delay(ptr) != 0,
                    identity: Some((ptr as usize, video as usize, audio as usize)),
                },
                pair: None,
            };
            if video.is_null()
                || audio.is_null()
                || main.stamp.delayed
                || (1..10).any(|i| !sys::obs_output_get_video_encoder2(ptr, i).is_null())
                || (1..6).any(|i| !sys::obs_output_get_audio_encoder(ptr, i).is_null())
                || !equals(sys::obs_encoder_get_codec(video), c"h264")
                || !equals(sys::obs_encoder_get_codec(audio), c"aac")
                || !BACKENDS
                    .iter()
                    .any(|(_, id)| equals(sys::obs_encoder_get_id(video), id))
            {
                return main;
            }
            let ts = equals(sys::obs_output_get_id(ptr), c"ffmpeg_mpegts_muxer");
            if !ts && !equals(sys::obs_output_get_id(ptr), c"rtmp_output") {
                return main;
            }
            if let Ok(v) = EncoderRef::adopt(sys::obs_encoder_get_ref(video))
                && let Ok(a) = EncoderRef::adopt(sys::obs_encoder_get_ref(audio))
            {
                main.pair = Some((v, a, ts));
            }
            main
        }
    }
    /// A borrowed encoder costs no new session but its stream still consumes upload bandwidth.
    pub fn configured_kbps(&self) -> Option<u64> {
        let (video, audio, _) = self.pair.as_ref()?;
        video
            .configured_kbps(true)?
            .checked_add(audio.configured_kbps(false)?)
    }

    fn acquire(&self, ts: bool) -> NativeResult<Pair> {
        let Some((v, a, family)) = self.pair.as_ref() else {
            return Err(MediaError::Main);
        };
        if *family != ts {
            return Err(MediaError::Incompatible);
        }
        // SAFETY: The frontend handed off owned references. No caller can substitute raw IDs.
        unsafe {
            if !sys::obs_encoder_active(v.ptr()) || !sys::obs_encoder_active(a.ptr()) {
                return Err(MediaError::Main);
            }
            Ok(Pair(
                Rc::new(EncoderRef::adopt(sys::obs_encoder_get_ref(v.ptr()))?),
                Rc::new(EncoderRef::adopt(sys::obs_encoder_get_ref(a.ptr()))?),
            ))
        }
    }
}

pub struct Pair(pub Rc<EncoderRef>, pub Rc<EncoderRef>);

impl Pair {
    pub fn overlaps(&self, other: &Self) -> bool {
        self.0.ptr() == other.0.ptr() || self.1.ptr() == other.1.ptr()
    }

    pub fn active(&self) -> bool {
        // SAFETY: Both strong references remain held by this pair during the check.
        unsafe { sys::obs_encoder_active(self.0.ptr()) && sys::obs_encoder_active(self.1.ptr()) }
    }
}

#[derive(Default)]
pub struct Pool {
    video: HashMap<Video, Weak<EncoderRef>>,
    audio: HashMap<Audio, Weak<EncoderRef>>,
}

impl Pool {
    pub fn acquire(
        &mut self,
        ticket: &Ticket,
        target: &Target,
        main: &Main,
        available: &[Encoder],
        inventory: &Inventory,
    ) -> NativeResult<Pair> {
        let plan = Plan::resolve(target, &target.encoding, available, ticket.epoch())
            .map_err(|_| MediaError::Hardware)?;
        match plan {
            Plan::Main => main.acquire(target.protocol == Protocol::Srt),
            Plan::Pool(route) => {
                let selector = route
                    .video
                    .device
                    .as_deref()
                    .map(|id| {
                        inventory
                            .select(route.video.backend, id)
                            .ok_or(MediaError::Hardware)
                    })
                    .transpose()?;
                self.create(ticket, &route, selector)
            }
        }
    }
    fn create(
        &mut self,
        ticket: &Ticket,
        route: &Route,
        selector: Option<&Selector>,
    ) -> NativeResult<Pair> {
        self.video.retain(|_, weak| weak.strong_count() > 0);
        self.audio.retain(|_, weak| weak.strong_count() > 0);
        let video = self.video.get(&route.video).and_then(Weak::upgrade);
        let audio = self.audio.get(&route.audio).and_then(Weak::upgrade);
        if let (Some(video), Some(audio)) = (&video, &audio) {
            return Ok(Pair(Rc::clone(video), Rc::clone(audio)));
        }
        let v = video_settings(&route.video, selector)?;
        let a = Data::new()?;
        a.integer(c"bitrate", route.audio.kbps);
        // Both senders consume Annex B video and raw AAC. Only the TS muxer adds repeat
        // headers and ADTS framing, so a protocol change needs no new encoder.
        v.boolean(c"repeat_headers", false);
        a.boolean(c"set_to_ADTS", false);
        let video = match video {
            Some(existing) => existing,
            None => {
                let created = Rc::new(create_video(&route.video, &v, ticket)?);
                self.video
                    .insert(route.video.clone(), Rc::downgrade(&created));
                created
            }
        };
        let audio = match audio {
            Some(existing) => existing,
            None => {
                let created = Rc::new(create_audio(&route.audio, &a, ticket)?);
                self.audio.insert(route.audio, Rc::downgrade(&created));
                created
            }
        };
        Ok(Pair(video, audio))
    }
}

fn video_settings(video: &Video, selector: Option<&Selector>) -> NativeResult<Data> {
    let config = Data::new()?;
    config.integer(c"bitrate", video.kbps);
    config.integer(c"keyint_sec", video.keyframe_sec);
    config.text(
        c"rate_control",
        if video.backend == Encoder::Nvenc {
            c"cbr"
        } else {
            c"CBR"
        },
    );
    match video.backend {
        Encoder::Nvenc => {
            config.integer(c"bf", video.b_frames);
            config.text(c"profile", c"high");
            let (preset, multipass) = match video.nvenc_tuning {
                NvencTuning::Standard => (c"p4", c"disabled"),
                NvencTuning::P5 => (c"p5", c"disabled"),
                NvencTuning::P6 => (c"p6", c"qres"),
            };
            config.text(c"preset", preset);
            config.text(c"multipass", multipass);
            config.boolean(c"lookahead", video.nvenc_tuning == NvencTuning::P6);
            if video.nvenc_tuning != NvencTuning::Standard {
                config.boolean(c"adaptive_quantization", false);
            }
            config.text(
                c"tune",
                if video.ultra_low_latency {
                    c"ull"
                } else {
                    c"hq"
                },
            );
            if let Some(Selector::Nvenc(ordinal)) = selector {
                config.integer(c"device", *ordinal);
            }
        }
        Encoder::Qsv => {
            config.integer(c"bframes", video.b_frames);
            config.text(c"profile", c"high");
            config.text(c"target_usage", c"TU4");
            if video.ultra_low_latency {
                config.text(c"latency", c"ultra-low")
            }
        }
        Encoder::Amf => config.integer(c"bf", video.b_frames),
        Encoder::Vaapi => {
            config.integer(c"bf", video.b_frames);
            if let Some(Selector::Vaapi(device)) = selector {
                config.string(c"vaapi_device", device)?
            }
        }
        Encoder::VideoToolbox => config.boolean(c"bframes", video.b_frames > 0),
        _ => return Err(MediaError::Hardware),
    }
    Ok(config)
}

fn create_video(video: &Video, config: &Data, ticket: &Ticket) -> NativeResult<EncoderRef> {
    let id = backend_id(video.backend).ok_or(MediaError::Hardware)?;
    let name = CString::new(format!("oms-v-{}-{}", ticket.epoch(), ticket.nonce()))
        .map_err(|_| MediaError::Setup)?;
    // SAFETY: No setters run after the first activation. Handles come from this active OBS
    // instance, and the controller releases them before allowing profile teardown.
    unsafe {
        let input = sys::obs_get_video();
        if input.is_null() {
            return Err(MediaError::Encoder);
        }
        let encoder = EncoderRef::adopt(sys::obs_video_encoder_create(
            id.as_ptr(),
            name.as_ptr(),
            config.ptr(),
            null_mut(),
        ))?;
        sys::obs_encoder_set_video(encoder.ptr(), input);
        if video.width != sys::video_output_get_width(input)
            || video.height != sys::video_output_get_height(input)
        {
            sys::obs_encoder_set_scaled_size(encoder.ptr(), video.width, video.height);
            const BICUBIC: i32 = 2;
            sys::obs_encoder_set_gpu_scale_type(encoder.ptr(), BICUBIC);
        }
        if video.fps_divisor > 1
            && !sys::obs_encoder_set_frame_rate_divisor(encoder.ptr(), video.fps_divisor.into())
        {
            return Err(MediaError::Encoder);
        }
        Ok(encoder)
    }
}

fn create_audio(audio: &Audio, config: &Data, ticket: &Ticket) -> NativeResult<EncoderRef> {
    let id = audio_id().ok_or(MediaError::Encoder)?;
    let name = CString::new(format!("oms-a-{}-{}", ticket.epoch(), ticket.nonce()))
        .map_err(|_| MediaError::Setup)?;
    // SAFETY: The media pointer is checked and mixer is validated before reaching the ABI.
    unsafe {
        let input = sys::obs_get_audio();
        if input.is_null() {
            return Err(MediaError::Encoder);
        }
        let encoder = EncoderRef::adopt(sys::obs_audio_encoder_create(
            id.as_ptr(),
            name.as_ptr(),
            config.ptr(),
            usize::from(audio.mixer),
            null_mut(),
        ))?;
        sys::obs_encoder_set_audio(encoder.ptr(), input);
        Ok(encoder)
    }
}

#[cfg(test)]
#[path = "../../../../tests/plugin/nvenc.rs"]
mod nvenc_tests;
