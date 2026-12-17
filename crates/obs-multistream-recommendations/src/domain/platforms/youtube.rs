//! [YouTube Live's H.264 table](https://support.google.com/youtube/answer/2853702) distinguishes minimum and recommended rates.
use crate::domain::rendition::Rendition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YouTubeRule {
    /// Minimum video rate, distinct from the preferred value in the rendition.
    pub min_kbps: u32,
    pub rendition: Rendition,
}

const fn rule(width: u32, height: u32, fps: u8, min_kbps: u32, video_kbps: u32) -> YouTubeRule {
    YouTubeRule {
        min_kbps,
        rendition: Rendition {
            width,
            height,
            fps,
            video_kbps,
            audio_kbps: 128,
            keyframe_sec: 2,
            b_frames: 2,
        },
    }
}

pub(in crate::domain) const YOUTUBE_1080P60: YouTubeRule = rule(1920, 1080, 60, 6_000, 17_000);
pub(in crate::domain) const YOUTUBE_720P60: YouTubeRule = rule(1280, 720, 60, 3_000, 8_000);

pub const YOUTUBE_H264_RULES: [YouTubeRule; 10] = [
    rule(3840, 2160, 60, 14_000, 50_000),
    rule(3840, 2160, 30, 11_000, 42_000),
    rule(2560, 1440, 60, 8_000, 34_000),
    rule(2560, 1440, 30, 7_000, 21_000),
    YOUTUBE_1080P60,
    rule(1920, 1080, 30, 5_000, 14_000),
    YOUTUBE_720P60,
    rule(1280, 720, 30, 3_000, 8_000),
    rule(854, 480, 30, 400, 4_000),
    rule(640, 360, 30, 400, 4_000),
];

/// Only an exact catalogue entry may be presented as official guidance.
#[must_use]
pub fn youtube(height: u32, fps: u8) -> Option<YouTubeRule> {
    YOUTUBE_H264_RULES
        .into_iter()
        .find(|r| r.rendition.height == height && r.rendition.fps == fps)
}

#[must_use]
pub fn youtube_kbps(height: u32, fps: u8) -> Option<(u32, u32)> {
    youtube(height, fps).map(|r| (r.min_kbps, r.rendition.video_kbps))
}
