use crate::domain::route::{Plan, Route};
use obs_multistream_destinations::OutputLimits;
use std::collections::HashSet;
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub video: usize,
    pub audio: usize,
    pub kbps: u64,
}

pub fn totals<'a>(routes: impl IntoIterator<Item = &'a Route>) -> Totals {
    let projected = usage(routes.into_iter().map(Demand::Pool));
    Totals {
        video: projected.video_sessions,
        audio: projected.audio_sessions,
        kbps: projected.kbps.unwrap_or_default(),
    }
}

/// Capacity demand of one plugin destination, either borrowing OBS's main encoders
/// or using encoders managed in this plugin's pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demand<'a> {
    /// Nominal bitrate of the active OBS main stream; `None` means unknown.
    Main { kbps: Option<u64> },
    /// Encoder route from this plugin's pool; identical keys share encoders.
    Pool(&'a Route),
}

impl<'a> Demand<'a> {
    /// Builds capacity demand from a resolved plan and the configured main bitrate.
    #[must_use]
    pub fn from_plan(plan: &'a Plan, main_kbps: Option<u64>) -> Self {
        match plan {
            Plan::Main => Self::Main { kbps: main_kbps },
            Plan::Pool(route) => Self::Pool(route),
        }
    }

    fn kbps(self) -> Option<u64> {
        match self {
            Self::Main { kbps } => kbps,
            Self::Pool(route) => {
                Some(u64::from(route.video.kbps).saturating_add(u64::from(route.audio.kbps)))
            }
        }
    }
}

/// Aggregated plugin resource usage across pool and borrowed-main destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub video_sessions: usize,
    pub audio_sessions: usize,
    /// Saturated total outbound bitrate across all destinations, or `None` if any
    /// borrowed-main destination has an unknown bitrate.
    pub kbps: Option<u64>,
}

/// Reason a candidate destination cannot be admitted under the configured plugin limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionError {
    /// A bandwidth cap is active, so an unknown borrowed-main bitrate must fail closed.
    UnknownMainBitrate,
    /// Projected outbound plugin bandwidth exceeds `OutputLimits::max_kbps`.
    BandwidthExceeded { required_kbps: u64, max_kbps: u32 },
    /// Opening the candidate's pool video encoder would exceed `OutputLimits::max_video_sessions`.
    VideoSessionsExceeded { required: usize, max: u8 },
}

/// Computes deduplicated pool encoder sessions and saturated per-destination bandwidth.
#[must_use]
pub fn usage<'a>(demands: impl IntoIterator<Item = Demand<'a>>) -> Usage {
    let mut video = HashSet::new();
    let mut audio = HashSet::new();
    let mut kbps = Some(0u64);
    for demand in demands {
        if let Demand::Pool(route) = demand {
            video.insert(&route.video);
            audio.insert(route.audio);
        }
        kbps = match (kbps, demand.kbps()) {
            (Some(total), Some(add)) => Some(total.saturating_add(add)),
            _ => None,
        };
    }
    Usage {
        video_sessions: video.len(),
        audio_sessions: audio.len(),
        kbps,
    }
}

/// Enforce both limits before reserving any keychain or network resources.
/// Limits apply to new admissions only. An existing stream is never stopped here.
pub fn admit<'a>(
    reserved: impl IntoIterator<Item = Demand<'a>>,
    candidate: Demand<'a>,
    limits: OutputLimits,
) -> Result<Usage, AdmissionError> {
    let projected = usage(reserved.into_iter().chain([candidate]));
    let required_kbps = projected.kbps.ok_or(AdmissionError::UnknownMainBitrate)?;
    if required_kbps > u64::from(limits.max_kbps) {
        return Err(AdmissionError::BandwidthExceeded {
            required_kbps,
            max_kbps: limits.max_kbps,
        });
    }
    if projected.video_sessions > usize::from(limits.max_video_sessions) {
        return Err(AdmissionError::VideoSessionsExceeded {
            required: projected.video_sessions,
            max: limits.max_video_sessions,
        });
    }
    Ok(projected)
}
