pub mod device;
mod endpoint;
pub mod model;
pub mod object;
pub mod transfer;
use std::fmt;
/// Diagnostics contain static descriptions only, never endpoint or credential input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigError(&'static str);

impl fmt::Display for ConfigError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0)
    }
}

impl std::error::Error for ConfigError {}
