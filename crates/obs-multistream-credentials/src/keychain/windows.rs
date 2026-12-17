//! Keep each credential in the current user's local Windows credential set.

use std::collections::HashMap;

use keyring_core::{Entry, Error, api::CredentialStoreApi};
use windows_native_keyring_store::Store as CredentialManager;
use zeroize::Zeroizing;

use super::{SERVICE_NAME, Store, VaultError};

#[derive(Default)]
pub(super) struct NativeStore {}

fn entry(reference: &str) -> Result<Entry, VaultError> {
    // The provider's default is Enterprise, which can roam with the user's profile.
    let options = HashMap::from([("persistence", "Local")]);
    CredentialManager::new()
        .and_then(|store| store.build(SERVICE_NAME, reference, Some(&options)))
        .map_err(classify)
}

fn classify(error: Error) -> VaultError {
    match error {
        Error::NoEntry => VaultError::NotFound,
        Error::NoStorageAccess(_) => VaultError::AccessDenied,
        Error::TooLong(_, _) => VaultError::TooLarge,
        _ => VaultError::Unavailable,
    }
}

impl Store for NativeStore {
    fn load(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        entry(reference)?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(classify)
    }

    fn put(&self, reference: &str, bytes: &[u8]) -> Result<(), VaultError> {
        entry(reference)?.set_secret(bytes).map_err(classify)
    }

    fn remove(&self, reference: &str) -> Result<(), VaultError> {
        entry(reference)?.delete_credential().map_err(classify)
    }
}
