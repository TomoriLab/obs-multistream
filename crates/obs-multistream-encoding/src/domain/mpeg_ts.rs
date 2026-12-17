//! Pure MPEG-TS muxer for H.264 Annex B video and AAC-LC audio over SRT.

use std::fmt;

const TS_SYNC_BYTE: u8 = 0x47;
const TS_PACKET_SIZE: usize = 188;
const TS_PAYLOAD_SIZE: usize = 184;
const TS_PCR_PAYLOAD_SIZE: usize = 176;

const PID_PAT: u16 = 0;
const PID_PMT: u16 = 4096;
const PID_VIDEO: u16 = 256;
const PID_AUDIO: u16 = 257;

const STREAM_TYPE_H264: u8 = 0x1b;
const STREAM_TYPE_AAC_ADTS: u8 = 0x0f;
const STREAM_ID_VIDEO: u8 = 0xe0;
const STREAM_ID_AUDIO: u8 = 0xc0;

const H264_AUD: [u8; 6] = [0x00, 0x00, 0x00, 0x01, 0x09, 0xf0];

const PTS_MODULO: u64 = 1u64 << 33;
const PCR_27M_MODULO: u128 = (1u128 << 33) * 300;

/// Keep PCR safely ahead of DTS and absorb negative initial B-frame DTS values.
const INITIAL_DTS_OFFSET_US: i128 = 700_000;
const PCR_LEAD_US: i128 = 100_000;
const PSI_REPEAT_INTERVAL_US: i128 = 100_000;

/// Bounded payload limits to guard worker memory and ADTS 13-bit frame length.
const MAX_VIDEO_ACCESS_UNIT_LEN: usize = 16 * 1024 * 1024;
const MAX_AUDIO_CONFIG_LEN: usize = 64;
const ADTS_HEADER_LEN: usize = 7;
const MAX_ADTS_FRAME_LEN: usize = 8191;
const MAX_RAW_AAC_LEN: usize = MAX_ADTS_FRAME_LEN - ADTS_HEADER_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    EmptyPayload,
    PayloadTooLarge,
    MalformedVideo,
    InvalidTimestamp,
    MissingAudioConfig,
    UnsupportedAudioConfig,
    MalformedAudio,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPayload => f.write_str("media payload is empty"),
            Self::PayloadTooLarge => f.write_str("media payload exceeds bounded limit"),
            Self::MalformedVideo => f.write_str("video payload is not valid H.264 Annex B"),
            Self::InvalidTimestamp => f.write_str("invalid media timestamp or composition offset"),
            Self::MissingAudioConfig => f.write_str("AAC AudioSpecificConfig has not been set"),
            Self::UnsupportedAudioConfig => {
                f.write_str("unsupported audio configuration; only AAC-LC is supported")
            }
            Self::MalformedAudio => f.write_str("malformed AAC/ADTS audio frame"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy)]
struct AudioConfig {
    /// ADTS profile field equals audioObjectType - 1 (1 for AAC-LC).
    profile: u8,
    sampling_freq_index: u8,
    channel_config: u8,
}

#[derive(Debug, Default)]
pub struct Mux {
    origin_us: Option<i64>,
    last_psi_us: Option<i64>,
    audio_config: Option<AudioConfig>,
    video_config: Vec<u8>,
    cc_pat: u8,
    cc_pmt: u8,
    cc_video: u8,
    cc_audio: u8,
}

impl Mux {
    /// Cache parameter sets outside the encoder so RTMP and SRT can share the same access units.
    pub fn set_video_config(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > 65_536 {
            return Err(Error::PayloadTooLarge);
        }
        let mut config = Vec::with_capacity(bytes.len());
        if let [1, _, _, _, _, count, tail @ ..] = bytes {
            let tail = parameter_sets(&mut config, tail, count & 31, 7)?;
            let Some((&count, tail)) = tail.split_first() else {
                return Err(Error::MalformedVideo);
            };
            parameter_sets(&mut config, tail, count, 8)?;
        } else {
            let mut rest = bytes;
            let mut types = 0;
            while let Some((unit, tail)) = nal(rest) {
                if let Some(ty @ (7 | 8)) = unit.first().map(|v| v & 0x1f) {
                    config.extend_from_slice(&[0, 0, 0, 1]);
                    config.extend_from_slice(unit);
                    types |= 1 << (ty - 7);
                }
                rest = tail;
            }
            if types != 3 || !rest.is_empty() {
                return Err(Error::MalformedVideo);
            }
        }
        self.video_config = config;
        Ok(())
    }

