//! OS-backed credentials scoped to one output destination and profile.
//!
//! Use these synchronous operations from a credential worker, not from OBS
//! frontend, encoder or output callbacks. The caller owns reference generation,
//! configuration commits, version retirement and session-only credentials.

mod application;
pub mod domain;
pub mod keychain;

pub use domain::record::{Secret, VaultError};
pub use keychain::Vault;
