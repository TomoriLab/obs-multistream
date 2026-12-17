use std::{collections::HashSet, fmt};

use serde::{Deserialize, Serialize};

use super::{ConfigError, object};

const SCHEMA_VERSION: u32 = 1;
pub(super) const MAX_CONFIG_BYTES: usize = 128 * 1024;
pub(super) const MAX_TARGETS: usize = 32;
pub(super) const MAX_PRESETS: usize = 32;
const MAX_ID_BYTES: usize = 64;
pub(super) const MAX_NAME_BYTES: usize = 96;
const MAX_DIMENSION: u32 = 8192;
const MAX_PIXEL_COUNT: u64 = 7680 * 4320;
const MAX_VIDEO_KBPS: u32 = 1_000_000;
const MAX_AUDIO_KBPS: u32 = 1024;
const MAX_AUDIO_TRACK: u8 = 6;
const MAX_KEYFRAME_SEC: u8 = 10;
const MAX_B_FRAMES: u8 = 4;
pub(super) const MAX_RETRY_LIMIT: u8 = 5;
const VAAPI_DEVICE_PREFIX: &str = "/dev/dri/renderD";

fn default_retry_limit() -> u8 {
    MAX_RETRY_LIMIT
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Rtmp,
    #[default]
    Rtmps,
    Srt,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Linked,
    #[default]
    Independent,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    #[default]
    Custom,
    Chzzk,
    // Explicit rename avoids serde splitting YouTube into "you_tube".
    #[serde(rename = "youtube")]
    YouTube,
    Cime,
    Twitch,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoder {
    #[default]
    Auto,
    Nvenc,
    Qsv,
    Amf,
    Vaapi,
    #[serde(rename = "video_toolbox")]
    VideoToolbox,
    Main,
}

/// The mode is stored explicitly so a recommendation survives a restart and pool comparisons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NvencTuning {
    #[default]
    Standard,
    P5,
    P6,
}

impl NvencTuning {
    fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Encoding {
    #[serde(deserialize_with = "object::string_enum")]
    pub encoder: Encoder,
    #[serde(
        default,
        skip_serializing_if = "NvencTuning::is_standard",
        deserialize_with = "object::string_enum"
    )]
    pub nvenc_tuning: NvencTuning,
    pub device: Option<String>,
    pub width: u32,
    pub height: u32,
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub track: u8,
    pub keyframe_sec: u8,
    pub b_frames: u8,
    pub fps_divisor: u8,
}

// A draft can contain an untrusted device string before validation or migration.
impl fmt::Debug for Encoding {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Encoding")
            .field("encoder", &self.encoder)
            .field("nvenc_tuning", &self.nvenc_tuning)
            .field("device_selected", &self.device.is_some())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("video_kbps", &self.video_kbps)
            .field("audio_kbps", &self.audio_kbps)
            .field("track", &self.track)
            .field("keyframe_sec", &self.keyframe_sec)
            .field("b_frames", &self.b_frames)
            .field("fps_divisor", &self.fps_divisor)
            .finish_non_exhaustive()
    }
}

impl Default for Encoding {
    fn default() -> Self {
        Self {
            encoder: Encoder::Auto,
            nvenc_tuning: NvencTuning::Standard,
            device: None,
            width: 1920,
            height: 1080,
            video_kbps: 6000,
            audio_kbps: 160,
            track: 1,
            keyframe_sec: 2,
            b_frames: 2,
            fps_divisor: 1,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "object::one")]
    pub encoding: Encoding,
}

// Drafts can carry pasted keys in free-form fields, including names and device selectors.
impl fmt::Debug for Preset {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Preset")
            .field("encoder", &self.encoding.encoder)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub endpoint: String,
    pub control: Control,
    pub auto_start: bool,
    pub platform: Platform,
    #[serde(deserialize_with = "object::one")]
    pub encoding: Encoding,
    pub preset_id: Option<String>,
    #[serde(default = "default_retry_limit")]
    pub retry_limit: u8,
    pub allow_plaintext: bool,
    pub srt_encrypted: bool,
    pub srt_latency_ms: u32,
    pub srt_connect_timeout_ms: u32,
}

// A draft may still contain a misplaced key in the endpoint or display name.
impl fmt::Debug for Target {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Target")
            .field("protocol", &self.protocol)
            .field("control", &self.control)
            .field("auto_start", &self.auto_start)
            .finish_non_exhaustive()
    }
}

