use crate::domain::record::*;
use zeroize::Zeroizing;
pub(crate) trait Store {
    fn load(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>, VaultError>;
    fn put(&self, reference: &str, bytes: &[u8]) -> Result<(), VaultError>;
    fn remove(&self, reference: &str) -> Result<(), VaultError>;
}

pub(crate) fn write(
    store: &impl Store,
    reference: &str,
    binding: &str,
    secret: &Secret,
) -> Result<(), VaultError> {
    validate_reference(reference)?;
    validate_binding(binding)?;
    if !has_valid_secret_parts(secret.key.as_str(), secret.password.as_str()) {
        return Err(VaultError::InvalidInput);
    }
    let encoded = encode_record(reference, binding, secret)?;
    // Preflight with load so existing items are never overwritten and store errors propagate.
    match store.load(reference) {
        Err(VaultError::NotFound) => {}
        Ok(_) => return Err(VaultError::AlreadyExists),
        Err(error) => return Err(error),
    }
    store.put(reference, encoded.as_slice())?;
    verify_written_record(store, reference, encoded.as_slice())
}

pub(crate) fn read(
    store: &impl Store,
    reference: &str,
    binding: &str,
) -> Result<Secret, VaultError> {
    validate_reference(reference)?;
    validate_binding(binding)?;
    let raw = store.load(reference)?;
    let (key, password) = parse_and_verify_record(raw.as_slice(), reference, binding)?;
    Ok(Secret {
        key: Zeroizing::new(key.to_owned()),
        password: Zeroizing::new(password.to_owned()),
    })
}

pub(crate) fn delete(store: &impl Store, reference: &str, binding: &str) -> Result<(), VaultError> {
    validate_reference(reference)?;
    validate_binding(binding)?;
    let raw = store.load(reference)?;
    parse_and_verify_record(raw.as_slice(), reference, binding)?;
    store.remove(reference)
}

fn verify_written_record(
    store: &impl Store,
    reference: &str,
    expected: &[u8],
) -> Result<(), VaultError> {
    match store.load(reference) {
        Ok(stored) if stored.as_slice() == expected => Ok(()),
        // Leave ambiguous or replaced entries untouched when read-back bytes differ.
        Ok(_) => Err(VaultError::VerificationFailed),
        Err(_) => match store.load(reference) {
            // Remove after a transient read-back failure only if a fresh load matches our exact bytes.
            Ok(current) if current.as_slice() == expected => {
                store.remove(reference)?;
                Err(VaultError::VerificationFailed)
            }
            // Leave different bytes untouched, and treat an absent entry as already cleaned up.
            Ok(_) | Err(VaultError::NotFound) => Err(VaultError::VerificationFailed),
            // A second read failure leaves ownership unresolved. Keep the cleanup record.
            Err(error) => Err(error),
        },
    }
}

#[cfg(test)]
#[path = "../../../../tests/credentials/unit.rs"]
mod tests;
