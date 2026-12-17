//! Profile settings and crash-safe keychain references.
mod domain;
pub mod storage;

pub use domain::document::{ProfileError, Reference};
pub use storage::file::Profile;
