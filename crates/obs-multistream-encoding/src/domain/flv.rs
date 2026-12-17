//! FLV message bodies for OBS's AVC and raw AAC access units.
#[derive(Default)]
pub struct Timeline(Option<i64>);

impl Timeline {
    fn relative_us(&self, dts_usec: i64) -> i128 {
        i128::from(dts_usec) - i128::from(self.0.unwrap_or(dts_usec))
    }

    pub fn timestamp(&mut self, dts_usec: i64) -> u32 {
        let elapsed = self.relative_us(dts_usec).max(0) / 1_000;
        self.0.get_or_insert(dts_usec);
        // Only the transmitted DTS wraps at 2^32 milliseconds.
        elapsed as u32
    }

    /// Quantize presentation and decode times against the same origin before splitting the FLV tag.
    /// OBS advances its PTS and DTS by the timebase numerator, including any frame-rate divisor.
    #[must_use]
    pub fn video_timestamp(
        &mut self,
        dts_usec: i64,
        pts: i64,
        dts: i64,
        denominator: i32,
    ) -> Option<(u32, i32)> {
        if denominator <= 0 {
            return None;
        }
        // Match libobs packet_dts_usec, including truncation toward zero for negative B-frame DTS.
        // Subtracting two pre-rounded millisecond timestamps here creates 32/35 ms jitter at 30 fps.
        let micros = |ticks: i64| i128::from(ticks) * 1_000_000 / i128::from(denominator);
        let decode_us = self.relative_us(dts_usec);
        let presentation_us = decode_us + micros(pts) - micros(dts);
        let decode_ms = decode_us.max(0) / 1_000;
        let offset = i32::try_from(presentation_us.div_euclid(1_000) - decode_ms).ok()?;
        if !valid_composition_time(offset) {
            return None;
        }
        self.0.get_or_insert(dts_usec);
        Some((decode_ms as u32, offset))
    }
}

fn valid_composition_time(offset_ms: i32) -> bool {
    (-8_388_608..=8_388_607).contains(&offset_ms)
}

pub enum PacketKind {
    VideoHeader,
    AudioHeader,
    Video { key: bool, offset_ms: i32 },
    Audio,
}

/// A tag is never partially reused on error. RTMP's message length and the signed AVC
/// composition time are both 24-bit fields.
#[must_use]
pub fn make_tag(out: &mut Vec<u8>, kind: PacketKind, payload: &[u8]) -> bool {
    out.clear();
    if payload.is_empty() || payload.len() > 0xff_ffff - 5 {
        return false;
    }
    match kind {
        PacketKind::VideoHeader => out.extend_from_slice(&[0x17, 0, 0, 0, 0]),
        PacketKind::AudioHeader => out.extend_from_slice(&[0xaf, 0]),
        PacketKind::Audio => out.extend_from_slice(&[0xaf, 1]),
        PacketKind::Video { key, offset_ms } => {
            if !valid_composition_time(offset_ms) {
                return false;
            }
            let [_, a, b, c] = offset_ms.to_be_bytes();
            out.extend_from_slice(&[if key { 0x17 } else { 0x27 }, 1, a, b, c]);
        }
    }
    out.extend_from_slice(payload);
    true
}
