//! Ticket validation, transport input policy and observable output state.
pub mod devices;
mod progress;
pub use progress::{Pressure, Progress};
pub mod buffer;
use obs_multistream_credentials::Secret;
use obs_multistream_destinations::{Protocol, Target};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval {
    pub epoch: u64,
    pub serial: u64,
    pub revision: u64,
}

impl Approval {
    pub fn matches(self, epoch: u64, serial: u64, revision: u64) -> bool {
        self == Self {
            epoch,
            serial,
            revision,
        }
    }
}

#[derive(Default)]
pub struct Rate(Option<(Duration, u64)>);

impl Rate {
    /// Use byte deltas and a monotonic clock. A reconnect may reset the native counter.
    pub fn sample(&mut self, now: Duration, total: u64) -> Option<u64> {
        let (then, last) = self.0.replace((now, total))?;
        let nanos = now.checked_sub(then)?.as_nanos();
        let bits = u128::from(total.checked_sub(last)?) * 8;
        u64::try_from((bits * 1_000_000).checked_div(nanos)?).ok()
    }
}

pub fn valid_secret(target: &Target, secret: &Secret) -> bool {
    let key = secret.key.as_str();
    let password = secret.password.as_str();
    if key.chars().any(char::is_control) || key.trim() != key {
        return false;
    }
    match target.protocol {
        Protocol::Srt => {
            key.len() <= 512
                && if target.srt_encrypted {
                    (10..=79).contains(&password.len())
                        && password.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                } else {
                    password.is_empty()
                }
        }
        Protocol::Rtmp | Protocol::Rtmps => {
            if !password.is_empty() || key.is_empty() || key.len() > 2048 {
                return false;
            }
            // librtmp decodes percent escapes in a playpath; reject hidden delimiters before handoff.
            key.split('%').skip(1).all(|part| {
                part.get(..2)
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    .is_some_and(|byte| !byte.is_ascii_control())
            })
        }
    }
}
