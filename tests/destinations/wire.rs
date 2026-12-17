#![allow(clippy::expect_used)]

use std::io::{self, BufReader, Read};

use obs_multistream_destinations::Config;
use obs_multistream_destinations::wire::{
    Message, Request, Row, Snapshot, read_frame, write_frame,
};

const MAX_FRAME_BYTES: usize = 128 * 1024;

struct BoundedStream {
    remaining: usize,
    read_bytes: usize,
}

impl Read for BoundedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = buf.len().min(self.remaining);
        if let Some(target) = buf.get_mut(..count) {
            target.fill(b'a');
        }
        self.remaining -= count;
        self.read_bytes += count;
        Ok(count)
    }
}

fn encode_default_save() -> String {
    let mut buf = Vec::new();
    write_frame(&mut buf, &Request::Save(Config::default()))
        .expect("default save request must fit within the wire limit");
    String::from_utf8(buf).expect("wire frames must be valid UTF-8")
}

#[test]
fn roundtrip_request_save_and_message_status() {
    let request = Request::Save(Config::default());
    let mut req_buf = Vec::new();
    write_frame(&mut req_buf, &request).expect("writing default save request must succeed");
    assert!(req_buf.ends_with(b"\n"));
    assert_eq!(req_buf.iter().filter(|&&b| b == b'\n').count(), 1);
    assert!(req_buf.len() <= MAX_FRAME_BYTES);

    let mut req_reader = req_buf.as_slice();
    let decoded_req =
        read_frame::<Request>(&mut req_reader).expect("reading encoded request must succeed");
    assert_eq!(decoded_req, Some(request));
    assert_eq!(
        read_frame::<Request>(&mut req_reader).expect("trailing EOF must return None"),
        None
    );

    let status = Message::Status(Snapshot {
        epoch: 3,
        serial: 7,
        config: Config::default(),
        rows: vec![Row {
            id: String::from("target-1"),
            state: String::from("idle"),
            detail: String::new(),
            kbps: Some(6000),
            drops: Some(0),
            has_key: true,
            pending: false,
            running_encoding: None,
        }],
        main_live: true,
        main_kbps: None,
        devices: vec![],
        probing: false,
        program: None,
        delayed: false,
        encoders: Vec::new(),
    });
    let mut msg_buf = Vec::new();
    write_frame(&mut msg_buf, &status).expect("writing status message must succeed");
    assert!(msg_buf.ends_with(b"\n"));
    assert_eq!(msg_buf.iter().filter(|&&b| b == b'\n').count(), 1);
    assert!(msg_buf.len() <= MAX_FRAME_BYTES);

    let mut msg_reader = msg_buf.as_slice();
    let decoded_msg = read_frame::<Message>(&mut msg_reader)
        .expect("reading encoded status message must succeed");
    assert_eq!(decoded_msg, Some(status));
    assert_eq!(
        read_frame::<Message>(&mut msg_reader).expect("trailing EOF must return None"),
        None
    );
}

#[test]
fn eof_and_truncation_handling() {
    let mut empty: &[u8] = b"";
    assert_eq!(
        read_frame::<Request>(&mut empty).expect("empty stream must return EOF"),
        None
    );

    let secret = "SECRET_TRUNCATED_PAYLOAD";
    let truncated = format!("{{\"version\":1,\"payload\":\"{secret}\"");
    let mut trunc_reader = truncated.as_bytes();
    let err = read_frame::<Request>(&mut trunc_reader)
        .expect_err("truncated frame without newline must fail");
    assert!(!err.to_string().contains(secret));

    let valid = encode_default_save();
    let mut no_nl_reader = valid.trim_end_matches('\n').as_bytes();
    let _ = read_frame::<Request>(&mut no_nl_reader)
        .expect_err("complete JSON missing the trailing newline must fail");
}

#[test]
fn oversized_write_fails_without_writing_bytes() {
    let oversized = Message::Reply {
        id: 1,
        ok: true,
        detail: "x".repeat(MAX_FRAME_BYTES),
    };
    let mut out = Vec::new();
    let _ = write_frame(&mut out, &oversized)
        .expect_err("frames exceeding 128 KiB must fail before writing");
    assert!(out.is_empty());
}

#[test]
fn oversized_read_is_bounded_and_rejected() {
    let mut over_by_one = vec![b'a'; MAX_FRAME_BYTES];
    over_by_one.push(b'\n');
    let mut slice = over_by_one.as_slice();
    let _ = read_frame::<Message>(&mut slice)
        .expect_err("frames exceeding 128 KiB including newline must fail");

    let stream = BoundedStream {
        remaining: MAX_FRAME_BYTES * 8,
        read_bytes: 0,
    };
    let mut reader = BufReader::with_capacity(4096, stream);
    let _ = read_frame::<Message>(&mut reader)
        .expect_err("unterminated streams past the limit must fail");
    // Allow one BufReader refill past the frame cap so chunked reads stay deterministic.
    assert!(reader.into_inner().read_bytes <= MAX_FRAME_BYTES + 4096);
}

#[test]
fn duplicate_and_unknown_envelope_fields_are_rejected() {
    // Derive mutations from a real encoded frame to avoid assuming payload JSON layout.
    let valid = encode_default_save();
    let rest = valid
        .strip_prefix('{')
        .expect("envelope must be a JSON object");

    let duplicate = format!("{{\"version\":1,{rest}");
    let mut dup_reader = duplicate.as_bytes();
    let _ =
        read_frame::<Request>(&mut dup_reader).expect_err("duplicate envelope fields must fail");

    let secret = "SECRET_UNKNOWN_FIELD_TOKEN";
    let unknown = format!("{{\"extra\":\"{secret}\",{rest}");
    let mut unk_reader = unknown.as_bytes();
    let err =
        read_frame::<Request>(&mut unk_reader).expect_err("unknown envelope fields must fail");
    assert!(!err.to_string().contains(secret));
}

