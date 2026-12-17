#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

use obs_multistream_credentials::{Secret, Vault, VaultError};
use std::env;
use std::path::Path;
use zeroize::Zeroizing;

#[test]
#[ignore = "run tests/credentials/linux-secret-service.sh to create an isolated Secret Service"]
fn private_secret_service() -> Result<(), &'static str> {
    // Never use the login bus when cargo test --ignored is run interactively.
    let sandbox = env::var("OBS_MULTISTREAM_TEST_BUS").expect("private test directory");
    assert_eq!(env::var("HOME").as_deref(), Ok(sandbox.as_str()));
    assert!(Path::new(&sandbox).join("isolated-test").is_file());
    assert_eq!(
        env::var("DBUS_SESSION_BUS_ADDRESS"),
        Ok(format!("unix:path={sandbox}/bus"))
    );
    let service = Vault::new();
    let reference = "4a36aa42a8444f7292726fa42a648bb4";
    let binding = "test/ingest.example.invalid";
    match env::var("OBS_MULTISTREAM_TEST_MODE").as_deref() {
        Ok("empty") => assert!(matches!(
            service.read(reference, binding),
            Err(VaultError::Unavailable)
        )),
        Ok("write") => {
            let secret = Secret {
                key: Zeroizing::new("SRT-test-κ".to_owned()),
                password: Zeroizing::new("SRT-test-passphrase".to_owned()),
            };
            service
                .write(reference, binding, &secret)
                .expect("write test entry");
            assert_eq!(
                service.write(reference, binding, &secret),
                Err(VaultError::AlreadyExists)
            );
        }
        Ok("read") => {
            let secret = service
                .read(reference, binding)
                .expect("read persisted entry");
            assert!(
                secret.key.as_str() == "SRT-test-κ"
                    && secret.password.as_str() == "SRT-test-passphrase"
            );
            assert_eq!(
                service.delete(reference, "other-profile"),
                Err(VaultError::BindingMismatch)
            );
        }
        Ok("delete") => {
            service
                .delete(reference, binding)
                .expect("delete test entry");
            assert!(matches!(
                service.read(reference, binding),
                Err(VaultError::NotFound)
            ));
        }
        Ok("locked") => {
            assert!(matches!(
                service.read(reference, binding),
                Err(VaultError::AccessDenied)
            ));
        }
        _ => return Err("Invalid test scenario"),
    }
    Ok(())
}
