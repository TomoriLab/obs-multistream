#![allow(clippy::expect_used)]
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const REF_PRIMARY: &str = "0123456789abcdef0123456789abcdef";
const REF_SECONDARY: &str = "fedcba9876543210fedcba9876543210";
const BINDING_ALPHA: &str = "profile:alpha|endpoint:ingest-1";
const BINDING_BETA: &str = "profile:beta|endpoint:ingest-1";

#[derive(Default)]
struct StoreState {
    entries: BTreeMap<String, Vec<u8>>,
    forced_error: Option<VaultError>,
    replace_on_put: Option<Vec<u8>>,
    failed_reads_after_put: usize,
    deny_remove: bool,
    remove_calls: usize,
}

#[derive(Default)]
struct MemoryStore(RefCell<StoreState>);

impl MemoryStore {
    fn insert_raw(&self, reference: &str, bytes: Vec<u8>) {
        self.0
            .borrow_mut()
            .entries
            .insert(reference.to_owned(), bytes);
    }

    fn raw_bytes(&self, reference: &str) -> Option<Vec<u8>> {
        self.0.borrow().entries.get(reference).cloned()
    }
}

impl Store for MemoryStore {
    fn load(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        let mut state = self.0.borrow_mut();
        if state.failed_reads_after_put > 0 && state.entries.contains_key(reference) {
            state.failed_reads_after_put -= 1;
            return Err(VaultError::Unavailable);
        }
        if let Some(error) = state.forced_error {
            return Err(error);
        }
        state
            .entries
            .get(reference)
            .cloned()
            .map(Zeroizing::new)
            .ok_or(VaultError::NotFound)
    }

    fn put(&self, reference: &str, bytes: &[u8]) -> Result<(), VaultError> {
        let mut state = self.0.borrow_mut();
        if let Some(error) = state.forced_error {
            return Err(error);
        }
        if state.entries.contains_key(reference) {
            return Err(VaultError::AlreadyExists);
        }
        // Swap in a replacement record to simulate ambiguous bytes during read-back verification.
        let stored = state
            .replace_on_put
            .take()
            .unwrap_or_else(|| bytes.to_vec());
        state.entries.insert(reference.to_owned(), stored);
        Ok(())
    }

    fn remove(&self, reference: &str) -> Result<(), VaultError> {
        let mut state = self.0.borrow_mut();
        state.remove_calls = state.remove_calls.saturating_add(1);
        if state.deny_remove {
            return Err(VaultError::AccessDenied);
        }
        if let Some(error) = state.forced_error {
            return Err(error);
        }
        state
            .entries
            .remove(reference)
            .map_or(Err(VaultError::NotFound), |_| Ok(()))
    }
}

#[path = "../fixtures/credentials.rs"]
mod synthetic;

#[test]
fn roundtrip_unicode_and_password_only_delete() {
    let store = MemoryStore::default();
    let mut unicode = synthetic::credentials(16, 16);
    unicode.key.push_str("-스트림-αβγ");
    unicode.password.push_str("-日本語-Ω");
    write(&store, REF_PRIMARY, BINDING_ALPHA, &unicode).expect("unicode write succeeds");
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA),
        Ok(ref found) if found.key == unicode.key && found.password == unicode.password
    ));
    let mut passphrase_only = synthetic::credentials(0, 16);
    passphrase_only.password.push_str("-日本語");
    write(&store, REF_SECONDARY, BINDING_BETA, &passphrase_only).expect("password-only");
    assert!(matches!(
        read(&store, REF_SECONDARY, BINDING_BETA),
        Ok(ref found) if found.key.is_empty() && found.password == passphrase_only.password
    ));
    delete(&store, REF_SECONDARY, BINDING_BETA).expect("delete succeeds");
    assert!(matches!(
        read(&store, REF_SECONDARY, BINDING_BETA),
        Err(VaultError::NotFound)
    ));
}

#[test]
fn missing_store_conflict_and_cross_profile_binding() {
    let missing = MemoryStore::default();
    missing.0.borrow_mut().forced_error = Some(VaultError::Unavailable);
    let sample = synthetic::credentials(18, 14);
    assert_eq!(
        write(&missing, REF_PRIMARY, BINDING_ALPHA, &sample),
        Err(VaultError::Unavailable)
    );
    assert!(matches!(
        read(&missing, REF_PRIMARY, BINDING_ALPHA),
        Err(VaultError::Unavailable)
    ));
    assert_eq!(
        delete(&missing, REF_PRIMARY, BINDING_ALPHA),
        Err(VaultError::Unavailable)
    );
    let store = MemoryStore::default();
    write(&store, REF_PRIMARY, BINDING_ALPHA, &sample).expect("initial write");
    assert_eq!(
        write(
            &store,
            REF_PRIMARY,
            BINDING_ALPHA,
            &synthetic::credentials(12, 0)
        ),
        Err(VaultError::AlreadyExists)
    );
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_BETA),
        Err(VaultError::BindingMismatch)
    ));
    assert_eq!(
        delete(&store, REF_PRIMARY, BINDING_BETA),
        Err(VaultError::BindingMismatch)
    );
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA),
        Ok(ref found) if found.key == sample.key && found.password == sample.password
    ));
}