#[test]
fn unknown_protocol_version_is_rejected() {
    let valid = encode_default_save();
    assert!(valid.contains("\"version\":1"));
    let bad_version = valid.replacen("\"version\":1", "\"version\":2", 1);
    let mut reader = bad_version.as_bytes();
    let _ =
        read_frame::<Request>(&mut reader).expect_err("unsupported protocol versions must fail");
}

#[test]
fn malformed_payload_errors_do_not_echo_input() {
    let syntax_secret = "SECRET_SYNTAX_PAYLOAD";
    let bad_syntax = format!("{{\"version\":1,\"payload\":{syntax_secret}}}\n");
    let mut syntax_reader = bad_syntax.as_bytes();
    let err = read_frame::<Request>(&mut syntax_reader).expect_err("invalid JSON syntax must fail");
    assert!(!err.to_string().contains(syntax_secret));

    let type_secret = "SECRET_TYPE_MISMATCH_PAYLOAD";
    let bad_type = format!("{{\"version\":1,\"payload\":\"{type_secret}\"}}\n");
    let mut type_reader = bad_type.as_bytes();
    let err =
        read_frame::<Message>(&mut type_reader).expect_err("mismatched payload types must fail");
    assert!(!err.to_string().contains(type_secret));
}

#[test]
fn frame_limit_is_inclusive_and_multiple_frames_are_independent() {
    let mut probe = vec![];
    write_frame(&mut probe, &"").expect("base envelope");
    let expected = "x".repeat(MAX_FRAME_BYTES - probe.len());
    let mut exact = vec![];
    write_frame(&mut exact, &expected).expect("exact limit");
    assert_eq!(exact.len(), MAX_FRAME_BYTES);
    write_frame(&mut exact, &Request::Activate).expect("second frame");
    let mut input = BufReader::with_capacity(7, exact.as_slice());
    assert_eq!(
        read_frame::<String>(&mut input).expect("bounded frame"),
        Some(expected)
    );
    assert_eq!(
        read_frame::<Request>(&mut input).expect("second frame"),
        Some(Request::Activate)
    );
}

#[test]
fn envelope_must_be_a_versioned_object() {
    for line in [
        "[1,\"activate\"]\n",
        "{\"payload\":\"activate\"}\n",
        "null\n",
        "\n",
    ] {
        assert!(read_frame::<Request>(&mut line.as_bytes()).is_err());
    }
}

#[test]
fn saves_cannot_bypass_object_fields_through_positional_arrays() {
    let mut line = br#"{"version":1,"payload":{"save":[1,0,[],[]]}}
"#
    .as_slice();
    assert!(read_frame::<Request>(&mut line).is_err());
}

#[test]
fn requests_and_replies_need_named_security_fields() {
    use obs_multistream_destinations::wire::Command;

    let mut command = br#"{"version":1,"payload":[1,2,3,4,"activate"]}
"#
    .as_slice();
    assert!(read_frame::<Command>(&mut command).is_err());
    let mut reply = br#"{"version":1,"payload":{"reply":[1,true,"ok"]}}
"#
    .as_slice();
    assert!(read_frame::<Message>(&mut reply).is_err());
}

#[test]
fn control_frames_preserve_all_request_identifiers() {
    use obs_multistream_destinations::wire::Command;
    let command = Command {
        epoch: 1,
        serial: 2,
        revision: 3,
        id: 4,
        request: Request::Start(vec!["first".into()]),
    };
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &command).expect("encode");
    assert_eq!(
        read_frame::<Command>(&mut bytes.as_slice()).expect("decode"),
        Some(command)
    );
    let msg = Message::Reply {
        id: 1,
        ok: true,
        detail: "saved".into(),
    };
    bytes.clear();
    write_frame(&mut bytes, &msg).expect("encode");
    assert_eq!(
        read_frame::<Message>(&mut bytes.as_slice()).expect("decode"),
        Some(msg)
    );
}

#[test]
fn program_format_exposes_exact_fractional_rates_and_no_device_data() {
    use obs_multistream_destinations::wire::ProgramFormat;
    let value = ProgramFormat {
        width: 1920,
        height: 1080,
        fps_num: 60_000,
        fps_den: 1001,
        sample_rate: 48_000,
        channels: 2,
        hdr: false,
    };
    let json = serde_json::to_value(value).expect("json");
    assert_eq!(json.as_object().expect("object").len(), 7);
    assert_eq!(
        serde_json::from_value::<ProgramFormat>(json).expect("parse"),
        value
    );
}

#[test]
fn device_inventory_contains_only_public_labels_and_opaque_ids() {
    use obs_multistream_destinations::{Encoder, wire::HardwareDevice};
    let item = HardwareDevice {
        encoder: Encoder::Nvenc,
        id: format!("nv-{}", "e".repeat(64)),
        name: "NVIDIA GeForce RTX 5080".into(),
    };
    let json = serde_json::to_value(&item).expect("device");
    assert_eq!(json.as_object().expect("object").len(), 3);
    assert_eq!(
        serde_json::from_value::<HardwareDevice>(json.clone()).expect("deserialize"),
        item
    );
    for (key, bad) in [
        ("name", ""),
        ("name", "injected\nname"),
        ("name", "<b>invalid</b>"),
        ("name", " x"),
        ("name", "unsafe\u{202e}"),
        ("id", "1"),
        ("encoder", "auto"),
        ("selector", "0"),
    ] {
        let mut value = json.clone();
        value
            .as_object_mut()
            .expect("map")
            .insert(key.into(), serde_json::json!(bad));
        assert!(serde_json::from_value::<HardwareDevice>(value).is_err());
    }
}