    /// Parse and store an ISO/IEC 14496-3 AudioSpecificConfig for AAC-LC ADTS framing.
    pub fn set_audio_config(&mut self, asc: &[u8]) -> Result<(), Error> {
        if asc.len() > MAX_AUDIO_CONFIG_LEN {
            return Err(Error::PayloadTooLarge);
        }
        let &[b0, b1, ..] = asc else {
            return Err(Error::UnsupportedAudioConfig);
        };

        let audio_object_type = (b0 >> 3) & 0x1f;
        let sampling_freq_index = ((b0 & 0x07) << 1) | ((b1 >> 7) & 0x01);
        let channel_config = (b1 >> 3) & 0x0f;

        // ADTS supports AAC-LC (object type 2), standard frequency indices 0..=12, and channels 1..=7.
        if audio_object_type != 2 || sampling_freq_index > 12 || !(1..=7).contains(&channel_config)
        {
            return Err(Error::UnsupportedAudioConfig);
        }

        self.audio_config = Some(AudioConfig {
            profile: audio_object_type - 1,
            sampling_freq_index,
            channel_config,
        });
        Ok(())
    }

    /// Mux one H.264 Annex B access unit into 188-byte TS packets appended to `out`.
    pub fn video(
        &mut self,
        out: &mut Vec<u8>,
        annex_b: &[u8],
        dts_us: i64,
        composition_us: i64,
        key: bool,
    ) -> Result<(), Error> {
        if annex_b.is_empty() {
            return Err(Error::EmptyPayload);
        }
        if annex_b.len() > MAX_VIDEO_ACCESS_UNIT_LEN {
            return Err(Error::PayloadTooLarge);
        }
        if composition_us < 0 || dts_us.checked_add(composition_us).is_none() {
            return Err(Error::InvalidTimestamp);
        }

        let has_aud = inspect_annex_b_leading_nal(annex_b)?;
        let origin_us = self.origin_us.unwrap_or(dts_us);
        let shifted_dts_us = (i128::from(dts_us) - i128::from(origin_us)) + INITIAL_DTS_OFFSET_US;
        let shifted_pts_us = shifted_dts_us + i128::from(composition_us);
        let shifted_pcr_us = shifted_dts_us - PCR_LEAD_US;
        if shifted_pcr_us < 0 {
            return Err(Error::InvalidTimestamp);
        }

        let pts_90k = us_to_90k(shifted_pts_us);
        let dts_90k = us_to_90k(shifted_dts_us);
        let (pcr_base, pcr_ext) = us_to_pcr(shifted_pcr_us);

        let emit_psi = self.should_emit_psi(dts_us, key);
        let mut pes_header_buf = [0u8; 19];
        let pes_header_len =
            encode_video_pes_header(&mut pes_header_buf, pts_90k, dts_90k, composition_us > 0);
        let pes_header = pes_header_buf.get(..pes_header_len).unwrap_or(&[]);
        let mut data = annex_b;
        let mut aud_slice: &[u8] = if has_aud { &[] } else { &H264_AUD };
        let mut headers: &[u8] = &[];
        if key && !self.video_config.is_empty() {
            if has_aud {
                (_, data) = nal(data).ok_or(Error::MalformedVideo)?;
                inspect_annex_b_leading_nal(data)?;
                aud_slice = &H264_AUD;
            }
            if !matches!(data, [0, 0, 1, header, ..] | [0, 0, 0, 1, header, ..] if header & 31 == 7)
            {
                headers = &self.video_config;
            }
        }

        let total_pes_bytes = pes_header
            .len()
            .saturating_add(aud_slice.len())
            .saturating_add(headers.len())
            .saturating_add(data.len());
        let video_packets = 1usize.saturating_add(
            total_pes_bytes
                .saturating_sub(TS_PCR_PAYLOAD_SIZE)
                .div_ceil(TS_PAYLOAD_SIZE),
        );
        let total_packets = video_packets.saturating_add(if emit_psi { 2 } else { 0 });
        out.reserve(total_packets.saturating_mul(TS_PACKET_SIZE));

        // Commit state only after all validation succeeds.
        self.origin_us = Some(origin_us);
        if emit_psi {
            Self::write_pat(&mut self.cc_pat, out);
            Self::write_pmt(&mut self.cc_pmt, out);
            self.last_psi_us = Some(dts_us);
        }

        let mut chain = PayloadChain([pes_header, aud_slice, headers, data]);
        Self::write_video_packets(&mut self.cc_video, out, &mut chain, pcr_base, pcr_ext, key);
        Ok(())
    }

