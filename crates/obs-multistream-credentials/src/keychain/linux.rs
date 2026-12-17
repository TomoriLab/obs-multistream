//! Use an encrypted D-Bus session with the default persistent collection only.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::time::Duration;

use secret_service::{Collection, EncryptionType, Error, Item, SecretService};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::time::{Instant, timeout_at};
use zeroize::Zeroizing;

use super::{SERVICE_NAME, Store, VaultError};

#[derive(Default)]
pub(super) struct NativeStore(OnceCell<Result<Session, VaultError>>);

struct Session {
    service: SecretService<'static>,
    deadline: Instant,
    runtime: Runtime,
}

impl Session {
    fn open() -> Result<Self, VaultError> {
        // A scoped current-thread runtime cannot leave an executor thread running after unload.
        if Handle::try_current().is_ok() {
            return Err(VaultError::Unavailable);
        }
        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|_| VaultError::Unavailable)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let service = runtime
            .block_on(async {
                timeout_at(deadline, SecretService::connect(EncryptionType::Dh)).await
            })
            .map_err(|_| VaultError::Unavailable)?
            .map_err(classify)?;
        Ok(Self {
            service,
            deadline,
            runtime,
        })
    }
}

impl NativeStore {
    fn request<T>(
        &self,
        task: impl AsyncFnOnce(&Collection<'_>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let session = self.0.get_or_init(Session::open).as_ref().map_err(|e| *e)?;
        session.runtime.block_on(async {
            timeout_at(session.deadline, async {
                let collection = session
                    .service
                    .get_default_collection()
                    .await
                    .map_err(classify)?;
                // Never request an unlock during an automatic stream start.
                collection.ensure_unlocked().await.map_err(classify)?;
                task(&collection).await
            })
            .await
            .map_err(|_| VaultError::Unavailable)?
        })
    }
}

fn classify(error: Error) -> VaultError {
    match error {
        Error::Locked | Error::Prompt | Error::PromptDisconnected => VaultError::AccessDenied,
        _ => VaultError::Unavailable,
    }
}

fn attributes(reference: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", SERVICE_NAME), ("reference", reference)])
}

async fn lookup<'a>(
    collection: &'a Collection<'_>,
    reference: &str,
) -> Result<Item<'a>, VaultError> {
    let mut found = collection
        .search_items(attributes(reference))
        .await
        .map_err(classify)?
        .into_iter();
    let item = found.next().ok_or(VaultError::NotFound)?;
    if found.next().is_some() {
        return Err(VaultError::InvalidRecord);
    }
    item.ensure_unlocked().await.map_err(classify)?;
    Ok(item)
}

impl Store for NativeStore {
    fn load(&self, reference: &str) -> Result<Zeroizing<Vec<u8>>, VaultError> {
        self.request(async |collection| {
            lookup(collection, reference)
                .await?
                .get_secret()
                .await
                .map(Zeroizing::new)
                .map_err(classify)
        })
    }

    fn put(&self, reference: &str, bytes: &[u8]) -> Result<(), VaultError> {
        self.request(async |collection| {
            collection
                .create_item(
                    "OBS Multistream",
                    attributes(reference),
                    bytes,
                    false,
                    "application/octet-stream",
                )
                .await
                .map_err(classify)?;
            Ok(())
        })
    }

    fn remove(&self, reference: &str) -> Result<(), VaultError> {
        self.request(async |collection| {
            lookup(collection, reference)
                .await?
                .delete()
                .await
                .map_err(classify)
        })
    }
}
