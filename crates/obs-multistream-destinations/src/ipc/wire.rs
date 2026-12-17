//! Versioned NDJSON frames for the private, inherited settings process pipes.
//! The receiver must reject stale epochs, revisions and request IDs before applying commands.

use std::io::{self, BufRead, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

pub use crate::domain::device::HardwareDevice;
use crate::{Config, Encoder, Encoding, object};

const WIRE_VERSION: u8 = 1;
pub const MAX_FRAME_BYTES: usize = 128 * 1024;

/// A read-only OBS output sample. Keep fractional frame rates exact until display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramFormat {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub hdr: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Snapshot {
    pub epoch: u64,
    pub serial: u64,
    #[serde(deserialize_with = "object::one")]
    pub config: Config,
    #[serde(deserialize_with = "object::list")]
    pub rows: Vec<Row>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "object::present"
    )]
    pub program: Option<ProgramFormat>,
    pub main_live: bool,
    /// The configured CBR media rate verified by the host for borrowed encoders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_kbps: Option<u64>,
    pub delayed: bool,
    pub encoders: Vec<Encoder>,
    #[serde(default, deserialize_with = "inventory")]
    pub devices: Vec<HardwareDevice>,
    #[serde(default)]
    pub probing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub state: String,
    pub detail: String,
    pub kbps: Option<u64>,
    pub drops: Option<i32>,
    pub has_key: bool,
    pub pending: bool,
    /// Only sent when a pending edit differs from the running recipe.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "object::present"
    )]
    pub running_encoding: Option<Encoding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Save(#[serde(deserialize_with = "object::one")] Config),
    Credential(String),
    Forget(String),
    Start(Vec<String>),
    Activate,
    RefreshDevices,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Command {
    pub epoch: u64,
    pub serial: u64,
    pub revision: u64,
    pub id: u64,
    pub request: Request,
}

// Accepting a positional array could reinterpret stale generation or approval fields.
impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            epoch: u64,
            serial: u64,
            revision: u64,
            id: u64,
            request: Request,
        }
        let Fields {
            epoch,
            serial,
            revision,
            id,
            request,
        } = object::one(de)?;
        Ok(Self {
            epoch,
            serial,
            revision,
            id,
            request,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    Status(#[serde(deserialize_with = "object::one")] Snapshot),
    #[serde(deserialize_with = "reply_fields")]
    Reply {
        id: u64,
        ok: bool,
        detail: String,
    },
    Focus,
}

fn reply_fields<'de, D: Deserializer<'de>>(de: D) -> Result<(u64, bool, String), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        id: u64,
        ok: bool,
        detail: String,
    }
    let Fields { id, ok, detail } = object::one(de)?;
    Ok((id, ok, detail))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct Envelope<T> {
    version: u8,
    payload: T,
}

struct BoundedWriter(Vec<u8>);

impl Write for BoundedWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let remaining = MAX_FRAME_BYTES.saturating_sub(self.0.len());
        if data.len() > remaining {
            return Err(invalid_data("wire frame exceeds maximum size"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Return fixed static diagnostics so secrets in malformed frames are never echoed.
fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Flush one complete frame, rejecting oversized output before the first byte is sent.
pub fn write_frame<T: Serialize>(writer: &mut impl Write, value: &T) -> io::Result<()> {
    let envelope = Envelope {
        version: WIRE_VERSION,
        payload: value,
    };
    // Buffer the entire frame before writing so oversized messages never emit partial bytes.
    let mut framed = BoundedWriter(Vec::new());
    serde_json::to_writer(&mut framed, &envelope)
        .map_err(|_| invalid_data("wire frame serialization failed"))?;
    framed.write_all(b"\n")?;
    writer.write_all(&framed.0)?;
    writer.flush()
}

/// Return None only at a clean frame boundary. Close the channel on any decoding error.
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    // Cap input reads before JSON parsing to bound memory against unterminated streams.
    let bytes_read = reader
        .take(MAX_FRAME_BYTES as u64)
        .read_until(b'\n', &mut line)?;
    if bytes_read == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(invalid_data(
            "wire frame is truncated or exceeds maximum size",
        ));
    }
    if !line.trim_ascii_start().starts_with(b"{") {
        return Err(invalid_data("wire frame must be an object"));
    }
    let envelope: Envelope<T> =
        serde_json::from_slice(&line).map_err(|_| invalid_data("wire frame payload is invalid"))?;
    if envelope.version != WIRE_VERSION {
        return Err(invalid_data("unsupported wire protocol version"));
    }
    Ok(Some(envelope.payload))
}

fn inventory<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<HardwareDevice>, D::Error> {
    let devices: Vec<HardwareDevice> = object::list(de)?;
    let mut ids = std::collections::HashSet::new();
    if devices.len() > 64 || devices.iter().any(|item| !ids.insert(&item.id)) {
        return Err(serde::de::Error::custom("invalid device inventory"));
    }
    Ok(devices)
}
