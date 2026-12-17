pub mod admission;
pub mod platforms;
pub mod rendition;

/// Preserve the original public paths while platform-specific rules live in their own modules.
pub mod profiles {
    pub use super::platforms::chzzk::{CHZZK_1080P, CHZZK_H264_RULES, chzzk};
    pub use super::platforms::youtube::{YOUTUBE_H264_RULES, YouTubeRule, youtube, youtube_kbps};
    pub use super::rendition::Rendition;
}