impl Default for Target {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            protocol: Protocol::Rtmps,
            endpoint: String::new(),
            control: Control::Independent,
            auto_start: false,
            platform: Platform::Custom,
            encoding: Encoding::default(),
            preset_id: None,
            retry_limit: MAX_RETRY_LIMIT,
            allow_plaintext: false,
            srt_encrypted: true,
            srt_latency_ms: 120,
            srt_connect_timeout_ms: 3000,
        }
    }
}

/// Limits only apply to additional destinations after reserving external traffic and headroom.
/// Zero is a valid limit, for example when only borrowing existing main encoders is permitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputLimits {
    pub max_kbps: u32,
    pub max_video_sessions: u8,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "object::present"
    )]
    pub limits: Option<OutputLimits>,
    pub schema_version: u32,
    pub revision: u64,
    #[serde(deserialize_with = "object::list")]
    pub targets: Vec<Target>,
    #[serde(deserialize_with = "object::list")]
    pub presets: Vec<Preset>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            limits: None,
            revision: 0,
            targets: Vec::new(),
            presets: Vec::new(),
        }
    }
}

impl Config {
    /// Parses a bounded on-disk document and checks its cross-record invariants.
    pub fn parse(bytes: &[u8]) -> Result<Self, ConfigError> {
        if bytes.len() > MAX_CONFIG_BYTES {
            return Err(ConfigError("config payload exceeds maximum size"));
        }
        // Reject sequence-form struct deserialization by requiring a top-level JSON object.
        if !bytes.trim_ascii_start().starts_with(b"{") {
            return Err(ConfigError("config root must be a JSON object"));
        }
        // Discard serde_json error text so raw input values never leak into diagnostics.
        let config: Self =
            serde_json::from_slice(bytes).map_err(|_| ConfigError("invalid config JSON"))?;
        config.validate()?;
        Ok(config)
    }

    /// Check before saving a draft or using a configuration received from IPC.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with(|target| target.server_url().map(drop))
    }

    /// Import checks the address but has no authority to grant transport consent.
    pub(super) fn validate_unapproved(&self) -> Result<(), ConfigError> {
        self.validate_with(Target::validate_endpoint)
    }

    fn validate_with(
        &self,
        endpoint: fn(&Target) -> Result<(), ConfigError>,
    ) -> Result<(), ConfigError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ConfigError("unsupported config schema version"));
        }
        if self
            .limits
            .is_some_and(|limits| usize::from(limits.max_video_sessions) > MAX_TARGETS)
        {
            return Err(ConfigError(
                "video session limit exceeds maximum target count",
            ));
        }
        if self.targets.len() > MAX_TARGETS {
            return Err(ConfigError("target count exceeds maximum limit"));
        }
        if self.presets.len() > MAX_PRESETS {
            return Err(ConfigError("preset count exceeds maximum limit"));
        }

        let mut preset_ids = HashSet::with_capacity(self.presets.len());
        let mut preset_names = HashSet::with_capacity(self.presets.len());
        for preset in &self.presets {
            validate_id(&preset.id)?;
            if !preset_ids.insert(preset.id.as_str()) {
                return Err(ConfigError("duplicate preset id"));
            }
            let name = validate_name(&preset.name)?;
            if !preset_names.insert(name) {
                return Err(ConfigError("duplicate preset name"));
            }
            validate_encoding(&preset.encoding)?;
        }

        let mut target_ids = HashSet::with_capacity(self.targets.len());
        let mut target_names = HashSet::with_capacity(self.targets.len());
        for target in &self.targets {
            validate_id(&target.id)?;
            if !target_ids.insert(target.id.as_str()) {
                return Err(ConfigError("duplicate target id"));
            }
            let name = validate_name(&target.name)?;
            if !target_names.insert(name) {
                return Err(ConfigError("duplicate target name"));
            }
            if target.retry_limit > MAX_RETRY_LIMIT {
                return Err(ConfigError("retry limit exceeds maximum"));
            }
            if target.auto_start && target.control == Control::Independent {
                return Err(ConfigError("independent outputs cannot auto-start"));
            }
            endpoint(target)?;
            if target.preset_id.is_some() {
                // Reject invalid detached values, even while a preset takes precedence.
                target.validate_encoding(&target.encoding)?;
            }
            self.effective(target)?;
        }

        Ok(())
    }

    /// A preset replaces the entire inline encoding until the user detaches it.
    pub fn effective(&self, target: &Target) -> Result<Encoding, ConfigError> {
        let encoding = match &target.preset_id {
            Some(preset_id) => self
                .presets
                .iter()
                .find(|preset| preset.id == *preset_id)
                .map(|preset| &preset.encoding)
                .ok_or(ConfigError("referenced preset does not exist"))?,
            None => &target.encoding,
        };
        target.validate_encoding(encoding)?;
        Ok(encoding.clone())
    }
}

