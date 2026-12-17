//! Project selected domain renditions onto a single destination draft.
//! Preserve audio routing and use only encoders compatible with the requested mode.
use crate::editor::Editor;
use obs_multistream_destinations::{
    Encoder, Encoding, NvencTuning, OutputLimits, Platform, Protocol, wire::ProgramFormat,
};
use obs_multistream_recommendations::{
    CHZZK_H264_RULES, Rendition, TWITCH_H264_RULES, YOUTUBE_H264_RULES, chzzk, twitch, youtube,
};
pub use obs_multistream_recommendations::{
    CimeMode, CimeStandard, Plan, TWITCH_MAX_AUDIO_KBPS, TWITCH_RTMPS_SERVER, affordable,
    available_kbps, youtube_kbps,
};

pub fn modes(platform: Platform) -> impl Iterator<Item = Rendition> {
    let direct: &[Rendition] = match platform {
        Platform::Chzzk => &CHZZK_H264_RULES,
        Platform::Twitch => &TWITCH_H264_RULES,
        Platform::YouTube | Platform::Cime | Platform::Custom => &[],
    };
    let youtube = (platform == Platform::YouTube)
        .then_some(&YOUTUBE_H264_RULES)
        .into_iter()
        .flatten()
        .map(|r| r.rendition);
    direct.iter().copied().chain(youtube)
}

fn project(base: &Encoding, profile: Rendition) -> Option<Encoding> {
    if base.encoder == Encoder::Main {
        return None;
    }
    Some(Encoding {
        nvenc_tuning: NvencTuning::Standard,
        width: profile.width,
        height: profile.height,
        video_kbps: profile.video_kbps,
        audio_kbps: profile.audio_kbps,
        keyframe_sec: profile.keyframe_sec,
        b_frames: profile.b_frames,
        ..base.clone()
    })
}

/// Seed an example configuration from a nominal catalogue plan. A live editor must use
/// `project_plan` to match the actual program and avoid guessing the OBS frame rate.
#[must_use]
pub fn apply(plan: Plan, platform: Platform, base: &Encoding) -> Option<Encoding> {
    let profile = match platform {
        Platform::Custom | Platform::Cime | Platform::Twitch => return None,
        Platform::Chzzk => plan.chzzk(),
        Platform::YouTube => plan.youtube(),
    };
    let mut encoding = project(base, profile)?;
    encoding.fps_divisor = 1;
    Some(encoding)
}

/// Return a catalogue entry without changing the base divisor. Use `project_mode` for editing.
#[must_use]
pub fn individual(platform: Platform, height: u32, fps: u8, base: &Encoding) -> Option<Encoding> {
    let profile = match platform {
        Platform::Custom | Platform::Cime => return None,
        Platform::Chzzk => chzzk(height, fps)?,
        Platform::YouTube => youtube(height, fps)?.rendition,
        Platform::Twitch => twitch(height, fps)?,
    };
    let mut projected = project(base, profile)?;
    // Use the quality preset on an explicitly selected NVENC backend. Keep automatic routing intact.
    if platform == Platform::Twitch && base.encoder == Encoder::Nvenc {
        projected.nvenc_tuning = NvencTuning::P5;
    }
    Some(projected)
}

/// Read Mbps as decimal kbps, preserving exact admission thresholds.
#[must_use]
pub fn parse_mbps(input: &str) -> Option<u32> {
    let (whole, decimal) = match input.split_once('.') {
        Some((_, "")) => return None,
        Some(pair) => pair,
        None => (input, ""),
    };
    if decimal.len() > 3
        || !whole
            .bytes()
            .chain(decimal.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let base = whole.parse::<u32>().ok()?.checked_mul(1_000)?;
    let tail = format!("{decimal:0<3}").parse::<u32>().ok()?;
    base.checked_add(tail)
}

/// The proposal and the comparison cards must apply identical capacity and parsing rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    upload: u32,
    reserved: u32,
    sessions: u8,
}

impl Budget {
    #[must_use]
    pub fn parse(upload: &str, reserved: &str, sessions: &str) -> Option<Self> {
        Some(Self {
            upload: parse_mbps(upload)?,
            reserved: parse_mbps(reserved)?,
            sessions: sessions.parse::<u8>().ok().filter(|&n| n <= 32)?,
        })
    }

    #[must_use]
    pub fn fits(self, plan: Plan) -> bool {
        plan.fits(self.upload, self.reserved, self.sessions)
    }

    #[must_use]
    pub fn fits_single(self, mode: Rendition) -> bool {
        self.fits_media(mode.total_kbps())
    }

    fn fits_media(self, kbps: u32) -> bool {
        self.limits()
            .is_some_and(|limits| limits.max_video_sessions > 0 && kbps <= limits.max_kbps)
    }

    #[must_use]
    pub fn fits_cime(self, mode: CimeMode) -> bool {
        self.fits_single(mode.rendition())
    }

