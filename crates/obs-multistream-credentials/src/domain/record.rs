use std::{error::Error, fmt};
use zeroize::Zeroizing;
/// Stream key or SRT Stream ID, and the optional SRT passphrase.
pub struct Secret {
    pub key: Zeroizing<String>,
    pub password: Zeroizing<String>,
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

/// Backend failures are classified without forwarding provider text or identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VaultError {
    InvalidReference,
    InvalidInput,
    TooLarge,
    NotFound,
    AlreadyExists,
    AccessDenied,
    Unavailable,
    InvalidRecord,
    BindingMismatch,
    VerificationFailed,
}

impl fmt::Display for VaultError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidReference => "invalid credential reference",
            Self::InvalidInput => "invalid credential data",
            Self::TooLarge => "credential exceeds storage limit",
            Self::NotFound => "credential not found",
            Self::AlreadyExists => "credential reference already in use",
            Self::AccessDenied => "credential store locked or inaccessible",
            Self::Unavailable => "credential store unavailable",
            Self::InvalidRecord => "invalid credential record",
            Self::BindingMismatch => "credential does not match this destination",
            Self::VerificationFailed => "credential write verification failed",
        })
    }
}

impl Error for VaultError {}

const RECORD_MAGIC: [u8; 4] = *b"OMCV";
const RECORD_VERSION_V1: u8 = 1;
const REFERENCE_HEX_LEN: usize = 32;
const DIGEST_LEN: usize = 32;
const LENGTH_FIELD_LEN: usize = 2;
pub(crate) const HEADER_LEN: usize = RECORD_MAGIC.len() + 1 + DIGEST_LEN + (LENGTH_FIELD_LEN * 2);
// Use the Windows Credential Manager blob limit on every platform.
pub(crate) const MAX_RECORD_BYTES: usize = 2560;
const DIGEST_DOMAIN: &[u8] = b"obs-multistream-credentials:binding:v1\0";

pub(crate) fn validate_reference(reference: &str) -> Result<(), VaultError> {
    let valid = reference.len() == REFERENCE_HEX_LEN
        && reference
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if valid {
        Ok(())
    } else {
        Err(VaultError::InvalidReference)
    }
}

pub(crate) fn validate_binding(binding: &str) -> Result<(), VaultError> {
    if binding.is_empty() {
        Err(VaultError::InvalidInput)
    } else {
        Ok(())
    }
}

fn is_forbidden_secret_char(character: char) -> bool {
    character.is_control() || matches!(character, '\u{2028}' | '\u{2029}')
}

pub(crate) fn has_valid_secret_parts(key: &str, password: &str) -> bool {
    !(key.is_empty() && password.is_empty())
        && !key.chars().any(is_forbidden_secret_char)
        && !password.chars().any(is_forbidden_secret_char)
}

// This digest links the protected record to its intended use. The OS store provides access control.
fn compute_binding_digest(reference: &str, binding: &str) -> [u8; DIGEST_LEN] {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(DIGEST_DOMAIN);
    hasher.update(reference.as_bytes());
    hasher.update([0u8]);
    hasher.update(binding.as_bytes());
    hasher.finalize().into()
}

pub(crate) fn encode_record(
    reference: &str,
    binding: &str,
    secret: &Secret,
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    let key_bytes = secret.key.as_bytes();
    let password_bytes = secret.password.as_bytes();
    let total_len = HEADER_LEN
        .checked_add(key_bytes.len())
        .and_then(|length| length.checked_add(password_bytes.len()))
        .ok_or(VaultError::TooLarge)?;
    if total_len > MAX_RECORD_BYTES {
        return Err(VaultError::TooLarge);
    }
    let key_len = u16::try_from(key_bytes.len()).map_err(|_| VaultError::TooLarge)?;
    let password_len = u16::try_from(password_bytes.len()).map_err(|_| VaultError::TooLarge)?;
    let digest = compute_binding_digest(reference, binding);

    // Pre-allocate exact capacity so secret bytes never reallocate across heap buffers.
    let mut encoded = Zeroizing::new(Vec::with_capacity(total_len));
    encoded.extend_from_slice(&RECORD_MAGIC);
    encoded.push(RECORD_VERSION_V1);
    encoded.extend_from_slice(&digest);
    encoded.extend_from_slice(&key_len.to_be_bytes());
    encoded.extend_from_slice(&password_len.to_be_bytes());
    encoded.extend_from_slice(key_bytes);
    encoded.extend_from_slice(password_bytes);
    Ok(encoded)
}

pub(crate) fn parse_and_verify_record<'a>(
    raw: &'a [u8],
    reference: &str,
    binding: &str,
) -> Result<(&'a str, &'a str), VaultError> {
    if raw.len() > MAX_RECORD_BYTES {
        return Err(VaultError::InvalidRecord);
    }
    let rest = raw
        .strip_prefix(&RECORD_MAGIC)
        .ok_or(VaultError::InvalidRecord)?;
    let (&[version], rest) = rest
        .split_first_chunk::<1>()
        .ok_or(VaultError::InvalidRecord)?;
    if version != RECORD_VERSION_V1 {
        return Err(VaultError::InvalidRecord);
    }
    let (stored_digest, rest) = rest
        .split_first_chunk::<DIGEST_LEN>()
        .ok_or(VaultError::InvalidRecord)?;
    let (key_len_bytes, rest) = rest
        .split_first_chunk::<LENGTH_FIELD_LEN>()
        .ok_or(VaultError::InvalidRecord)?;
    let (password_len_bytes, rest) = rest
        .split_first_chunk::<LENGTH_FIELD_LEN>()
        .ok_or(VaultError::InvalidRecord)?;
    let key_len = usize::from(u16::from_be_bytes(*key_len_bytes));
    let password_len = usize::from(u16::from_be_bytes(*password_len_bytes));

    let (key_bytes, rest) = rest
        .split_at_checked(key_len)
        .ok_or(VaultError::InvalidRecord)?;
    let (password_bytes, trailing) = rest
        .split_at_checked(password_len)
        .ok_or(VaultError::InvalidRecord)?;
    if !trailing.is_empty() {
        return Err(VaultError::InvalidRecord);
    }
    let key = std::str::from_utf8(key_bytes).map_err(|_| VaultError::InvalidRecord)?;
    let password = std::str::from_utf8(password_bytes).map_err(|_| VaultError::InvalidRecord)?;
    if !has_valid_secret_parts(key, password) {
        return Err(VaultError::InvalidRecord);
    }
    let expected_digest = compute_binding_digest(reference, binding);
    if *stored_digest != expected_digest {
        return Err(VaultError::BindingMismatch);
    }
    Ok((key, password))
}
