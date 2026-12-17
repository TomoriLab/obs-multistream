//! The dock receives status only. A prompt replaces any older, no longer valid request.
use obs_multistream_destinations::wire::Snapshot;
use obs_multistream_destinations::{Control, Protocol};
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Updates {
    pub status: Option<String>,
    pub settings_open: bool,
    pub prompt: Option<Prompt>,
}
pub type Frontend = Arc<Mutex<Updates>>;
pub enum Prompt {
    Cancel,
    Open {
        token: u64,
        title: String,
        endpoint: String,
        srt: bool,
        encrypted: bool,
        has_saved_key: bool,
        forget: bool,
    },
}

#[derive(Serialize)]
struct DisplayRow<'a> {
    name: &'a str,
    protocol: &'static str,
    linked: bool,
    row: &'a obs_multistream_destinations::wire::Row,
}

pub fn json(snapshot: &Snapshot, notice: &str) -> Option<String> {
    let items: Vec<_> = snapshot
        .config
        .targets
        .iter()
        .zip(&snapshot.rows)
        .map(|(target, row)| DisplayRow {
            name: &target.name,
            protocol: match target.protocol {
                Protocol::Rtmp => "RTMP",
                Protocol::Rtmps => "RTMPS",
                Protocol::Srt => "SRT",
            },
            linked: target.control == Control::Linked,
            row,
        })
        .collect();
    #[derive(Serialize)]
    struct Status<'a> {
        epoch: String,
        serial: String,
        revision: String,
        items: Vec<DisplayRow<'a>>,
        notice: &'a str,
    }
    serde_json::to_string(&Status {
        epoch: snapshot.epoch.to_string(),
        serial: snapshot.serial.to_string(),
        revision: snapshot.config.revision.to_string(),
        items,
        notice,
    })
    .ok()
}
