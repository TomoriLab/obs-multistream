use crate::editor::Editor;
use obs_multistream_destinations::{Encoder, Platform, wire::HardwareDevice};
use obs_multistream_i18n::tr;

impl Editor {
    /// Only present adapters from an unambiguous host observation.
    pub fn device_choices(&self) -> Vec<HardwareDevice> {
        let Ok(settings) = self.editing_encoding() else {
            return Vec::new();
        };
        self.snapshot
            .devices
            .iter()
            .filter(|card| {
                card.valid()
                    && self.snapshot.encoders.contains(&card.encoder)
                    && (settings.encoder == Encoder::Auto || settings.encoder == card.encoder)
                    && self
                        .snapshot
                        .devices
                        .iter()
                        .filter(|other| other.id == card.id)
                        .count()
                        == 1
            })
            .cloned()
            .collect()
    }

    /// Changing a GPU forks only the current target's draft. A later snapshot can never make an
    /// old menu entry authorize a different device at the same position.
    pub fn select_device(&mut self, selection: Option<&HardwareDevice>) -> Result<(), String> {
        if self.pending() || self.snapshot.probing {
            return Err(tr("settings.error.device_busy").into());
        }
        let t = self.current().ok_or(tr("settings.error.select_target"))?;
        if t.platform == Platform::Chzzk && self.active(&t.id) {
            return Err(tr("settings.error.stop_before_edit").into());
        }
        let mut encoding = self.editing_encoding()?;
        if !matches!(
            encoding.encoder,
            Encoder::Auto | Encoder::Nvenc | Encoder::Vaapi
        ) {
            return Err(tr("settings.error.unsupported_device").into());
        }
        match selection {
            Some(item) if self.device_choices().contains(item) => {
                if encoding.device.as_ref() == Some(&item.id) {
                    return Ok(());
                }
                encoding.encoder = item.encoder;
                encoding.device = Some(item.id.clone());
            }
            Some(_) => return Err(tr("settings.error.device_missing").into()),
            None if encoding.device.is_none() => return Ok(()),
            None => encoding.device = None,
        }
        self.assign(encoding)
    }
}
