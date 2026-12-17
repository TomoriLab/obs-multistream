// Fixed packet offsets are assertions against the wire format. A short packet must fail the test.
#![allow(clippy::indexing_slicing, clippy::expect_used)]
use obs_multistream_encoding::domain::mpeg_ts::{Error, Mux};

const TS_PACKET_SIZE: usize = 188;
const PID_PAT: u16 = 0;
const PID_PMT: u16 = 4096;
const PID_VIDEO: u16 = 256;
const PID_AUDIO: u16 = 257;
const PTS_MODULO: u64 = 1u64 << 33;

fn packets(buf: &[u8]) -> Vec<&[u8]> {
    assert_eq!(
        buf.len() % TS_PACKET_SIZE,
        0,
        "output must be whole 188-byte packets"
    );
    buf.as_chunks::<TS_PACKET_SIZE>()
        .0
        .iter()
        .map(|packet| packet.as_slice())
        .collect()
}

fn pid(pkt: &[u8]) -> u16 {
    (u16::from(pkt[1] & 0x1f) << 8) | u16::from(pkt[2])
}

fn pusi(pkt: &[u8]) -> bool {
    (pkt[1] & 0x40) != 0
}

fn afc(pkt: &[u8]) -> u8 {
    (pkt[3] >> 4) & 0x03
}

fn cc(pkt: &[u8]) -> u8 {
    pkt[3] & 0x0f
}

