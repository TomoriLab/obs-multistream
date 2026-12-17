//! Use unsynchronized generic password items in the current user's default keychain.

use core_foundation::data::CFData;
use security_framework::base::Error;
use security_framework::item::{
    CloudSync, ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, SearchResult,
};
use zeroize::Zeroizing;

use super::{SERVICE_NAME, Store, VaultError};

#[derive(Default)]
pub(super) struct NativeStore {}

fn query(reference: &str) -> ItemSearchOptions {
    let mut query = ItemSearchOptions::new();
    query
        .class(ItemClass::generic_password())
        .service(SERVICE_NAME)
        .account(reference)
        .cloud_sync(CloudSync::MatchSyncNo);
    query
}

fn classify(error: Error) -> VaultError {
    // These are Security.framework OSStatus values, independent of locale.
    match error.code() {
        -25300 => VaultError::NotFound,
        -25299 => VaultError::AlreadyExists,
        -25293 | -25308 | -128 => VaultError::AccessDenied,
        _ => VaultError::Unavailable,
    }
}

impl Store for NativeStore {
    fn load(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let items = query(reference)
            .load_data(true)
            .skip_authenticated_items(true)
            .search()
            .map_err(classify)?;
        match items.into_iter().next() {
            Some(SearchResult::Data(bytes)) => Ok(Zeroizing::new(bytes)),
            Some(_) => Err(VaultError::InvalidRecord),
            None => Err(VaultError::NotFound),
        }
    }

    fn put(&self, reference: &str, bytes: &[u8]) -> Result<(), VaultError> {
        // SecItemAdd rejects duplicates and defaults to device-local storage.
        ItemAddOptions::new(ItemAddValue::Data {
            class: ItemClass::generic_password(),
            data: CFData::from_buffer(bytes),
        })
        .set_service(SERVICE_NAME)
        .set_account_name(reference)
        .add()
        .map_err(classify)
    }

    fn remove(&self, reference: &str) -> Result<(), VaultError> {
        query(reference).delete().map_err(classify)
    }
}
