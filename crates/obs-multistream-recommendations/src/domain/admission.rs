//! Admission decisions for two additional hardware-encoded H.264 streams.
use super::{
    platforms::chzzk::CHZZK_1080P,
    platforms::youtube::{YOUTUBE_720P60, YOUTUBE_1080P60},
    rendition::Rendition,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Both1080p,
    YouTube720p,
    ReviewSharedVideo,
    Hold,
}

/// Difference between a plan fitting and being preferred matters: the shared
/// rendition uses CHZZK's video settings and needs explicit user confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    Native1080,
    Lower720,
    Shared1080,
}

impl Plan {
    /// Prefer independent, platform-recommended video whenever two sessions fit.
    pub const PREFERENCE: [Self; 3] = [Self::Native1080, Self::Lower720, Self::Shared1080];

    #[must_use]
    pub const fn chzzk(self) -> Rendition {
        CHZZK_1080P
    }

    #[must_use]
    pub const fn youtube(self) -> Rendition {
        match self {
            Self::Native1080 => YOUTUBE_1080P60.rendition,
            Self::Lower720 => YOUTUBE_720P60.rendition,
            Self::Shared1080 => Rendition {
                audio_kbps: YOUTUBE_1080P60.rendition.audio_kbps,
                ..CHZZK_1080P
            },
        }
    }

    #[must_use]
    pub const fn required_video_sessions(self) -> u8 {
        match self {
            Self::Native1080 | Self::Lower720 => 2,
            Self::Shared1080 => 1,
        }
    }

    /// Shared encoders still transmit one full bitstream per destination.
    #[must_use]
    pub const fn additional_kbps(self) -> u32 {
        self.chzzk()
            .total_kbps()
            .saturating_add(self.youtube().total_kbps())
    }

    #[must_use]
    pub fn fits(self, upload_kbps: u32, reserved_kbps: u32, free_video_sessions: u8) -> bool {
        free_video_sessions >= self.required_video_sessions()
            && available_kbps(upload_kbps, reserved_kbps) >= u64::from(self.additional_kbps())
    }
}

/// Reserve 20% of sustained upload capacity, then deduct existing traffic.
/// Widen before multiplication and round down to avoid overstating capacity.
#[must_use]
pub fn available_kbps(upload_kbps: u32, reserved_kbps: u32) -> u64 {
    (u64::from(upload_kbps) * 4 / 5).saturating_sub(u64::from(reserved_kbps))
}

#[must_use]
pub fn affordable(upload_kbps: u32, reserved_kbps: u32, free_video_sessions: u8) -> Option<Plan> {
    Plan::PREFERENCE
        .into_iter()
        .find(|p| p.fits(upload_kbps, reserved_kbps, free_video_sessions))
}

#[must_use]
pub fn chzzk_youtube_60fps(
    upload_kbps: u32,
    reserved_kbps: u32,
    free_video_sessions: u8,
) -> Decision {
    match affordable(upload_kbps, reserved_kbps, free_video_sessions) {
        Some(Plan::Native1080) => Decision::Both1080p,
        Some(Plan::Lower720) => Decision::YouTube720p,
        Some(Plan::Shared1080) => Decision::ReviewSharedVideo,
        None => Decision::Hold,
    }
}
