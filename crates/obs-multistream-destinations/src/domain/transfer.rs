//! Portable, secret-free import and export of multistream configurations.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::model::{
    self, Config, Control, Encoding, MAX_CONFIG_BYTES, MAX_NAME_BYTES, MAX_PRESETS, MAX_TARGETS,
    Platform, Preset, Protocol, Target,
};
use super::object;

const FORMAT: &str = "obs-multistream";
const VERSION: u32 = 1;

pub const MAX_BYTES: usize = MAX_CONFIG_BYTES;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TransferError {
    Invalid,
    Version,
    Name,
    Endpoint,
    Preset,
    Srt,
    Retry,
    Encoding,
    Capacity,
    TooLarge,
    Random,
}

impl fmt::Display for TransferError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Invalid => "invalid portable configuration",
            Self::Version => "unsupported portable format or version",
            Self::Name => "invalid or duplicate name",
            Self::Endpoint => "invalid server endpoint or protocol",
            Self::Preset => "invalid preset reference",
            Self::Srt => "invalid SRT options",
            Self::Retry => "invalid retry limit",
            Self::Encoding => "invalid encoding or control setting",
            Self::Capacity => "portable configuration exceeds capacity limit",
            Self::TooLarge => "portable configuration exceeds size limit",
            Self::Random => "failed to generate unique identifier",
        };
        out.write_str(message)
    }
}

impl Error for TransferError {}