fn payload(pkt: &[u8]) -> &[u8] {
    match afc(pkt) {
        0b01 => &pkt[4..],
        0b11 => {
            let af_len = usize::from(pkt[4]);
            assert!(4 + 1 + af_len <= TS_PACKET_SIZE);
            &pkt[5 + af_len..]
        }
        other => unreachable!("unexpected adaptation field control: {other:#b}"),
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

fn decode_ts33(bytes: &[u8]) -> u64 {
    assert_eq!(bytes[0] & 0x01, 1);
    assert_eq!(bytes[2] & 0x01, 1);
    assert_eq!(bytes[4] & 0x01, 1);
    (u64::from((bytes[0] >> 1) & 0x07) << 30)
        | (u64::from(bytes[1]) << 22)
        | (u64::from(bytes[2] >> 1) << 15)
        | (u64::from(bytes[3]) << 7)
        | u64::from(bytes[4] >> 1)
}

fn decode_pcr(pkt: &[u8]) -> (u64, u16) {
    assert_eq!(afc(pkt), 0b11);
    assert!(pkt[4] >= 7);
    assert_ne!(pkt[5] & 0x10, 0, "PCR flag must be set");
    let b = &pkt[6..12];
    let base = (u64::from(b[0]) << 25)
        | (u64::from(b[1]) << 17)
        | (u64::from(b[2]) << 9)
        | (u64::from(b[3]) << 1)
        | u64::from(b[4] >> 7);
    let ext = (u16::from(b[4] & 0x01) << 8) | u16::from(b[5]);
    (base, ext)
}

fn reassemble_pid(buf: &[u8], target_pid: u16) -> Vec<u8> {
    let mut out = Vec::new();
    for pkt in packets(buf) {
        assert_eq!(pkt[0], 0x47);
        if pid(pkt) == target_pid {
            out.extend_from_slice(payload(pkt));
        }
    }
    out
}

fn sample_keyframe() -> Vec<u8> {
    // Minimal Annex B SPS (type 7) + PPS (type 8) + IDR (type 5).
    vec![
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1e, // SPS
        0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x3c, 0x80, // PPS
        0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x21, // IDR
    ]
}

#[test]
fn pat_and_pmt_headers_and_crc32() {
    let mut mux = Mux::default();
    let mut out = Vec::new();
    mux.video(&mut out, &sample_keyframe(), 0, 0, true)
        .expect("valid access unit");

    let pkts = packets(&out);
    assert!(pkts.len() >= 3);

    // PAT validation.
    let pat = pkts[0];
    assert_eq!(pat[0], 0x47);
    assert_eq!(pid(pat), PID_PAT);
    assert!(pusi(pat));
    assert_eq!(afc(pat), 0b01);
    assert_eq!(pat[4], 0x00, "PAT pointer field");
    assert_eq!(pat[5], 0x00, "PAT table_id");
    let pat_section_len = (usize::from(pat[6] & 0x0f) << 8) | usize::from(pat[7]);
    let pat_section = &pat[5..5 + 3 + pat_section_len];
    let pat_crc_expected = crc32_mpeg2(&pat_section[..pat_section.len() - 4]);
    let pat_crc_actual = u32::from_be_bytes([
        pat_section[pat_section.len() - 4],
        pat_section[pat_section.len() - 3],
        pat_section[pat_section.len() - 2],
        pat_section[pat_section.len() - 1],
    ]);
    assert_eq!(pat_crc_actual, pat_crc_expected);
    assert!(pat[5 + 3 + pat_section_len..].iter().all(|&b| b == 0xff));

    // PMT PID encoded in PAT entry must be 4096 (0x1000).
    let pmt_pid_in_pat = (u16::from(pat[15] & 0x1f) << 8) | u16::from(pat[16]);
    assert_eq!(pmt_pid_in_pat, PID_PMT);

    // PMT validation.
    let pmt = pkts[1];
    assert_eq!(pmt[0], 0x47);
    assert_eq!(pid(pmt), PID_PMT);
    assert!(pusi(pmt));
    assert_eq!(afc(pmt), 0b01);
    assert_eq!(pmt[4], 0x00, "PMT pointer field");
    assert_eq!(pmt[5], 0x02, "PMT table_id");
    let pmt_section_len = (usize::from(pmt[6] & 0x0f) << 8) | usize::from(pmt[7]);
    let pmt_section = &pmt[5..5 + 3 + pmt_section_len];
    let pmt_crc_expected = crc32_mpeg2(&pmt_section[..pmt_section.len() - 4]);
    let pmt_crc_actual = u32::from_be_bytes([
        pmt_section[pmt_section.len() - 4],
        pmt_section[pmt_section.len() - 3],
        pmt_section[pmt_section.len() - 2],
        pmt_section[pmt_section.len() - 1],
    ]);
    assert_eq!(pmt_crc_actual, pmt_crc_expected);
    assert!(pmt[5 + 3 + pmt_section_len..].iter().all(|&b| b == 0xff));

    // Verify PCR PID and elementary stream entries (H.264 on 256, AAC on 257).
    let pcr_pid = (u16::from(pmt_section[8] & 0x1f) << 8) | u16::from(pmt_section[9]);
    assert_eq!(pcr_pid, PID_VIDEO);
    assert_eq!(pmt_section[12], 0x1b, "H.264 stream_type");
    assert_eq!(
        (u16::from(pmt_section[13] & 0x1f) << 8) | u16::from(pmt_section[14]),
        PID_VIDEO
    );
    assert_eq!(pmt_section[17], 0x0f, "AAC ADTS stream_type");
    assert_eq!(
        (u16::from(pmt_section[18] & 0x1f) << 8) | u16::from(pmt_section[19]),
        PID_AUDIO
    );
}

#[test]
fn video_negative_first_dts_bframe_pcr_rai_and_aud() {
    let mut mux = Mux::default();
    let mut out = Vec::new();
    let keyframe = sample_keyframe();

    // Negative first DTS with positive composition offset (typical B-frame reorder).
    mux.video(&mut out, &keyframe, -66_667, 66_667, true)
        .expect("valid access unit");

    let pkts = packets(&out);
    let first_video = pkts
        .iter()
        .copied()
        .find(|p| pid(p) == PID_VIDEO)
        .expect("video PID present");
    assert!(pusi(first_video));
    assert_ne!(first_video[5] & 0x40, 0, "RAI must be set on keyframe");

    let (pcr_base, pcr_ext) = decode_pcr(first_video);
    assert!(pcr_ext < 300);

    let pes = reassemble_pid(&out, PID_VIDEO);
    assert_eq!(&pes[0..4], &[0x00, 0x00, 0x01, 0xe0]);
    assert_eq!(&pes[4..6], &[0x00, 0x00], "unbounded video PES length");
    assert_eq!(pes[7], 0xc0, "both PTS and DTS present");
    assert_eq!(pes[8], 10);

    let pts = decode_ts33(&pes[9..14]);
    let dts = decode_ts33(&pes[14..19]);
    assert!(pcr_base < dts, "PCR must precede DTS safely");
    assert!(
        dts < pts,
        "DTS must precede PTS for positive composition offset"
    );
    assert_eq!(pts - dts, 6000, "66_667us at 90kHz is 6000 ticks");

    // AUD must be prepended once before SPS/PPS/IDR.
    let es = &pes[19..];
    assert_eq!(&es[..6], &[0x00, 0x00, 0x00, 0x01, 0x09, 0xf0]);
    assert_eq!(&es[6..], keyframe.as_slice());

    // Second frame already starts with AUD and has zero composition offset.
    out.clear();
    let with_aud = [
        0x00, 0x00, 0x00, 0x01, 0x09, 0xf0, 0x00, 0x00, 0x01, 0x41, 0x9a,
    ];
    mux.video(&mut out, &with_aud, -33_333, 0, false)
        .expect("valid access unit");

    let pkts2 = packets(&out);
    let v2 = pkts2
        .iter()
        .copied()
        .find(|p| pid(p) == PID_VIDEO)
        .expect("video PID present");
    assert_eq!(v2[5] & 0x40, 0, "RAI must be clear on non-keyframe");

    let pes2 = reassemble_pid(&out, PID_VIDEO);
    assert_eq!(pes2[7], 0x80, "PTS-only when composition_us == 0");
    assert_eq!(pes2[8], 5);
    assert_eq!(
        &pes2[14..],
        &with_aud,
        "existing AUD must not be duplicated"
    );
}

#[test]
fn psi_repeats_on_keyframes_and_every_100ms() {
    let mut mux = Mux::default();
    let frame = [0x00, 0x00, 0x01, 0x41, 0x9a, 0x01];
    let key = sample_keyframe();

    let count_psi = |buf: &[u8]| {
        let pkts = packets(buf);
        let pats = pkts.iter().filter(|p| pid(p) == PID_PAT).count();
        let pmts = pkts.iter().filter(|p| pid(p) == PID_PMT).count();
        (pats, pmts)
    };

    let mut out = Vec::new();
    mux.video(&mut out, &frame, 0, 0, false)
        .expect("valid access unit");
    assert_eq!(count_psi(&out), (1, 1), "initial packet emits PAT/PMT");

    out.clear();
    mux.video(&mut out, &frame, 33_333, 0, false)
        .expect("valid access unit");
    mux.video(&mut out, &frame, 66_666, 0, false)
        .expect("valid access unit");
    assert_eq!(
        count_psi(&out),
        (0, 0),
        "no PSI before 100ms on non-keyframes"
    );

    out.clear();
    mux.video(&mut out, &frame, 100_000, 0, false)
        .expect("valid access unit");
    assert_eq!(count_psi(&out), (1, 1), "PSI repeats at 100ms media time");

    out.clear();
    mux.video(&mut out, &key, 120_000, 0, true)
        .expect("valid access unit");
    assert_eq!(count_psi(&out), (1, 1), "PSI repeats on every keyframe");
}

#[test]
fn timestamp_33bit_wraparound_preserves_deltas() {
    let mut mux = Mux::default();
    let mut out = Vec::new();
    let frame = [0x00, 0x00, 0x01, 0x41, 0x9a];

    // Establish origin at 0.
    mux.video(&mut out, &frame, 0, 0, false)
        .expect("valid access unit");
    out.clear();

    // 2^33 ticks at 90kHz is 95_443_717_688.888... microseconds.
    // Step right across the 33-bit boundary so PCR is just before wrap and PTS is after wrap.
    let near_wrap_us: i64 = 95_443_050_000;
    let composition_us: i64 = 100_000; // 9000 ticks at 90kHz.
    mux.video(&mut out, &frame, near_wrap_us, composition_us, false)
        .expect("valid access unit");

    let pkts = packets(&out);
    let v = pkts
        .iter()
        .copied()
        .find(|p| pid(p) == PID_VIDEO)
        .expect("video PID present");
    let (pcr_base, _) = decode_pcr(v);
    let pes = reassemble_pid(&out, PID_VIDEO);
    let pts = decode_ts33(&pes[9..14]);
    let dts = decode_ts33(&pes[14..19]);

    assert!(pts < PTS_MODULO && dts < PTS_MODULO && pcr_base < PTS_MODULO);
    assert_eq!(pts.wrapping_sub(dts) & (PTS_MODULO - 1), 9000);
    assert_eq!(dts.wrapping_sub(pcr_base) & (PTS_MODULO - 1), 9000);
    // Verify wrap actually occurred between PCR/DTS and PTS.
    assert!(pts < dts || dts < pcr_base);
}

#[test]
fn boundary_sizes_and_adaptation_stuffing() {
    let mut mux = Mux::default();
    mux.set_audio_config(&[0x11, 0x90]).expect("supported AAC");

    // Video total PES sizes covering exact packet and 1-byte stuffing boundaries.
    // With AUD already present and composition_us == 0, total PES = 14 + annex_b.len().
    for total_pes in [175usize, 176, 177, 359, 360] {
        let mut annex_b = vec![0x00, 0x00, 0x00, 0x01, 0x09, 0xf0, 0x00, 0x00, 0x01, 0x41];
        annex_b.resize(total_pes - 14, 0xab);

        let mut out = Vec::new();
        mux.video(&mut out, &annex_b, 0, 0, false)
            .expect("valid access unit");
        let pkts = packets(&out);

        for pkt in &pkts {
            assert_eq!(pkt[0], 0x47);
            if afc(pkt) == 0b11 {
                let af_len = usize::from(pkt[4]);
                if af_len > 1 && (pkt[5] & 0x10) == 0 {
                    assert!(pkt[6..5 + af_len].iter().all(|&b| b == 0xff));
                }
            }
        }

        // Check the 183-byte tail boundary (total_pes = 176 + 183 = 359) uses 1-byte af_len = 0.
        if total_pes == 359 {
            let last = pkts.last().expect("packet present");
            assert_eq!(pid(last), PID_VIDEO);
            assert_eq!(afc(last), 0b11);
            assert_eq!(
                last[4], 0x00,
                "1-byte stuffing must encode adaptation_field_length = 0"
            );
        }

        let pes = reassemble_pid(&out, PID_VIDEO);
        assert_eq!(pes.len(), total_pes);
        assert_eq!(&pes[14..], annex_b.as_slice());
    }

    // Audio total PES sizes covering 182, 183 (af_len=0), 184 (no af), and 185 (2 packets).
    // Total audio PES = 14 (PES header) + 7 (ADTS header) + raw.len().
    for total_pes in [182usize, 183, 184, 185] {
        let raw = vec![0x21u8; total_pes - 21];
        let mut out = Vec::new();
        mux.audio(&mut out, &raw, 20_000)
            .expect("valid access unit");

        let pkts = packets(&out);
        let audio_pkts: Vec<&[u8]> = pkts.into_iter().filter(|p| pid(p) == PID_AUDIO).collect();
        match total_pes {
            182 => {
                assert_eq!(audio_pkts.len(), 1);
                assert_eq!(afc(audio_pkts[0]), 0b11);
                assert_eq!(audio_pkts[0][4], 1);
                assert_eq!(audio_pkts[0][5], 0x00);
            }
            183 => {
                assert_eq!(audio_pkts.len(), 1);
                assert_eq!(afc(audio_pkts[0]), 0b11);
                assert_eq!(audio_pkts[0][4], 0);
            }
            184 => {
                assert_eq!(audio_pkts.len(), 1);
                assert_eq!(afc(audio_pkts[0]), 0b01);
            }
            185 => {
                assert_eq!(audio_pkts.len(), 2);
                assert_eq!(afc(audio_pkts[0]), 0b01);
                assert_eq!(afc(audio_pkts[1]), 0b11);
                assert_eq!(audio_pkts[1][4], 182);
            }
            _ => unreachable!(),
        }

        let pes = reassemble_pid(&out, PID_AUDIO);
        assert_eq!(pes.len(), total_pes);
        assert_eq!(&pes[21..], raw.as_slice());
    }
}

#[test]
fn continuity_counter_wraps_mod_16() {
    let mut mux = Mux::default();
    let mut out = Vec::new();
    let frame = [0x00, 0x00, 0x01, 0x41, 0x9a];

    for i in 0..20i64 {
        mux.video(&mut out, &frame, i * 10_000, 0, false)
            .expect("valid access unit");
    }

    let video_ccs: Vec<u8> = packets(&out)
        .into_iter()
        .filter(|p| pid(p) == PID_VIDEO)
        .map(cc)
        .collect();
    assert_eq!(video_ccs.len(), 20);
    for (idx, actual) in video_ccs.into_iter().enumerate() {
        assert_eq!(actual, (idx % 16) as u8);
    }
}

#[test]
fn audio_raw_and_prepended_adts() {
    let mut mux = Mux::default();
    // AAC-LC, 48kHz (index 3), stereo (2 channels): 00010_0011_0010_000 = 0x11, 0x90.
    mux.set_audio_config(&[0x11, 0x90]).expect("supported AAC");

    // 1. Raw AAC payload gets a 7-byte ADTS header prepended.
    let raw = vec![0x21u8; 100];
    let mut out = Vec::new();
    mux.audio(&mut out, &raw, 0).expect("valid access unit");

    let pes = reassemble_pid(&out, PID_AUDIO);
    assert_eq!(&pes[0..4], &[0x00, 0x00, 0x01, 0xc0]);
    let pes_len = u16::from_be_bytes([pes[4], pes[5]]);
    assert_eq!(usize::from(pes_len), 8 + 7 + raw.len());

    let adts = &pes[14..21];
    assert_eq!(adts, &[0xff, 0xf1, 0x4c, 0x80, 0x0d, 0x7f, 0xfc]);
    assert_eq!(&pes[21..], raw.as_slice());

    // 2. Pre-framed ADTS payload is passed through without double-prepending.
    let mut framed = adts.to_vec();
    framed.extend_from_slice(&raw);
    out.clear();
    mux.audio(&mut out, &framed, 21_333)
        .expect("valid access unit");

    let pes2 = reassemble_pid(&out, PID_AUDIO);
    assert_eq!(&pes2[14..], framed.as_slice());
}

#[test]
fn rejects_malformed_and_unsupported_inputs_without_partial_output() {
    let mut mux = Mux::default();
    let mut out = vec![0xaa; TS_PACKET_SIZE];
    let initial_len = out.len();

    // Video errors.
    assert_eq!(
        mux.video(&mut out, &[], 0, 0, true),
        Err(Error::EmptyPayload)
    );
    assert_eq!(
        mux.video(&mut out, &[0x00, 0x00, 0x02, 0x65], 0, 0, true),
        Err(Error::MalformedVideo)
    );
    assert_eq!(
        mux.video(&mut out, &[0x00, 0x00, 0x01, 0x85], 0, 0, true),
        Err(Error::MalformedVideo)
    );
    assert_eq!(
        mux.video(&mut out, &[0x00, 0x00, 0x01, 0x65], 0, -1, true),
        Err(Error::InvalidTimestamp)
    );
    assert_eq!(
        mux.video(&mut out, &[0x00, 0x00, 0x01, 0x65], i64::MAX, 1, true),
        Err(Error::InvalidTimestamp)
    );

    // Audio errors before config is set.
    assert_eq!(mux.audio(&mut out, &[], 0), Err(Error::EmptyPayload));
    assert_eq!(
        mux.audio(&mut out, &[0x21, 0x00, 0x49], 0),
        Err(Error::MissingAudioConfig)
    );

    // AudioSpecificConfig validation errors.
    assert_eq!(
        mux.set_audio_config(&[0x11]),
        Err(Error::UnsupportedAudioConfig)
    );
    assert_eq!(
        mux.set_audio_config(&[0x29, 0x90]), // AOT 5 (SBR/HE-AAC)
        Err(Error::UnsupportedAudioConfig)
    );
    assert_eq!(
        mux.set_audio_config(&[0x17, 0x90]), // samplingFrequencyIndex 15 (escape)
        Err(Error::UnsupportedAudioConfig)
    );
    assert_eq!(
        mux.set_audio_config(&[0x11, 0x80]), // channelConfiguration 0
        Err(Error::UnsupportedAudioConfig)
    );
    assert_eq!(
        mux.set_audio_config(&[0x11, 0xc0]), // channelConfiguration 8
        Err(Error::UnsupportedAudioConfig)
    );

    // Valid config, then malformed/oversized audio payloads.
    mux.set_audio_config(&[0x11, 0x90]).expect("supported AAC");
    assert_eq!(
        mux.audio(&mut out, &[0xff, 0xf1, 0x4c], 0), // truncated ADTS
        Err(Error::MalformedAudio)
    );
    assert_eq!(
        mux.audio(
            &mut out,
            &[0xff, 0xf1, 0x4c, 0x80, 0x02, 0x00, 0xfc, 0x00],
            0
        ), // length mismatch
        Err(Error::MalformedAudio)
    );
    assert_eq!(
        mux.audio(
            &mut out,
            &[0xff, 0xf1, 0x0c, 0x80, 0x01, 0x1f, 0xfc, 0x00],
            0
        ), // profile 0 (AAC-Main)
        Err(Error::UnsupportedAudioConfig)
    );
    let oversized_aac = vec![0x21u8; 8185];
    assert_eq!(
        mux.audio(&mut out, &oversized_aac, 0),
        Err(Error::PayloadTooLarge)
    );

    assert_eq!(
        out.len(),
        initial_len,
        "errors must never append partial bytes"
    );
}

#[test]
fn raw_encoder_config_repeats_only_on_keyframes_in_both_obs_header_formats() {
    let annex = [
        0, 0, 0, 1, 0x67, 0x64, 0, 0x1e, 0, 0, 0, 1, 0x68, 0xeb, 0xc1,
    ];
    let avcc = [
        1, 0x64, 0, 0x1e, 0xff, 0xe1, 0, 4, 0x67, 0x64, 0, 0x1e, 1, 0, 3, 0x68, 0xeb, 0xc1,
    ];
    let key = [0, 0, 1, 0x65, 0x80, 0xa0];
    let predictive = [0, 0, 1, 0x41, 0x80, 0xff];
    for config in [annex.as_slice(), avcc.as_slice()] {
        let mut mux = Mux::default();
        mux.set_video_config(config)
            .expect("header with SPS and PPS");
        for (index, is_key) in [true, false, true].into_iter().enumerate() {
            let mut data = Vec::new();
            mux.video(
                &mut data,
                if is_key { &key } else { &predictive },
                index as i64 * 33333,
                0,
                is_key,
            )
            .expect("access unit");
            let payload = reassemble_pid(&data, PID_VIDEO);
            assert_eq!(
                payload
                    .windows(annex.len())
                    .filter(|bytes| *bytes == annex)
                    .count(),
                usize::from(is_key)
            );
        }
    }
    for i in 0..avcc.len() {
        assert!(Mux::default().set_video_config(&avcc[..i]).is_err());
    }
    for invalid in [
        &[0, 0, 0, 1, 0x65, 0, 0][..],
        &[1, 0, 0, 0, 0, 1, 0xff, 0xff],
    ] {
        assert!(Mux::default().set_video_config(invalid).is_err());
    }
}

#[test]
fn an_earlier_packet_cannot_wrap_the_initial_clock_into_a_previous_day() {
    let mut mux = Mux::default();
    mux.set_audio_config(&[0x11, 0x90]).expect("AAC LC");
    let mut out = Vec::new();
    mux.audio(&mut out, &[1; 16], 1_000_000)
        .expect("valid first audio packet");
    let before = out.len();
    assert_eq!(
        mux.video(&mut out, &[0, 0, 0, 1, 0x65, 0x88], 0, 0, true),
        Err(Error::InvalidTimestamp)
    );
    assert_eq!(
        mux.audio(&mut out, &[1; 16], 0),
        Err(Error::InvalidTimestamp)
    );
    assert_eq!(out.len(), before);
}