    #[must_use]
    pub fn preferred(self, program: Option<ProgramFormat>) -> Option<Plan> {
        Plan::PREFERENCE
            .into_iter()
            .find(|plan| self.fits(*plan) && plan_matches(program, *plan))
    }

    #[must_use]
    pub fn limits(self) -> Option<OutputLimits> {
        Some(OutputLimits {
            max_kbps: u32::try_from(available_kbps(self.upload, self.reserved)).ok()?,
            max_video_sessions: self.sessions,
        })
    }
}

/// Persist only the resulting per-plugin limits. A recommendation alone never changes admission.
#[must_use]
pub fn output_limits(upload: &str, reserved: &str, sessions: &str) -> Option<OutputLimits> {
    Budget::parse(upload, reserved, sessions)?.limits()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Unknown,
    Hdr,
    Audio,
    Rate,
    Srt,
    Custom,
    Main,
    Active,
    Hardware,
    Invalid,
    Pending,
}

/// Treat an incomplete host sample as unavailable rather than displaying zero values.
#[must_use]
pub fn program_data(program: Option<ProgramFormat>) -> Option<ProgramFormat> {
    program.filter(|p| {
        ![
            p.width,
            p.height,
            p.fps_num,
            p.fps_den,
            p.sample_rate,
            p.channels,
        ]
        .contains(&0)
    })
}

fn source(program: Option<ProgramFormat>) -> Result<ProgramFormat, Block> {
    let p = program_data(program).ok_or(Block::Unknown)?;
    if p.hdr {
        return Err(Block::Hdr);
    }
    if p.channels != 2 {
        return Err(Block::Audio);
    }
    Ok(p)
}

fn matches_nominal_fps(fps_num: u32, fps_den: u32, target_fps: u8, divisor: u8) -> bool {
    // Compare rationals via exact u64 products to accept unreduced fractions without floats.
    let num = u64::from(fps_num);
    let den = u64::from(fps_den) * u64::from(divisor);
    let nominal = u64::from(target_fps);
    // Only the 30/60 fps family also permits the standard 1000/1001 cadence.
    num == den * nominal
        || matches!(target_fps, 30 | 60 | 120) && num * 1_001 == den * nominal * 1_000
}

fn rendition_divisor(program: Option<ProgramFormat>, rendition: Rendition) -> Option<u8> {
    divisor(program, rendition.width, rendition.height, rendition.fps)
}

/// Compute the OBS integer frame-rate divisor (1 or 2) required to realize an H.264 SDR / AAC
/// stereo rendition from the active program without upscaling or non-nominal frame rates.
#[must_use]
pub fn divisor(program: Option<ProgramFormat>, width: u32, height: u32, fps: u8) -> Option<u8> {
    let program = source(program).ok()?;
    if width == 0
        || height == 0
        || width > program.width
        || height > program.height
        || !matches!(fps, 25 | 30 | 50 | 60)
    {
        return None;
    }
    [1, 2]
        .into_iter()
        .find(|&div| matches_nominal_fps(program.fps_num, program.fps_den, fps, div))
}

/// Filter official platform renditions to those realizable from the active OBS program format.
pub fn suggestions(
    program: Option<ProgramFormat>,
    platform: Platform,
) -> impl Iterator<Item = Rendition> {
    modes(platform).filter(move |&rendition| rendition_divisor(program, rendition).is_some())
}

/// Dual-stream comparisons require both CHZZK and YouTube renditions to fit the active program.
#[must_use]
pub fn plan_matches(program: Option<ProgramFormat>, plan: Plan) -> bool {
    rendition_divisor(program, plan.chzzk()).is_some()
        && rendition_divisor(program, plan.youtube()).is_some()
}

/// Project a dual-stream plan onto one destination using the divisor required by the live program.
#[must_use]
pub fn project_plan(
    program: Option<ProgramFormat>,
    plan: Plan,
    platform: Platform,
    base: &Encoding,
) -> Option<Encoding> {
    let chzzk_div = rendition_divisor(program, plan.chzzk())?;
    let youtube_div = rendition_divisor(program, plan.youtube())?;
    let mut encoding = apply(plan, platform, base)?;
    encoding.fps_divisor = match platform {
        Platform::Custom | Platform::Cime | Platform::Twitch => return None,
        Platform::Chzzk => chzzk_div,
        Platform::YouTube => youtube_div,
    };
    Some(encoding)
}

/// Project an official single-platform mode onto a destination using the live program divisor.
#[must_use]
pub fn project_mode(
    program: Option<ProgramFormat>,
    platform: Platform,
    height: u32,
    fps: u8,
    base: &Encoding,
) -> Option<Encoding> {
    let mut encoding = individual(platform, height, fps, base)?;
    encoding.fps_divisor = divisor(program, encoding.width, encoding.height, fps)?;
    Some(encoding)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Dual(Plan),
    Single(u32, u8),
    Cime(CimeMode),
}

