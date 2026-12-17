//! Separate equality keys for video and audio. A connection never owns a profile exclusively.
use obs_multistream_destinations::{Control, Encoder, Encoding, NvencTuning, Target};

/// Keys include the generation of the underlying OBS media, even across profile reloads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Video {
    pub epoch: u64,
    pub backend: Encoder,
    pub nvenc_tuning: NvencTuning,
    pub device: Option<String>,
    pub width: u32,
    pub height: u32,
    pub kbps: u32,
    pub keyframe_sec: u8,
    pub b_frames: u8,
    pub fps_divisor: u8,
    pub ultra_low_latency: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Audio {
    pub epoch: u64,
    pub mixer: u8,
    pub kbps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub video: Video,
    pub audio: Audio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The adapter must validate and hold fresh references to the active OBS encoders.
    Main,
    Pool(Route),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    HardwareUnavailable,
    RequiresMain,
    InvalidTrack,
    BitrateOutOfRange,
    UnsupportedDevice,
}

impl Plan {
    /// Call with the effective settings after applying the selected preset.
    pub fn resolve(
        target: &Target,
        settings: &Encoding,
        available: &[Encoder],
        epoch: u64,
    ) -> Result<Self, PlanError> {
        if settings.encoder == Encoder::Main {
            return if target.control == Control::Linked {
                Ok(Self::Main)
            } else {
                Err(PlanError::RequiresMain)
            };
        }
        let backend = available
            .iter()
            .copied()
            .find(|candidate| {
                !matches!(candidate, Encoder::Main | Encoder::Auto)
                    && (settings.encoder == Encoder::Auto || settings.encoder == *candidate)
            })
            .ok_or(PlanError::HardwareUnavailable)?;
        // OBS QSV stores TargetKbps in an mfxU16 even when the editor accepts larger values.
        if backend == Encoder::Qsv && u16::try_from(settings.video_kbps).is_err() {
            return Err(PlanError::BitrateOutOfRange);
        }
        // A backend without a device selector must never silently use a different GPU.
        if settings.device.is_some() && !matches!(backend, Encoder::Vaapi | Encoder::Nvenc) {
            return Err(PlanError::UnsupportedDevice);
        }
        let mixer = settings
            .track
            .checked_sub(1)
            .filter(|&m| m < 6)
            .ok_or(PlanError::InvalidTrack)?;
        // Each sender adds its own transport headers after sharing the raw H.264 and AAC.
        Ok(Self::Pool(Route {
            video: Video {
                epoch,
                backend,
                nvenc_tuning: settings.nvenc_tuning,
                device: settings.device.clone(),
                width: settings.width,
                height: settings.height,
                kbps: settings.video_kbps,
                keyframe_sec: settings.keyframe_sec,
                b_frames: settings.b_frames,
                fps_divisor: settings.fps_divisor,
                // Tuning follows the effective GOP so sharing never depends on a destination label.
                ultra_low_latency: settings.nvenc_tuning == NvencTuning::Standard
                    && settings.keyframe_sec == 1
                    && settings.b_frames == 0
                    && matches!(backend, Encoder::Nvenc | Encoder::Qsv),
            },
            audio: Audio {
                epoch,
                mixer,
                kbps: settings.audio_kbps,
            },
        }))
    }

    #[must_use]
    pub fn pool(self) -> Option<Route> {
        match self {
            Self::Main => None,
            Self::Pool(route) => Some(route),
        }
    }
}
