//! Draft operations never mutate the host's committed profile or start an output.
use crate::editor::Editor;
use obs_multistream_destinations::{
    Encoder, Encoding, Preset, Target,
    wire::{Command, Request},
};
use obs_multistream_encoding::Totals;
use obs_multistream_i18n::{tr, trf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartTicket {
    pub ids: Vec<String>,
    epoch: u64,
    revision: u64,
    serial: u64,
}

pub struct Forecast {
    pub current: Totals,
    pub combined: Totals,
    /// A host without verified main rates or running recipes cannot supply a full estimate.
    pub unknown: usize,
}

impl Editor {
    #[must_use]
    pub fn current(&self) -> Option<&Target> {
        let id = self.selected.as_ref()?;
        self.draft.targets.iter().find(|t| t.id == *id)
    }
    pub fn current_mut(&mut self) -> Option<&mut Target> {
        let id = self.selected.as_ref()?;
        self.draft.targets.iter_mut().find(|t| t.id == *id)
    }

    pub(crate) fn keep_selection(&mut self) {
        self.checked
            .retain(|id| self.draft.targets.iter().any(|t| &t.id == id));
        if self.current().is_none() {
            self.selected = self.draft.targets.first().map(|t| t.id.clone());
        }
    }

    #[must_use]
    pub fn active(&self, id: &str) -> bool {
        self.snapshot.rows.iter().any(|row| {
            row.id == id && (row.pending || !matches!(row.state.as_str(), "idle" | "failed"))
        })
    }

    pub fn add(&mut self, id: String) -> Result<(), String> {
        let mut name = tr("settings.target.new").to_owned();
        for n in 2..=33 {
            if !self.draft.targets.iter().any(|target| target.name == name) {
                break;
            }
            name = trf("settings.target.new_numbered", &[("number", &n)]);
        }
        self.append(Target {
            id,
            name,
            ..Target::default()
        })
    }

    fn append(&mut self, target: Target) -> Result<(), String> {
        if self.draft.targets.len() >= 32 || self.draft.targets.iter().any(|t| t.id == target.id) {
            return Err(tr("settings.error.target_limit").into());
        }
        self.selected = Some(target.id.clone());
        self.draft.targets.push(target);
        Ok(())
    }

    pub fn duplicate(&mut self, id: String) -> Result<(), String> {
        let mut copy = self
            .current()
            .ok_or(tr("settings.error.select_target"))?
            .clone();
        copy.id = id;
        copy.auto_start = false;
        copy.allow_plaintext = false;
        let base = copy.name.chars().take(20).collect::<String>();
        for n in 1..=33 {
            copy.name = trf(
                "settings.target.duplicate_numbered",
                &[("name", &base), ("number", &n)],
            );
            if !self.draft.targets.iter().any(|t| t.name == copy.name) {
                break;
            }
        }
        self.append(copy)
    }

    pub fn delete(&mut self) -> Result<(), String> {
        let id = self
            .selected
            .as_deref()
            .ok_or(tr("settings.error.select_target"))?;
        if self.active(id) {
            return Err(tr("settings.error.stop_first").into());
        }
        self.draft.targets.retain(|t| t.id != id);
        self.keep_selection();
        Ok(())
    }

    pub fn detach(&mut self) -> Result<(), String> {
        let encoding = self.effective()?;
        let target = self
            .current_mut()
            .ok_or(tr("settings.error.select_target"))?;
        target.encoding = encoding;
        target.preset_id = None;
        Ok(())
    }

    /// Keep partially typed values editable until the whole draft is validated for Save.
    pub fn editing_encoding(&self) -> Result<Encoding, String> {
        let target = self.current().ok_or(tr("settings.error.select_target"))?;
        if target.preset_id.is_some() {
            self.effective()
        } else {
            Ok(target.encoding.clone())
        }
    }

    pub fn effective(&self) -> Result<Encoding, String> {
        self.draft
            .effective(self.current().ok_or(tr("settings.error.select_target"))?)
            .map_err(|_| tr("settings.error.preset_invalid").into())
    }

    pub fn create_preset(&mut self, id: String, name: String) -> Result<(), String> {
        let name = name.trim().to_owned();
        if name.is_empty()
            || name.len() > 96
            || self.draft.presets.len() >= 32
            || self
                .draft
                .presets
                .iter()
                .any(|p| p.id == id || p.name == name)
        {
            return Err(tr("settings.error.preset_limit").into());
        }
        let encoding = self.effective()?;
        if encoding.encoder == Encoder::Main {
            return Err(tr("settings.error.main_preset").into());
        }
        self.current_mut()
            .ok_or(tr("settings.error.select_target"))?
            .preset_id = Some(id.clone());
        self.draft.presets.push(Preset { id, name, encoding });
        Ok(())
    }

    pub fn remove_preset(&mut self, id: &str) -> Result<(), String> {
        if self
            .draft
            .targets
            .iter()
            .any(|t| t.preset_id.as_deref() == Some(id))
        {
            return Err(tr("settings.error.preset_in_use").into());
        }
        self.draft.presets.retain(|p| p.id != id);
        Ok(())
    }

    pub fn start_ticket(&self) -> Result<StartTicket, String> {
        let ids = self.plan().eligible;
        if ids.is_empty() || self.pending() {
            return Err(tr("settings.error.no_eligible").into());
        }
        Ok(StartTicket {
            ids,
            epoch: self.snapshot.epoch,
            revision: self.snapshot.config.revision,
            serial: self.snapshot.serial,
        })
    }

    pub fn confirm(&mut self, ticket: StartTicket) -> Result<Command, String> {
        if self.start_ticket()? != ticket {
            return Err(tr("settings.error.changed_state").into());
        }
        self.issue(Request::Start(ticket.ids))
    }
}
use obs_multistream_destinations::{Control, Protocol};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum FieldKey {
    Name,
    Endpoint,
    Latency,
    Timeout,
    Retry,
    Width,
    Height,
    Video,
    Audio,
    Track,
    Keyframe,
    BFrames,
}

impl Editor {
    fn stopped_target(&mut self) -> Result<&mut Target, String> {
        let id = self
            .selected
            .as_deref()
            .ok_or(tr("settings.error.select_destination"))?;
        if self.active(id) {
            return Err(tr("settings.error.stop_before_edit").into());
        }
        self.current_mut()
            .ok_or_else(|| tr("settings.error.select_destination").to_owned())
    }

    pub fn change_protocol(&mut self, protocol: Protocol) -> Result<(), String> {
        let t = self.stopped_target()?;
        if t.protocol != protocol {
            t.protocol = protocol;
            t.allow_plaintext = false;
            t.srt_encrypted = true;
            t.endpoint.clear();
        }
        Ok(())
    }

    pub fn set_control(&mut self, control: Control) -> Result<(), String> {
        let current = self.editing_encoding()?;
        let t = self.stopped_target()?;
        t.control = control;
        if control == Control::Independent {
            t.auto_start = false;
            if current.encoder == Encoder::Main || t.encoding.encoder == Encoder::Main {
                t.preset_id = None;
                t.encoding = Encoding {
                    encoder: Encoder::Auto,
                    nvenc_tuning: Default::default(),
                    device: None,
                    ..current
                };
            }
        }
        Ok(())
    }

    pub fn set_backend(&mut self, backend: Encoder) -> Result<(), String> {
        if backend == Encoder::Main && self.current().is_none_or(|t| t.control != Control::Linked) {
            return Err(tr("settings.error.link_required").into());
        }
        let mut e = self.editing_encoding()?;
        if backend != e.encoder {
            e.encoder = backend;
            e.device = None;
            e.nvenc_tuning = Default::default();
            self.assign(e)?;
        }
        Ok(())
    }

    pub fn set_nvenc_tuning(
        &mut self,
        tuning: obs_multistream_destinations::NvencTuning,
    ) -> Result<(), String> {
        let mut encoding = self.editing_encoding()?;
        if encoding.encoder != Encoder::Nvenc {
            return Err(tr("settings.error.hardware_missing").into());
        }
        if encoding.nvenc_tuning != tuning {
            encoding.nvenc_tuning = tuning;
            self.assign(encoding)?;
        }
        Ok(())
    }

    pub fn assign(&mut self, settings: Encoding) -> Result<(), String> {
        let t = self
            .current_mut()
            .ok_or(tr("settings.error.select_target"))?;
        t.preset_id = None;
        t.encoding = settings;
        Ok(())
    }

    pub fn change_field(&mut self, key: FieldKey, value: &str) -> Result<(), String> {
        let invalid = |_| tr("settings.error.numeric").to_owned();
        match key {
            FieldKey::Name => {
                self.current_mut()
                    .ok_or(tr("settings.error.select_target"))?
                    .name = value.into()
            }
            FieldKey::Endpoint => {
                let t = self.stopped_target()?;
                if t.endpoint != value {
                    t.allow_plaintext = false;
                    t.endpoint = value.into();
                }
            }
            FieldKey::Latency => {
                self.stopped_target()?.srt_latency_ms = value.parse().map_err(invalid)?
            }
            FieldKey::Timeout => {
                self.stopped_target()?.srt_connect_timeout_ms = value.parse().map_err(invalid)?
            }
            FieldKey::Retry => {
                self.stopped_target()?.retry_limit = value.parse().map_err(invalid)?
            }
            key => {
                let mut e = self.editing_encoding()?;
                if e.encoder == Encoder::Main {
                    return Err(tr("settings.error.main_locked").into());
                }
                match key {
                    FieldKey::Width => e.width = value.parse().map_err(invalid)?,
                    FieldKey::Height => e.height = value.parse().map_err(invalid)?,
                    FieldKey::Video => e.video_kbps = value.parse().map_err(invalid)?,
                    FieldKey::Audio => e.audio_kbps = value.parse().map_err(invalid)?,
                    FieldKey::Track => e.track = value.parse().map_err(invalid)?,
                    FieldKey::Keyframe => e.keyframe_sec = value.parse().map_err(invalid)?,
                    FieldKey::BFrames => e.b_frames = value.parse().map_err(invalid)?,
                    _ => return Err(tr("settings.error.field_locked").into()),
                }
                self.assign(e)?;
            }
        }
        Ok(())
    }
}