/// Bind the action to the exact input and draft that were shown. A program change need
/// not increment the profile revision, and the same target rate can need a different divisor.
#[derive(Clone, PartialEq, Eq)]
pub struct Recommendation {
    epoch: u64,
    serial: u64,
    revision: u64,
    destination: String,
    preset: Option<String>,
    platform: Platform,
    protocol: Protocol,
    program: ProgramFormat,
    base: Encoding,
    budget: Option<Budget>,
}

impl std::fmt::Debug for Recommendation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Destination and preset identifiers may come from a draft that has not been validated.
        out.debug_struct("Recommendation")
            .field("platform", &self.platform)
            .field("protocol", &self.protocol)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Recommendation {
    pub fn capture(editor: &Editor, budget: Option<Budget>) -> Result<Self, Block> {
        if editor.pending() {
            return Err(Block::Pending);
        }
        let target = editor.current().ok_or(Block::Invalid)?;
        if target.protocol == Protocol::Srt {
            return Err(Block::Srt);
        }
        if target.platform == Platform::Custom {
            return Err(Block::Custom);
        }
        let base = editor.effective().map_err(|_| Block::Invalid)?;
        if base.encoder == Encoder::Main {
            return Err(Block::Main);
        }
        if target.platform == Platform::Chzzk && editor.active(&target.id) {
            return Err(Block::Active);
        }
        if !has_hardware(&base, &editor.snapshot.encoders) {
            return Err(Block::Hardware);
        }
        let program = source(editor.snapshot.program)?;
        let matches_rate = |fps| matches_nominal_fps(program.fps_num, program.fps_den, fps, 1);
        let common = [30, 60, 120].into_iter().any(matches_rate);
        let pal =
            target.platform == Platform::Twitch && [25, 50, 100].into_iter().any(matches_rate);
        if !common && !pal {
            return Err(Block::Rate);
        }
        Ok(Self {
            epoch: editor.snapshot.epoch,
            serial: editor.snapshot.serial,
            revision: editor.snapshot.config.revision,
            destination: target.id.clone(),
            preset: target.preset_id.clone(),
            platform: target.platform,
            protocol: target.protocol,
            program,
            base,
            budget,
        })
    }

    /// Revalidate on the initial click and on the separate sharing confirmation.
    #[must_use]
    pub fn resolve(
        &self,
        editor: &Editor,
        budget: Option<Budget>,
        selection: Selection,
    ) -> Option<Encoding> {
        if &Self::capture(editor, budget).ok()? != self {
            return None;
        }
        match selection {
            Selection::Dual(plan) if budget?.fits(plan) => {
                project_plan(Some(self.program), plan, self.platform, &self.base)
            }
            Selection::Dual(_) => None,
            Selection::Cime(mode) => {
                if self.platform != Platform::Cime || budget.is_some_and(|b| !b.fits_cime(mode)) {
                    return None;
                }
                project_cime(
                    Some(self.program),
                    mode,
                    &self.base,
                    &editor.snapshot.encoders,
                )
            }
            Selection::Single(height, fps) => {
                let projected =
                    project_mode(Some(self.program), self.platform, height, fps, &self.base)?;
                let kbps = projected.video_kbps.checked_add(projected.audio_kbps)?;
                budget
                    .is_none_or(|b| b.fits_media(kbps))
                    .then_some(projected)
            }
        }
    }
}

fn has_hardware(base: &Encoding, available: &[Encoder]) -> bool {
    available.iter().any(|&encoder| {
        !matches!(encoder, Encoder::Main | Encoder::Auto)
            && (base.encoder == Encoder::Auto || base.encoder == encoder)
    })
}

/// CI.ME standard uses OBS's own IVS service and cannot be projected to a fixed-CBR output.
/// The two UHD examples differ in encoder cost, so a specific NVENC tuning is required.
#[must_use]
pub fn project_cime(
    program: Option<ProgramFormat>,
    mode: CimeMode,
    base: &Encoding,
    available: &[Encoder],
) -> Option<Encoding> {
    let rendition = mode.rendition();
    let divisor = rendition_divisor(program, rendition)?;
    let mut settings = project(base, rendition)?;
    settings.fps_divisor = divisor;
    if mode.is_uhd() {
        let program = program?;
        if program.width != rendition.width
            || program.height != rendition.height
            || !matches!(base.encoder, Encoder::Nvenc | Encoder::Auto)
            || !available.contains(&Encoder::Nvenc)
        {
            return None;
        }
        settings.encoder = Encoder::Nvenc;
        settings.nvenc_tuning = if mode == CimeMode::UhdStable {
            NvencTuning::P5
        } else {
            NvencTuning::P6
        };
    } else {
        if !has_hardware(base, available) {
            return None;
        }
        // The Premium guide does not prescribe B-frame count. Preserve the operator's setting.
        settings.b_frames = base.b_frames;
        settings.nvenc_tuning = base.nvenc_tuning;
    }
    Some(settings)
}