impl Target {
    fn validate_encoding(&self, encoding: &Encoding) -> Result<(), ConfigError> {
        if encoding.encoder == Encoder::Main && self.control != Control::Linked {
            return Err(ConfigError("main encoder requires linked control"));
        }
        validate_encoding(encoding)
    }
}

pub(super) fn validate_id(id: &str) -> Result<(), ConfigError> {
    if id.is_empty() || id.len() > MAX_ID_BYTES {
        return Err(ConfigError("invalid identifier length"));
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(ConfigError("identifier contains invalid characters"));
    }
    Ok(())
}

pub(super) fn validate_name(name: &str) -> Result<&str, ConfigError> {
    if name.len() > MAX_NAME_BYTES {
        return Err(ConfigError("name exceeds maximum byte length"));
    }
    validate_display_text(name)
}

pub(super) fn validate_display_text(name: &str) -> Result<&str, ConfigError> {
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    }) {
        return Err(ConfigError("name contains unsupported markup or control characters"));
    }
    let trimmed = name.trim();
    if trimmed.is_empty() || name != trimmed {
        return Err(ConfigError("name must be nonempty and trimmed"));
    }
    Ok(trimmed)
}

fn validate_encoding(encoding: &Encoding) -> Result<(), ConfigError> {
    if encoding.width == 0
        || encoding.width > MAX_DIMENSION
        || !encoding.width.is_multiple_of(2)
        || encoding.height == 0
        || encoding.height > MAX_DIMENSION
        || !encoding.height.is_multiple_of(2)
    {
        return Err(ConfigError("invalid video dimensions"));
    }
    // Widen to u64 before multiplying so large dimensions cannot overflow u32.
    if u64::from(encoding.width) * u64::from(encoding.height) > MAX_PIXEL_COUNT {
        return Err(ConfigError("video frame size exceeds maximum pixel budget"));
    }
    if !(1..=MAX_VIDEO_KBPS).contains(&encoding.video_kbps) {
        return Err(ConfigError("video bitrate out of range"));
    }
    if !(1..=MAX_AUDIO_KBPS).contains(&encoding.audio_kbps) {
        return Err(ConfigError("audio bitrate out of range"));
    }
    if !(1..=MAX_AUDIO_TRACK).contains(&encoding.track) {
        return Err(ConfigError("audio track out of range"));
    }
    if !(1..=MAX_KEYFRAME_SEC).contains(&encoding.keyframe_sec) {
        return Err(ConfigError("keyframe interval out of range"));
    }
    if encoding.b_frames > MAX_B_FRAMES {
        return Err(ConfigError("b-frame count exceeds maximum"));
    }
    if !matches!(encoding.fps_divisor, 1 | 2) {
        return Err(ConfigError("invalid fps divisor"));
    }
    if encoding.nvenc_tuning != NvencTuning::Standard && encoding.encoder != Encoder::Nvenc {
        return Err(ConfigError("NVENC-specific tuning requires NVENC"));
    }
    validate_device(encoding.encoder, encoding.device.as_deref())
}

fn validate_device(encoder: Encoder, device: Option<&str>) -> Result<(), ConfigError> {
    let Some(device) = device else {
        return Ok(());
    };
    if super::device::device_id(encoder, device) {
        return Ok(());
    }
    // Accept legacy references for editing. Starting still requires a verified identity.
    match encoder {
        Encoder::Vaapi => {
            let suffix = device
                .strip_prefix(VAAPI_DEVICE_PREFIX)
                .ok_or(ConfigError("invalid vaapi device path"))?;
            let node = suffix
                .parse::<u16>()
                .map_err(|_| ConfigError("invalid vaapi device path"))?;
            // Comparing the formatted value rejects leading zeros and sign prefixes.
            if node.to_string() != suffix {
                return Err(ConfigError("invalid vaapi device path"));
            }
            Ok(())
        }
        Encoder::Nvenc | Encoder::Qsv | Encoder::Amf => {
            let index = device
                .parse::<u8>()
                .map_err(|_| ConfigError("invalid encoder device index"))?;
            if index.to_string() != device {
                return Err(ConfigError("invalid encoder device index"));
            }
            Ok(())
        }
        Encoder::Auto | Encoder::VideoToolbox | Encoder::Main => {
            Err(ConfigError("device selection is unsupported for encoder"))
        }
    }
}