    /// Mux one raw AAC-LC or ADTS-framed audio access unit into 188-byte TS packets appended to `out`.
    pub fn audio(
        &mut self,
        out: &mut Vec<u8>,
        raw_or_adts: &[u8],
        dts_us: i64,
    ) -> Result<(), Error> {
        if raw_or_adts.is_empty() {
            return Err(Error::EmptyPayload);
        }

        let adts_buf;
        let adts_prefix: &[u8] = match classify_audio_input(raw_or_adts)? {
            AudioInput::AdtsFramed => &[],
            AudioInput::RawAac => {
                let config = self.audio_config.ok_or(Error::MissingAudioConfig)?;
                if raw_or_adts.len() > MAX_RAW_AAC_LEN {
                    return Err(Error::PayloadTooLarge);
                }
                let frame_len = raw_or_adts.len() + ADTS_HEADER_LEN;
                adts_buf = encode_adts_header(config, frame_len);
                &adts_buf
            }
        };

        let adts_total_len = adts_prefix.len().saturating_add(raw_or_adts.len());
        let pes_packet_len =
            u16::try_from(adts_total_len.saturating_add(8)).map_err(|_| Error::PayloadTooLarge)?;

        let origin_us = self.origin_us.unwrap_or(dts_us);
        let shifted_pts_us = (i128::from(dts_us) - i128::from(origin_us)) + INITIAL_DTS_OFFSET_US;
        if shifted_pts_us < 0 {
            return Err(Error::InvalidTimestamp);
        }
        let pts_90k = us_to_90k(shifted_pts_us);

        let emit_psi = self.should_emit_psi(dts_us, false);
        let pes_header = encode_audio_pes_header(pes_packet_len, pts_90k);

        let total_pes_bytes = pes_header.len().saturating_add(adts_total_len);
        let audio_packets = total_pes_bytes.div_ceil(TS_PAYLOAD_SIZE);
        let total_packets = audio_packets.saturating_add(if emit_psi { 2 } else { 0 });
        out.reserve(total_packets.saturating_mul(TS_PACKET_SIZE));

        self.origin_us = Some(origin_us);
        if emit_psi {
            Self::write_pat(&mut self.cc_pat, out);
            Self::write_pmt(&mut self.cc_pmt, out);
            self.last_psi_us = Some(dts_us);
        }

        let mut chain = PayloadChain([&pes_header, adts_prefix, &[], raw_or_adts]);
        self.write_audio_packets(out, &mut chain);
        Ok(())
    }

    fn should_emit_psi(&self, dts_us: i64, force_key: bool) -> bool {
        if force_key {
            return true;
        }
        match self.last_psi_us {
            None => true,
            Some(last_us) => i128::from(dts_us) - i128::from(last_us) >= PSI_REPEAT_INTERVAL_US,
        }
    }

    fn write_pat(counter: &mut u8, out: &mut Vec<u8>) {
        let cc = next_cc(counter);
        let section_body: [u8; 12] = [
            0x00, // table_id: PAT
            0xb0,
            0x0d, // section_syntax_indicator=1, section_length=13
            0x00,
            0x01, // transport_stream_id=1
            0xc1, // version=0, current_next=1
            0x00, // section_number=0
            0x00, // last_section_number=0
            0x00,
            0x01, // program_number=1
            0xe0 | ((PID_PMT >> 8) as u8 & 0x1f),
            (PID_PMT & 0xff) as u8,
        ];
        let crc = crc32_mpeg2(&section_body).to_be_bytes();

        out.extend_from_slice(&ts_header(PID_PAT, true, 0b01, cc));
        out.push(0x00); // pointer_field
        out.extend_from_slice(&section_body);
        out.extend_from_slice(&crc);
        out.resize(out.len().saturating_add(TS_PAYLOAD_SIZE - 1 - 12 - 4), 0xff);
    }

