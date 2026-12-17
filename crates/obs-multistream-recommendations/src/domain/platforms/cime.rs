//! H.264 and AAC recommendations from the [CI.ME streaming guide](https://guide.ci.me/streamer-guide/stream-settings).

use crate::domain::rendition::Rendition;

/// Metadata for CI.ME basic 1080p60 broadcasts using OBS Amazon IVS + Multitrack Video.
/// Video bitrate is negotiated adaptively by IVS, so no fixed `Rendition` is exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CimeStandard {
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u8,
    pub keyframe_sec: u8,
    /// Upper bound documented for stereo AAC; IVS multitrack does not fix one video CBR rate.
    pub max_audio_kbps: u32,
    pub uses_ivs_multitrack: bool,
}

impl CimeStandard {
    pub const OFFICIAL: Self = Self {
        max_width: 1920,
        max_height: 1080,
        max_fps: 60,
        keyframe_sec: 1,
        max_audio_kbps: 160,
        uses_ivs_multitrack: true,
    };
}

/// Direct fixed-CBR CI.ME presets outside the adaptive IVS Multitrack basic tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CimeMode {
    Premium,
    UhdStable,
    UhdBalanced,
    UhdQuality,
    UhdMax,
}

impl CimeMode {
    pub const AUDIO_SAMPLE_RATE_HZ: u32 = 48_000;
    pub const MAX_UHD_VIDEO_KBPS: u32 = 35_000;
    /// Advisory symmetric line speed from the 4K guide; callers must not treat it as an app cap.
    pub const UHD_GUIDE_MIN_SYMMETRIC_MBPS: u32 = 500;

    pub const ALL: [Self; 5] = [
        Self::Premium,
        Self::UhdStable,
        Self::UhdBalanced,
        Self::UhdQuality,
        Self::UhdMax,
    ];

    /// Returns the documented CBR H.264 + 48 kHz AAC rendition for this direct mode.
    #[must_use]
    pub const fn rendition(self) -> Rendition {
        match self {
            // The guide omits B-frames for Premium; seed 2 and let callers preserve a compatible setting.
            Self::Premium => cime_rendition(1920, 1080, 8_500, 2),
            Self::UhdStable => cime_rendition(3840, 2160, 25_000, 0),
            Self::UhdBalanced => cime_rendition(3840, 2160, 28_000, 2),
            Self::UhdQuality => cime_rendition(3840, 2160, 32_000, 2),
            Self::UhdMax => cime_rendition(3840, 2160, Self::MAX_UHD_VIDEO_KBPS, 2),
        }
    }

    /// Combined CBR video and AAC audio bitrate in kbps for upload budget checks.
    #[must_use]
    pub const fn media_budget_kbps(self) -> u32 {
        self.rendition().total_kbps()
    }

    #[must_use]
    pub const fn is_uhd(self) -> bool {
        !matches!(self, Self::Premium)
    }

    /// True when the guide does not mandate a B-frame value and the rendition carries a local seed.
    #[must_use]
    pub const fn preserves_caller_b_frames(self) -> bool {
        matches!(self, Self::Premium)
    }

    /// Advisory minimum symmetric line speed in Mbps documented for 4K modes, not a hard cap.
    #[must_use]
    pub const fn guide_min_symmetric_line_mbps(self) -> Option<u32> {
        if self.is_uhd() {
            Some(Self::UHD_GUIDE_MIN_SYMMETRIC_MBPS)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn fits_media_budget(self, available_media_kbps: u32) -> bool {
        self.media_budget_kbps() <= available_media_kbps
    }

    /// Picks the highest direct mode that fits the caller's budgeted upload media rate.
    #[must_use]
    pub const fn highest_for_media_budget(available_media_kbps: u32) -> Option<Self> {
        if available_media_kbps >= Self::UhdMax.media_budget_kbps() {
            Some(Self::UhdMax)
        } else if available_media_kbps >= Self::UhdQuality.media_budget_kbps() {
            Some(Self::UhdQuality)
        } else if available_media_kbps >= Self::UhdBalanced.media_budget_kbps() {
            Some(Self::UhdBalanced)
        } else if available_media_kbps >= Self::UhdStable.media_budget_kbps() {
            Some(Self::UhdStable)
        } else if available_media_kbps >= Self::Premium.media_budget_kbps() {
            Some(Self::Premium)
        } else {
            None
        }
    }
}

const fn cime_rendition(width: u32, height: u32, video_kbps: u32, b_frames: u8) -> Rendition {
    Rendition {
        width,
        height,
        fps: 60,
        video_kbps,
        audio_kbps: 320,
        keyframe_sec: 1,
        b_frames,
    }
}
