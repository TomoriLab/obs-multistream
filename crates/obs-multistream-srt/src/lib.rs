//! An interruptible, publish-only SRT caller. Protocol state never runs on an OBS callback.
mod domain;
mod network;
mod srt;
pub use domain::{Options, PublishError};
pub use network::Publisher;