    fn write_pmt(counter: &mut u8, out: &mut Vec<u8>) {
        let cc = next_cc(counter);
        let section_body: [u8; 22] = [
            0x02, // table_id: PMT
            0xb0,
            0x17, // section_syntax_indicator=1, section_length=23
            0x00,
            0x01, // program_number=1
            0xc1, // version=0, current_next=1
            0x00, // section_number=0
            0x00, // last_section_number=0
            0xe0 | ((PID_VIDEO >> 8) as u8 & 0x1f),
            (PID_VIDEO & 0xff) as u8, // PCR_PID
            0xf0,
            0x00, // program_info_length=0
            STREAM_TYPE_H264,
            0xe0 | ((PID_VIDEO >> 8) as u8 & 0x1f),
            (PID_VIDEO & 0xff) as u8,
            0xf0,
            0x00, // ES_info_length=0
            STREAM_TYPE_AAC_ADTS,
            0xe0 | ((PID_AUDIO >> 8) as u8 & 0x1f),
            (PID_AUDIO & 0xff) as u8,
            0xf0,
            0x00, // ES_info_length=0
        ];
        let crc = crc32_mpeg2(&section_body).to_be_bytes();

        out.extend_from_slice(&ts_header(PID_PMT, true, 0b01, cc));
        out.push(0x00); // pointer_field
        out.extend_from_slice(&section_body);
        out.extend_from_slice(&crc);
        out.resize(out.len().saturating_add(TS_PAYLOAD_SIZE - 1 - 22 - 4), 0xff);
    }

    fn write_video_packets(
        counter: &mut u8,
        out: &mut Vec<u8>,
        chain: &mut PayloadChain<'_>,
        pcr_base: u64,
        pcr_ext: u16,
        key: bool,
    ) {
        // First packet always carries PUSI, PCR, and RAI on keyframes for midstream recovery.
        let cc = next_cc(counter);
        let first_payload = chain.remaining().min(TS_PCR_PAYLOAD_SIZE);
        let stuffing = TS_PCR_PAYLOAD_SIZE - first_payload;
        let af_len = (7 + stuffing) as u8;
        let af_flags = if key { 0x50 } else { 0x10 };
        let pcr_bytes = encode_pcr(pcr_base, pcr_ext);

        out.extend_from_slice(&ts_header(PID_VIDEO, true, 0b11, cc));
        out.push(af_len);
        out.push(af_flags);
        out.extend_from_slice(&pcr_bytes);
        if stuffing > 0 {
            out.resize(out.len().saturating_add(stuffing), 0xff);
        }
        chain.write_next(out, first_payload);

        while chain.remaining() > 0 {
            let cc = next_cc(counter);
            write_continuation_packet(out, PID_VIDEO, false, cc, chain);
        }
    }

    fn write_audio_packets(&mut self, out: &mut Vec<u8>, chain: &mut PayloadChain<'_>) {
        let mut first = true;
        while chain.remaining() > 0 {
            let cc = next_cc(&mut self.cc_audio);
            write_continuation_packet(out, PID_AUDIO, first, cc, chain);
            first = false;
        }
    }
}

enum AudioInput {
    RawAac,
    AdtsFramed,
}

/// Inspect the leading Annex B start code and NAL header; returns `Ok(true)` if an AUD is present.
fn inspect_annex_b_leading_nal(annex_b: &[u8]) -> Result<bool, Error> {
    let nal_header = match annex_b {
        [0x00, 0x00, 0x01, header, ..] => *header,
        [0x00, 0x00, 0x00, 0x01, header, ..] => *header,
        _ => return Err(Error::MalformedVideo),
    };

    // H.264 forbidden_zero_bit must be 0 and nal_unit_type 0 is unspecified.
    if (nal_header & 0x80) != 0 {
        return Err(Error::MalformedVideo);
    }
    let nal_type = nal_header & 0x1f;
    if nal_type == 0 {
        return Err(Error::MalformedVideo);
    }
    Ok(nal_type == 9)
}

