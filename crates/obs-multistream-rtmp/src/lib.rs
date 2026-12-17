//! A synchronous RTMP(S) publisher for one dedicated OBS output worker.
//!
//! This crate does not own a media queue, reconnect policy or worker thread.
//! A fresh cancellation handle is required for each connection attempt.

mod domain;
mod network;
mod rtmp;
mod tls;

pub use domain::PublishError;
pub use network::Cancellation;
pub use rtmp::Publisher;
