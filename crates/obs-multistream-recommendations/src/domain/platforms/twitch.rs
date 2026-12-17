//! [Twitch's single-stream NVENC guidelines](https://help.twitch.tv/articles/en_US/Knowledge/broadcasting-guidelines) cover H.264 without Enhanced Broadcasting.
//! Audio defaults to 96 kbps AAC-LC for maximum viewer compatibility. 160 kbps is the documented ceiling.
use crate::domain::rendition::Rendition;

/// The [ingest template](https://dev.twitch.tv/docs/video-broadcast/reference/ingest/) includes a private key segment that must stay out of the saved URL.
pub const TWITCH_RTMPS_SERVER: &str = "rtmps://ingest.global-contribute.live-video.net/app";

/// Maximum documented AAC-LC audio bitrate for standard Twitch ingest.
pub const TWITCH_MAX_AUDIO_KBPS: u32 = 160;

/// Baseline AAC-LC bitrate recommended by Twitch for maximum client compatibility.
const TWITCH_COMPAT_AUDIO_KBPS: u32 = 96;

const fn rule(width: u32, height: u32, fps: u8, video_kbps: u32) -> Rendition {
    Rendition {
        width,
        height,
        fps,
        video_kbps,
        audio_kbps: TWITCH_COMPAT_AUDIO_KBPS,
        keyframe_sec: 2,
        b_frames: 2,
    }
}

/// Official NVENC CBR H.264 tiers ordered from highest resolution and frame rate downward.
pub const TWITCH_H264_RULES: [Rendition; 8] = [
    rule(1920, 1080, 60, 6_000),
    rule(1920, 1080, 50, 6_000),
    rule(1920, 1080, 30, 4_500),
    rule(1920, 1080, 25, 4_500),
    rule(1280, 720, 60, 4_500),
    rule(1280, 720, 50, 4_500),
    rule(1280, 720, 30, 3_000),
    rule(1280, 720, 25, 3_000),
];

/// Returns an official Twitch rendition only for an exact documented `(height, fps)` pair.
#[must_use]
pub fn twitch(height: u32, fps: u8) -> Option<Rendition> {
    TWITCH_H264_RULES
        .into_iter()
        .find(|r| r.height == height && r.fps == fps)
}