fn classify_audio_input(data: &[u8]) -> Result<AudioInput, Error> {
    // ADTS syncword is 0xFFF with 2-bit layer == 00; valid raw AAC frames do not start with 0xFFF.
    let &[b0, b1, ..] = data else {
        return Ok(AudioInput::RawAac);
    };
    if b0 != 0xff || (b1 & 0xf6) != 0xf0 {
        return Ok(AudioInput::RawAac);
    }

    let &[_, _, b2, b3, b4, b5, _, ..] = data else {
        return Err(Error::MalformedAudio);
    };

    let protection_absent = (b1 & 0x01) != 0;
    let header_len = if protection_absent { 7usize } else { 9usize };
    let profile = (b2 >> 6) & 0x03;
    let sampling_freq_index = (b2 >> 2) & 0x0f;
    let channel_config = ((b2 & 0x01) << 2) | ((b3 >> 6) & 0x03);
    let frame_len = (usize::from(b3 & 0x03) << 11) | (usize::from(b4) << 3) | usize::from(b5 >> 5);

    if frame_len != data.len() || frame_len <= header_len {
        return Err(Error::MalformedAudio);
    }
    if profile != 1 || sampling_freq_index > 12 || !(1..=7).contains(&channel_config) {
        return Err(Error::UnsupportedAudioConfig);
    }
    Ok(AudioInput::AdtsFramed)
}

fn encode_adts_header(config: AudioConfig, frame_len: usize) -> [u8; ADTS_HEADER_LEN] {
    let profile = config.profile & 0x03;
    let freq = config.sampling_freq_index & 0x0f;
    let ch = config.channel_config & 0x07;
    [
        0xff,
        0xf1, // MPEG-4, layer 0, protection_absent=1
        (profile << 6) | (freq << 2) | ((ch >> 2) & 0x01),
        ((ch & 0x03) << 6) | (((frame_len >> 11) & 0x03) as u8),
        ((frame_len >> 3) & 0xff) as u8,
        (((frame_len & 0x07) as u8) << 5) | 0x1f,
        0xfc, // buffer_fullness=0x7ff (VBR), 1 raw data block
    ]
}

fn encode_video_pes_header(
    buf: &mut [u8; 19],
    pts_90k: u64,
    dts_90k: u64,
    include_dts: bool,
) -> usize {
    let pts = encode_ts33(if include_dts { 0b0011 } else { 0b0010 }, pts_90k);
    if include_dts {
        let dts = encode_ts33(0b0001, dts_90k);
        *buf = [
            0x00,
            0x00,
            0x01,
            STREAM_ID_VIDEO,
            0x00,
            0x00, // Unbounded video PES length is permitted by ISO/IEC 13818-1.
            0x80,
            0xc0, // PTS and DTS
            10,
            pts[0],
            pts[1],
            pts[2],
            pts[3],
            pts[4],
            dts[0],
            dts[1],
            dts[2],
            dts[3],
            dts[4],
        ];
        19
    } else {
        *buf = [
            0x00,
            0x00,
            0x01,
            STREAM_ID_VIDEO,
            0x00,
            0x00,
            0x80,
            0x80, // PTS only
            5,
            pts[0],
            pts[1],
            pts[2],
            pts[3],
            pts[4],
            0,
            0,
            0,
            0,
            0,
        ];
        14
    }
}

fn encode_audio_pes_header(pes_packet_len: u16, pts_90k: u64) -> [u8; 14] {
    let [len_hi, len_lo] = pes_packet_len.to_be_bytes();
    let [p0, p1, p2, p3, p4] = encode_ts33(0b0010, pts_90k);
    [
        0x00,
        0x00,
        0x01,
        STREAM_ID_AUDIO,
        len_hi,
        len_lo,
        0x80,
        0x80, // PTS only
        5,
        p0,
        p1,
        p2,
        p3,
        p4,
    ]
}

fn encode_ts33(prefix: u8, ts: u64) -> [u8; 5] {
    let ts = ts & (PTS_MODULO - 1);
    [
        (prefix << 4) | ((((ts >> 30) & 0x07) as u8) << 1) | 0x01,
        ((ts >> 22) & 0xff) as u8,
        ((((ts >> 15) & 0x7f) as u8) << 1) | 0x01,
        ((ts >> 7) & 0xff) as u8,
        (((ts & 0x7f) as u8) << 1) | 0x01,
    ]
}

fn encode_pcr(base: u64, ext: u16) -> [u8; 6] {
    let base = base & (PTS_MODULO - 1);
    let ext = ext % 300;
    [
        ((base >> 25) & 0xff) as u8,
        ((base >> 17) & 0xff) as u8,
        ((base >> 9) & 0xff) as u8,
        ((base >> 1) & 0xff) as u8,
        (((base & 0x01) as u8) << 7) | 0x7e | (((ext >> 8) & 0x01) as u8),
        (ext & 0xff) as u8,
    ]
}

