//! Rust entry point for OBS Multistream. Native dependencies are opt-in for headless CI.
pub mod application;
pub mod ipc;
#[cfg(feature = "native")]
#[allow(unsafe_code)]
mod obs;

#[cfg(feature = "native")]
mod keychain;
#[cfg(feature = "native")]
mod presentation;
#[cfg(feature = "native")]
mod runtime;
