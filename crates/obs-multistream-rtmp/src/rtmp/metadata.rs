use rtmp_runtime::amf0::Amf0Value;
use rtmp_runtime::client::ClientSession;

use crate::PublishError;

const MAX_FPS: f64 = 240.0;
const FLV_VIDEO_CODEC_AVC: f64 = 7.0;
const FLV_AUDIO_CODEC_AAC: f64 = 10.0;

/// Encodes minimal FLV `onMetaData` for H.264 and AAC streams.
///
/// Audio sample rate and channel count are omitted because the publisher API
/// does not receive verified audio format parameters.
pub(super) fn encode(
    session: &mut ClientSession,
    width: u32,
    height: u32,
    fps: f64,
    video_kbps: u32,
    audio_kbps: u32,
) -> Result<Vec<u8>, PublishError> {
    if width == 0 || height == 0 || !fps.is_finite() || fps <= 0.0 || fps > MAX_FPS {
        return Err(PublishError::Protocol);
    }

    // Standard numeric FLV codec IDs (AVC = 7, AAC = 10) keep the payload
    // minimal and restricted to parameters supplied by the caller.
    let properties = [
        (String::from("width"), Amf0Value::Number(f64::from(width))),
        (String::from("height"), Amf0Value::Number(f64::from(height))),
        (String::from("framerate"), Amf0Value::Number(fps)),
        (
            String::from("videodatarate"),
            Amf0Value::Number(f64::from(video_kbps)),
        ),
        (
            String::from("videocodecid"),
            Amf0Value::Number(FLV_VIDEO_CODEC_AVC),
        ),
        (
            String::from("audiodatarate"),
            Amf0Value::Number(f64::from(audio_kbps)),
        ),
        (
            String::from("audiocodecid"),
            Amf0Value::Number(FLV_AUDIO_CODEC_AAC),
        ),
        (
            String::from("encoder"),
            Amf0Value::String(String::from("obs-multistream-rtmp")),
        ),
    ];

    session
        .send_metadata(&properties)
        .map_err(|_| PublishError::Protocol)
}
