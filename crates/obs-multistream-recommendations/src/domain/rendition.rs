//! Documented SDR H.264 video and stereo AAC recommendations.
//! Keep the reviewed source links and confirmation date in docs/en/platforms.md.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendition {
    pub width: u32,
    pub height: u32,
    pub fps: u8,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub keyframe_sec: u8,
    pub b_frames: u8,
}

impl Rendition {
    #[must_use]
    pub const fn total_kbps(self) -> u32 {
        self.video_kbps.saturating_add(self.audio_kbps)
    }
}