fn us_to_90k(us: i128) -> u64 {
    let ticks = (us.saturating_mul(9))
        .div_euclid(100)
        .rem_euclid(i128::from(PTS_MODULO));
    ticks as u64
}

fn us_to_pcr(us: i128) -> (u64, u16) {
    // 1 microsecond equals exactly 27 ticks on the 27 MHz system clock.
    let total = us.saturating_mul(27).rem_euclid(PCR_27M_MODULO as i128) as u64;
    (total / 300, (total % 300) as u16)
}

fn ts_header(pid: u16, pusi: bool, afc: u8, cc: u8) -> [u8; 4] {
    let pusi_bit = if pusi { 0x40 } else { 0x00 };
    [
        TS_SYNC_BYTE,
        pusi_bit | (((pid >> 8) as u8) & 0x1f),
        (pid & 0xff) as u8,
        ((afc & 0x03) << 4) | (cc & 0x0f),
    ]
}

fn next_cc(counter: &mut u8) -> u8 {
    let current = *counter;
    *counter = (current + 1) & 0x0f;
    current
}

fn write_continuation_packet(
    out: &mut Vec<u8>,
    pid: u16,
    pusi: bool,
    cc: u8,
    chain: &mut PayloadChain<'_>,
) {
    let rem = chain.remaining();
    if rem >= TS_PAYLOAD_SIZE {
        out.extend_from_slice(&ts_header(pid, pusi, 0b01, cc));
        chain.write_next(out, TS_PAYLOAD_SIZE);
    } else if rem == TS_PAYLOAD_SIZE - 1 {
        // Exactly one stuffing byte uses adaptation_field_length = 0 with no flags byte.
        out.extend_from_slice(&ts_header(pid, pusi, 0b11, cc));
        out.push(0x00);
        chain.write_next(out, rem);
    } else {
        let af_len = (TS_PAYLOAD_SIZE - 1 - rem) as u8;
        let stuffing = TS_PAYLOAD_SIZE - 2 - rem;
        out.extend_from_slice(&ts_header(pid, pusi, 0b11, cc));
        out.push(af_len);
        out.push(0x00);
        if stuffing > 0 {
            out.resize(out.len().saturating_add(stuffing), 0xff);
        }
        chain.write_next(out, rem);
    }
}

fn crc32_mpeg2(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04c1_1db7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Read directly from the PES header, framing, parameter sets and encoded media.
struct PayloadChain<'a>([&'a [u8]; 4]);

impl PayloadChain<'_> {
    fn remaining(&self) -> usize {
        self.0.iter().map(|part| part.len()).sum()
    }

    fn write_next(&mut self, out: &mut Vec<u8>, mut count: usize) {
        for part in &mut self.0 {
            if count == 0 {
                break;
            }
            let take = count.min(part.len());
            if let Some((head, tail)) = part.split_at_checked(take) {
                out.extend_from_slice(head);
                *part = tail;
                count -= take;
            }
        }
    }
}

fn parameter_sets<'a>(
    out: &mut Vec<u8>,
    mut bytes: &'a [u8],
    count: u8,
    kind: u8,
) -> Result<&'a [u8], Error> {
    if count == 0 {
        return Err(Error::MalformedVideo);
    }
    for _ in 0..count {
        let [a, b, tail @ ..] = bytes else {
            return Err(Error::MalformedVideo);
        };
        let (unit, rest) = tail
            .split_at_checked(usize::from(u16::from_be_bytes([*a, *b])))
            .ok_or(Error::MalformedVideo)?;
        if unit.first().is_none_or(|header| header & 0x9f != kind) {
            return Err(Error::MalformedVideo);
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unit);
        bytes = rest;
    }
    Ok(bytes)
}

fn nal(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let data = match bytes {
        [0, 0, 0, 1, rest @ ..] | [0, 0, 1, rest @ ..] => rest,
        _ => return None,
    };
    let boundary = data
        .windows(3)
        .position(|bytes| bytes == [0, 0, 1])
        .map(|index| {
            if index.checked_sub(1).and_then(|i| data.get(i)) == Some(&0) {
                index - 1
            } else {
                index
            }
        })
        .unwrap_or(data.len());
    data.split_at_checked(boundary)
}