// Require a top-level JSON object so serde never accepts positional arrays.
#[derive(Deserialize)]
#[serde(transparent)]
struct Root(#[serde(deserialize_with = "object::one")] Document);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    version: u32,
    #[serde(deserialize_with = "object::list")]
    presets: Vec<PortablePreset>,
    #[serde(deserialize_with = "object::list")]
    targets: Vec<PortableTarget>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortablePreset {
    name: String,
    #[serde(deserialize_with = "object::one")]
    encoding: Encoding,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableTarget {
    name: String,
    #[serde(deserialize_with = "object::string_enum")]
    protocol: Protocol,
    endpoint: String,
    #[serde(deserialize_with = "object::string_enum")]
    platform: Platform,
    #[serde(deserialize_with = "object::string_enum")]
    control: Control,
    #[serde(deserialize_with = "object::one")]
    encoding: Encoding,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    preset_index: Option<usize>,
    retry_limit: u8,
    srt_encrypted: bool,
    srt_latency_ms: u32,
    srt_connect_timeout_ms: u32,
}

/// Exports a validated configuration to versioned, secret-free portable JSON.
pub fn export(config: &Config) -> Result<Vec<u8>, TransferError> {
    config.validate().map_err(|_| TransferError::Invalid)?;
    if config.presets.is_empty() && config.targets.is_empty() {
        return Err(TransferError::Invalid);
    }

    let preset_indices: HashMap<&str, usize> = config
        .presets
        .iter()
        .enumerate()
        .map(|(index, preset)| (preset.id.as_str(), index))
        .collect();

    let presets = config
        .presets
        .iter()
        .map(|preset| PortablePreset {
            name: preset.name.clone(),
            encoding: Encoding {
                device: None,
                ..preset.encoding.clone()
            },
        })
        .collect();

    let mut targets = Vec::with_capacity(config.targets.len());
    for target in &config.targets {
        let preset_index = match target.preset_id.as_deref() {
            Some(id) => Some(*preset_indices.get(id).ok_or(TransferError::Invalid)?),
            None => None,
        };
        target
            .validate_srt_options()
            .map_err(|_| TransferError::Srt)?;
        targets.push(PortableTarget {
            name: target.name.clone(),
            protocol: target.protocol,
            endpoint: target.endpoint.clone(),
            platform: target.platform,
            control: target.control,
            encoding: Encoding {
                device: None,
                ..target.encoding.clone()
            },
            preset_index,
            retry_limit: target.retry_limit,
            srt_encrypted: target.srt_encrypted,
            srt_latency_ms: target.srt_latency_ms,
            srt_connect_timeout_ms: target.srt_connect_timeout_ms,
        });
    }

    let document = Document {
        format: FORMAT.to_owned(),
        version: VERSION,
        presets,
        targets,
    };

    let bytes = serde_json::to_vec(&document).map_err(|_| TransferError::Invalid)?;
    if bytes.len() > MAX_BYTES {
        return Err(TransferError::TooLarge);
    }
    Ok(bytes)
}

/// Imports a portable JSON document into a new combined configuration draft.
pub fn import(
    existing: &Config,
    bytes: &[u8],
    mut fresh: impl FnMut() -> Option<String>,
) -> Result<Config, TransferError> {
    if bytes.len() > MAX_BYTES {
        return Err(TransferError::TooLarge);
    }
    existing.validate().map_err(|_| TransferError::Invalid)?;

    // Discard serde_json error details so untrusted input never leaks into diagnostics.
    let Root(document) =
        serde_json::from_slice::<Root>(bytes).map_err(|_| TransferError::Invalid)?;
    if document.format != FORMAT || document.version != VERSION {
        return Err(TransferError::Version);
    }
    if document.presets.is_empty() && document.targets.is_empty() {
        return Err(TransferError::Invalid);
    }

    if document.presets.len() > MAX_PRESETS - existing.presets.len()
        || document.targets.len() > MAX_TARGETS - existing.targets.len()
    {
        return Err(TransferError::Capacity);
    }

    let imported_preset_names = collect_unique_names(
        document.presets.iter().map(|preset| preset.name.as_str()),
        document.presets.len(),
    )?;
    let imported_target_names = collect_unique_names(
        document.targets.iter().map(|target| target.name.as_str()),
        document.targets.len(),
    )?;

    let mut used_ids: HashSet<String> = existing
        .presets
        .iter()
        .map(|preset| preset.id.clone())
        .chain(existing.targets.iter().map(|target| target.id.clone()))
        .collect();
    let mut used_preset_names: HashSet<String> = existing
        .presets
        .iter()
        .map(|preset| preset.name.clone())
        .collect();
    let mut used_target_names: HashSet<String> = existing
        .targets
        .iter()
        .map(|target| target.name.clone())
        .collect();

    // Device identities and legacy ordinals only make sense on the originating machine.
    if document.presets.iter().any(|p| p.encoding.device.is_some())
        || document.targets.iter().any(|t| t.encoding.device.is_some())
    {
        return Err(TransferError::Invalid);
    }
    let mut draft = existing.clone();
    let mut imported_preset_ids = Vec::with_capacity(document.presets.len());

    for preset in document.presets {
        let id = next_id(&mut fresh, &mut used_ids)?;
        let name = unique_name(&preset.name, &used_preset_names, &imported_preset_names)?;
        used_preset_names.insert(name.clone());
        imported_preset_ids.push(id.clone());
        draft.presets.push(Preset {
            id,
            name,
            encoding: preset.encoding,
        });
    }

    for target in document.targets {
        let preset_id = match target.preset_index {
            Some(index) => Some(
                imported_preset_ids
                    .get(index)
                    .ok_or(TransferError::Preset)?
                    .clone(),
            ),
            None => None,
        };
        let id = next_id(&mut fresh, &mut used_ids)?;
        let name = unique_name(&target.name, &used_target_names, &imported_target_names)?;
        used_target_names.insert(name.clone());
        let appended = Target {
            id,
            name,
            protocol: target.protocol,
            endpoint: target.endpoint,
            control: target.control,
            // Imported targets never inherit auto-start or plaintext approval.
            auto_start: false,
            platform: target.platform,
            encoding: target.encoding,
            preset_id,
            retry_limit: target.retry_limit,
            allow_plaintext: false,
            srt_encrypted: target.srt_encrypted,
            srt_latency_ms: target.srt_latency_ms,
            srt_connect_timeout_ms: target.srt_connect_timeout_ms,
        };
        appended
            .validate_srt_options()
            .map_err(|_| TransferError::Srt)?;
        if appended.retry_limit > model::MAX_RETRY_LIMIT {
            return Err(TransferError::Retry);
        }
        draft.targets.push(appended);
    }

    // Validate the combined draft without synthesizing plaintext approval.
    if draft.validate_unapproved().is_err() {
        // IDs, names, links, counts and transport timing were checked before append.
        // Never display a parser diagnostic that could include a user-supplied secret.
        if draft
            .targets
            .iter()
            .skip(existing.targets.len())
            .any(|t| t.validate_endpoint().is_err())
        {
            return Err(TransferError::Endpoint);
        }
        return Err(TransferError::Encoding);
    }
    Ok(draft)
}

fn collect_unique_names<'a>(
    names: impl Iterator<Item = &'a str>,
    capacity: usize,
) -> Result<HashSet<String>, TransferError> {
    let mut seen = HashSet::with_capacity(capacity);
    for raw in names {
        let valid = model::validate_name(raw).map_err(|_| TransferError::Name)?;
        if !seen.insert(valid.to_owned()) {
            return Err(TransferError::Name);
        }
    }
    Ok(seen)
}

fn next_id(
    fresh: &mut impl FnMut() -> Option<String>,
    used_ids: &mut HashSet<String>,
) -> Result<String, TransferError> {
    let id = fresh().ok_or(TransferError::Random)?;
    if model::validate_id(&id).is_err() || !used_ids.insert(id.clone()) {
        return Err(TransferError::Random);
    }
    Ok(id)
}

fn unique_name(
    base: &str,
    used: &HashSet<String>,
    reserved: &HashSet<String>,
) -> Result<String, TransferError> {
    if !used.contains(base) {
        return Ok(base.to_owned());
    }
    // Capacity bounds the total number of reserved and existing names in each category.
    let max_suffix = MAX_TARGETS.max(MAX_PRESETS) + 1;
    for num in 2..=max_suffix {
        let suffix = format!(" ({num})");
        let prefix_limit = MAX_NAME_BYTES
            .checked_sub(suffix.len())
            .ok_or(TransferError::Invalid)?;
        let prefix = base
            .get(..base.floor_char_boundary(prefix_limit))
            .ok_or(TransferError::Invalid)?
            .trim_end();
        let candidate = format!("{prefix}{suffix}");
        if !used.contains(candidate.as_str())
            && !reserved.contains(candidate.as_str())
            && model::validate_name(&candidate).is_ok()
        {
            return Ok(candidate);
        }
    }
    Err(TransferError::Invalid)
}
