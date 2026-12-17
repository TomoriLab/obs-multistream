//! A saved hardware choice is stable across ordinal changes. The native selector stays in OBS.
use super::model::validate_display_text;
use crate::Encoder;
use serde::{Deserialize, Serialize};

pub fn device_id(encoder: Encoder, id: &str) -> bool {
    let prefix = match encoder {
        Encoder::Nvenc => "nv-",
        Encoder::Vaapi => "va-",
        _ => return false,
    };
    id.strip_prefix(prefix).is_some_and(|value| {
        value.len() == 64
            && value
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Fields")]
pub struct HardwareDevice {
    pub encoder: Encoder,
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    encoder: Encoder,
    id: String,
    name: String,
}

impl HardwareDevice {
    pub fn valid(&self) -> bool {
        device_id(self.encoder, &self.id)
            && self.name.len() <= 128
            && validate_display_text(&self.name).is_ok()
    }
}

impl TryFrom<Fields> for HardwareDevice {
    type Error = &'static str;
    fn try_from(fields: Fields) -> Result<Self, Self::Error> {
        let result = Self {
            encoder: fields.encoder,
            id: fields.id,
            name: fields.name,
        };
        result
            .valid()
            .then_some(result)
            .ok_or("invalid hardware device")
    }
}

impl std::fmt::Debug for HardwareDevice {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("HardwareDevice")
            .field("encoder", &self.encoder)
            .finish_non_exhaustive()
    }
}
