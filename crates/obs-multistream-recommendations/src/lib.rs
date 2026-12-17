//! H.264 platform profiles and admission rules without GUI or transport dependencies.
pub mod domain;
pub use domain::admission::{Decision, Plan, affordable, available_kbps, chzzk_youtube_60fps};
pub use domain::platforms::chzzk::{CHZZK_1080P, CHZZK_H264_RULES, chzzk};
pub use domain::platforms::cime::{CimeMode, CimeStandard};
pub use domain::platforms::twitch::{
    TWITCH_H264_RULES, TWITCH_MAX_AUDIO_KBPS, TWITCH_RTMPS_SERVER, twitch,
};
pub use domain::platforms::youtube::{YOUTUBE_H264_RULES, YouTubeRule, youtube, youtube_kbps};
pub use domain::rendition::Rendition;