#[test]
fn validation_oversized_and_malformed_records() {
    let store = MemoryStore::default();
    let valid = synthetic::credentials(17, 0);
    assert_eq!(
        write(&store, "ABCDEF", BINDING_ALPHA, &valid),
        Err(VaultError::InvalidReference)
    );
    assert_eq!(
        write(&store, REF_PRIMARY, "", &valid),
        Err(VaultError::InvalidInput)
    );
    for invalid_field in ["", "a\0b", "a\nb", "a\x07b"] {
        let mut invalid = synthetic::credentials(0, 0);
        invalid.key.push_str(invalid_field);
        assert_eq!(
            write(&store, REF_PRIMARY, BINDING_ALPHA, &invalid),
            Err(VaultError::InvalidInput)
        );
    }
    assert_eq!(
        write(
            &store,
            REF_PRIMARY,
            BINDING_ALPHA,
            &synthetic::credentials(2600, 0)
        ),
        Err(VaultError::TooLarge)
    );
    assert!(store.raw_bytes(REF_PRIMARY).is_none());
    store.insert_raw(REF_PRIMARY, Vec::new());
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA),
        Err(VaultError::InvalidRecord)
    ));
    store.insert_raw(REF_PRIMARY, vec![0xff, 0x00, 0x01, 0x02]);
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA),
        Err(VaultError::InvalidRecord)
    ));
    write(&store, REF_SECONDARY, BINDING_ALPHA, &valid).expect("seed valid record");
    let mut truncated = store.raw_bytes(REF_SECONDARY).expect("seed bytes");
    truncated.truncate(truncated.len() / 2);
    store.insert_raw(REF_PRIMARY, truncated);
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA),
        Err(VaultError::InvalidRecord)
    ));
}

#[test]
fn error_secrecy_and_failed_verification_preserves_replacement() {
    let store = MemoryStore::default();
    let replacement = synthetic::credentials(20, 18);
    assert_eq!(format!("{replacement:?}"), "[REDACTED]");
    write(&store, REF_SECONDARY, BINDING_BETA, &replacement).expect("replacement write");
    let error = read(&store, REF_SECONDARY, BINDING_ALPHA).expect_err("binding mismatch");
    let rendered = format!("{error:?} {error}");
    assert!(
        !rendered.contains(replacement.key.as_str())
            && !rendered.contains(replacement.password.as_str())
    );
    store.0.borrow_mut().replace_on_put = store.raw_bytes(REF_SECONDARY);
    let candidate = synthetic::credentials(14, 13);
    assert_eq!(
        write(&store, REF_PRIMARY, BINDING_ALPHA, &candidate),
        Err(VaultError::VerificationFailed)
    );
    assert_eq!(store.0.borrow().remove_calls, 0);
    assert_eq!(store.raw_bytes(REF_PRIMARY), store.raw_bytes(REF_SECONDARY));
    // A copied item must not validate against a different keychain address.
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_BETA),
        Err(VaultError::BindingMismatch)
    ));
}

#[test]
fn transient_readback_failure_cleans_only_the_new_reference() {
    let store = MemoryStore::default();
    let secret = synthetic::credentials(18, 0);
    write(&store, REF_PRIMARY, BINDING_ALPHA, &secret).expect("seed");
    store.0.borrow_mut().failed_reads_after_put = 1;
    assert_eq!(
        write(
            &store,
            REF_SECONDARY,
            BINDING_ALPHA,
            &synthetic::credentials(15, 0)
        ),
        Err(VaultError::VerificationFailed)
    );
    assert!(store.raw_bytes(REF_SECONDARY).is_none());
    assert!(matches!(
        read(&store, REF_PRIMARY, BINDING_ALPHA), Ok(found) if found.key == secret.key
    ));
}

