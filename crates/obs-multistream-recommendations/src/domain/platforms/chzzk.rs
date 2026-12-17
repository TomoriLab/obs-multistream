//! CHZZK H.264 settings from [NAVER's OBS guide](https://ssl.pstatic.net/static/nng/glive/doc/%EC%B9%98%EC%A7%80%EC%A7%81_%EC%A0%84%EC%9A%A9_OBS_%EC%84%A4%EC%A0%95_%EA%B0%80%EC%9D%B4%EB%93%9C.pdf).
use crate::domain::rendition::Rendition;

/// The CHZZK guide also recommends 30 fps for machines that cannot sustain 60 fps.
pub const CHZZK_1080P: Rendition = Rendition {
    width: 1920,
    height: 1080,
    fps: 60,
    video_kbps: 8_000,
    audio_kbps: 192,
    keyframe_sec: 1,
    b_frames: 0,
};

pub const CHZZK_H264_RULES: [Rendition; 2] = [
    CHZZK_1080P,
    Rendition {
        fps: 30,
        ..CHZZK_1080P
    },
];

#[must_use]
pub fn chzzk(height: u32, fps: u8) -> Option<Rendition> {
    CHZZK_H264_RULES
        .into_iter()
        .find(|r| r.height == height && r.fps == fps)
}
