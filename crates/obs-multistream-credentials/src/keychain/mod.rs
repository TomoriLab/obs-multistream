use crate::application::vault::{Store, delete, read, write};
use crate::{Secret, VaultError};
use std::sync::Mutex;
const SERVICE_NAME: &str = "dev.tomorilab.obs-multistream";

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
mod platform;
use platform::NativeStore;

/// A persistent, per-user store that never falls back to a file or in-memory backend.
#[derive(Default)]
pub struct Vault;

impl Vault {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Store a new version under a fresh, random lowercase 128-bit hexadecimal identifier.
    ///
    /// Validation errors, collisions and `VerificationFailed` do not authorize a delete.
    /// A failed rollback propagates the provider error so the caller can retry cleanup.
    pub fn write(&self, reference: &str, binding: &str, secret: &Secret) -> Result<(), VaultError> {
        let _guard = ACCESS.lock().map_err(|_| VaultError::Unavailable)?;
        write(&NativeStore::default(), reference, binding, secret)
    }

    /// Read only when the protected binding matches the current profile, server and policy.
    pub fn read(&self, reference: &str, binding: &str) -> Result<Secret, VaultError> {
        let _guard = ACCESS.lock().map_err(|_| VaultError::Unavailable)?;
        read(&NativeStore::default(), reference, binding)
    }

    /// Verify ownership before deleting a retired version.
    pub fn delete(&self, reference: &str, binding: &str) -> Result<(), VaultError> {
        let _guard = ACCESS.lock().map_err(|_| VaultError::Unavailable)?;
        delete(&NativeStore::default(), reference, binding)
    }
}

// Keychain operations span several system calls and must not race other plugin workers.
static ACCESS: Mutex<()> = Mutex::new(());