#[test]
fn accepts_exact_record_limit_and_rejects_malformed_bytes() {
    let store = MemoryStore::default();
    let capacity = MAX_RECORD_BYTES - HEADER_LEN;
    write(
        &store,
        REF_PRIMARY,
        BINDING_ALPHA,
        &synthetic::credentials(capacity, 0),
    )
    .expect("exact size");
    let record = store.raw_bytes(REF_PRIMARY).expect("exact size stored");
    assert_eq!(record.len(), MAX_RECORD_BYTES);
    assert_eq!(
        write(
            &store,
            REF_SECONDARY,
            BINDING_ALPHA,
            &synthetic::credentials(capacity, 1)
        ),
        Err(VaultError::TooLarge)
    );

    let mut bad_utf8 = record.clone();
    *bad_utf8.last_mut().expect("key byte") = 0xff;
    let mut overlong = record.clone();
    overlong.push(0);
    let mut truncated = record;
    truncated.pop();
    for malformed in [bad_utf8, overlong, truncated] {
        store.insert_raw(REF_PRIMARY, malformed);
        assert!(matches!(
            read(&store, REF_PRIMARY, BINDING_ALPHA),
            Err(VaultError::InvalidRecord)
        ));
        assert_eq!(
            delete(&store, REF_PRIMARY, BINDING_ALPHA),
            Err(VaultError::InvalidRecord)
        );
        assert_eq!(store.0.borrow().remove_calls, 0);
    }
}

#[test]
fn rollback_failure_must_reach_the_caller() {
    let store = MemoryStore::default();
    store.0.borrow_mut().failed_reads_after_put = 1;
    store.0.borrow_mut().deny_remove = true;
    assert_eq!(
        write(
            &store,
            REF_PRIMARY,
            BINDING_ALPHA,
            &synthetic::credentials(15, 0)
        ),
        Err(VaultError::AccessDenied)
    );
    assert!(store.raw_bytes(REF_PRIMARY).is_some());
}

#[test]
fn invalid_requests_fail_before_opening_a_keychain() {
    let store = MemoryStore::default();
    store.0.borrow_mut().forced_error = Some(VaultError::Unavailable);
    let secret = synthetic::credentials(16, 16);
    assert_eq!(format!("{secret:?}"), "[REDACTED]");
    for reference in [
        "",
        "a.b",
        "0123456789ABCDEF0123456789ABCDEF",
        "1234567890123456789012345678901",
    ] {
        assert!(matches!(
            read(&store, reference, "test"),
            Err(VaultError::InvalidReference)
        ));
        assert_eq!(
            write(&store, reference, "test", &secret),
            Err(VaultError::InvalidReference)
        );
        assert_eq!(
            delete(&store, reference, "test"),
            Err(VaultError::InvalidReference)
        );
    }
}

#[test]
fn a_double_readback_outage_keeps_the_candidate_eligible_for_cleanup() {
    let store = MemoryStore::default();
    store.0.borrow_mut().failed_reads_after_put = 2;
    let error = write(
        &store,
        REF_PRIMARY,
        BINDING_ALPHA,
        &synthetic::credentials(17, 0),
    );
    assert_eq!(error, Err(VaultError::Unavailable));
    assert!(store.raw_bytes(REF_PRIMARY).is_some());
    delete(&store, REF_PRIMARY, BINDING_ALPHA).expect("deferred cleanup");
    assert!(store.raw_bytes(REF_PRIMARY).is_none());
}

#[test]
fn a_replacement_at_the_same_keychain_address_survives_failed_verification() {
    for failed_reads in [0, 1] {
        let store = MemoryStore::default();
        let replacement = synthetic::credentials(21, 0);
        let bytes = encode_record(REF_PRIMARY, BINDING_ALPHA, &replacement).expect("encode");
        store.0.borrow_mut().replace_on_put = Some(bytes.to_vec());
        store.0.borrow_mut().failed_reads_after_put = failed_reads;
        assert_eq!(
            write(
                &store,
                REF_PRIMARY,
                BINDING_ALPHA,
                &synthetic::credentials(17, 0)
            ),
            Err(VaultError::VerificationFailed)
        );
        assert_eq!(store.0.borrow().remove_calls, 0);
        assert!(matches!(read(&store, REF_PRIMARY, BINDING_ALPHA),
            Ok(value) if value.key.as_str() == replacement.key.as_str()
        ));
    }
}

#[test]
fn generated_test_values_preserve_byte_boundaries_and_empty_fields() {
    for (key_len, pass_len) in [(0, 0), (16, 0), (0, 10), (513, 79), (MAX_RECORD_BYTES, 1)] {
        let value = synthetic::credentials(key_len, pass_len);
        assert_eq!(value.key.len(), key_len);
        assert_eq!(value.password.len(), pass_len);
        assert!(
            value
                .key
                .bytes()
                .chain(value.password.bytes())
                .all(|byte| byte.is_ascii_alphanumeric())
        );
        assert_eq!(format!("{value:?}"), "[REDACTED]");
    }
}
