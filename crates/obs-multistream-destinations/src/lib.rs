//! Destination settings and their bounded wire representation.
pub mod domain;
pub mod ipc;

pub use domain::ConfigError;
pub use domain::model::{
    Config, Control, Encoder, Encoding, NvencTuning, OutputLimits, Platform, Preset, Protocol,
    Target,
};
use domain::object;
pub use ipc::wire;
