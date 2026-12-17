//! Profile-scoped storage. All OS credential I/O lives outside this module.
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::DropGuard;
use std::path::{Path, PathBuf};

use crate::domain::document::*;
use obs_multistream_destinations::Config;
const FILE_LIMIT: u64 = 256 * 1024;
impl From<io::Error> for ProfileError {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

fn random_id() -> Result<String, ProfileError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| ProfileError::Random)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

const PROFILE_MARKER: &str = ".obs-multistream-id";

fn profile_directory(profile: &Path) -> Result<PathBuf, ProfileError> {
    // Trailing separators or a final "." would make Unix lstat follow a profile symlink.
    let profile: PathBuf = profile.components().collect();
    // Only a real OBS profile may receive a marker. Never create an input directory.
    if !profile.is_absolute()
        || profile
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        || !profile.symlink_metadata()?.is_dir()
        || !profile.join("basic.ini").symlink_metadata()?.is_file()
    {
        return Err(ProfileError::Invalid);
    }
    Ok(profile.canonicalize()?)
}

fn profile_id(directory: &Path, location: &str) -> Result<String, ProfileError> {
    let marker = directory.join(PROFILE_MARKER);
    let exists = match marker.symlink_metadata() {
        Ok(meta) => {
            // A path digest followed by a 128-bit random ID, both encoded as lowercase hex.
            if !meta.is_file() || meta.len() != 96 {
                return Err(ProfileError::Invalid);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
                    return Err(ProfileError::Invalid);
                }
            }
            let mut bytes = Vec::new();
            File::open(&marker)?.take(97).read_to_end(&mut bytes)?;
            if bytes.len() != 96 || !bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(ProfileError::Invalid);
            }
            let value = std::str::from_utf8(&bytes).map_err(|_| ProfileError::Invalid)?;
            if let Some(id) = value.strip_prefix(location) {
                return Ok(id.to_owned());
            }
            // A copied profile needs its own nonce before it can be renamed to the source path.
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    #[cfg(unix)]
    if directory.metadata()?.permissions().readonly() {
        return Err(ProfileError::Storage);
    }
    let id = random_id()?;
    write_private(&marker, format!("{location}{id}").as_bytes(), exists)?;
    Ok(id)
}

/// Lifetime of one writer lease, independent from OBS's recursive copy of profile folders.
pub struct Profile {
    path: PathBuf,
    current: Document,
    // A persisted cleanup entry is never itself authorization to activate a credential.
    pending: BTreeMap<String, Reference>,
    _lease: File,
}

impl Profile {
    pub fn open(root: &Path, obs_profile: &Path) -> Result<Self, ProfileError> {
        if !root.is_absolute() {
            return Err(ProfileError::Invalid);
        }
        let directory = profile_directory(obs_profile)?;
        let location = digest(directory.as_os_str().as_encoded_bytes());
        fs::create_dir_all(root)?;
        let lease = private_options()
            .read(true)
            .create(true)
            .open(root.join(format!("{location}.lock")))?;
        lease.try_lock().map_err(|err| match err {
            fs::TryLockError::WouldBlock => ProfileError::Busy,
            fs::TryLockError::Error(_) => ProfileError::Storage,
        })?;
        // OBS copies whole directories on duplication. A path alone is also reused after deletion.
        let marker = profile_id(&directory, &location)?;
        let scope = digest(format!("{location}:{marker}").as_bytes());
        let path = root.join(format!("{scope}.json"));
        let current = match File::open(&path) {
            Ok(file) => {
                let mut data = Vec::new();
                file.take(FILE_LIMIT + 1).read_to_end(&mut data)?;
                if data.len() as u64 > FILE_LIMIT || !data.trim_ascii_start().starts_with(b"{") {
                    return Err(ProfileError::Invalid);
                }
                let doc: Document =
                    serde_json::from_slice(&data).map_err(|_| ProfileError::Invalid)?;
                doc.validate(&scope)?;
                doc
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Document {
                scope,
                config: Config::default(),
                active: BTreeMap::new(),
                retired: Vec::new(),
                last_version: 0,
            },
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            current,
            pending: BTreeMap::new(),
            _lease: lease,
        })
    }

    pub fn config(&self) -> &Config {
        &self.current.config
    }
    pub fn reference(&self, id: &str) -> Option<&Reference> {
        self.current.active.get(id)
    }
    pub fn retired(&self) -> &[Reference] {
        &self.current.retired
    }

    pub fn save(&mut self, mut config: Config) -> Result<(), ProfileError> {
        if config.revision != self.current.config.revision {
            return Err(ProfileError::Conflict);
        }
        config.revision = config
            .revision
            .checked_add(1)
            .ok_or(ProfileError::Conflict)?;
        let mut next = self.current.clone();
        next.config = config;
        for (id, item) in &self.current.active {
            if next.binding(id).as_ref() != Some(&item.binding) {
                next.active.remove(id);
                next.retired.push(item.clone());
            }
        }
        self.commit(next)?;
        self.pending
            .retain(|id, item| self.current.binding(id).as_ref() == Some(&item.binding));
        Ok(())
    }

    /// Record an unreferenced candidate before any write to the OS. A crash cannot orphan a key.
    pub fn prepare_key(&mut self, id: &str) -> Result<Reference, ProfileError> {
        let binding = self.current.binding(id).ok_or(ProfileError::Conflict)?;
        let mut next = self.current.clone();
        next.last_version = next
            .last_version
            .checked_add(1)
            .ok_or(ProfileError::Conflict)?;
        let item = Reference {
            reference: random_id()?,
            binding,
            version: next.last_version,
        };
        next.retired.push(item.clone());
        self.commit(next)?;
        self.pending.insert(id.to_owned(), item.clone());
        Ok(item)
    }

    /// Call only after the keychain confirms a successful write and read-back.
    pub fn activate_key(&mut self, id: &str, item: &Reference) -> Result<(), ProfileError> {
        if self.pending.get(id) != Some(item)
            || self.current.binding(id).as_ref() != Some(&item.binding)
            || self
                .reference(id)
                .is_some_and(|old| old.version >= item.version)
        {
            return Err(ProfileError::Conflict);
        }
        let mut next = self.current.clone();
        remove_retired(&mut next, item)?;
        if let Some(old) = next.active.insert(id.to_owned(), item.clone()) {
            next.retired.push(old)
        }
        self.commit(next)?;
        self.pending.remove(id);
        Ok(())
    }

    pub fn forget(&mut self, id: &str) -> Result<(), ProfileError> {
        let mut next = self.current.clone();
        if let Some(old) = next.active.remove(id) {
            next.retired.push(old);
            self.commit(next)?
        }
        self.pending.remove(id);
        Ok(())
    }

    pub fn confirm_deleted(&mut self, item: &Reference) -> Result<(), ProfileError> {
        let mut next = self.current.clone();
        remove_retired(&mut next, item)?;
        self.commit(next)?;
        self.pending.retain(|_, pending| pending != item);
        Ok(())
    }

    fn commit(&mut self, next: Document) -> Result<(), ProfileError> {
        next.validate(&self.current.scope)?;
        let data = serde_json::to_vec(&next).map_err(|_| ProfileError::Invalid)?;
        if data.len() as u64 > FILE_LIMIT {
            return Err(ProfileError::Invalid);
        }
        write_private(&self.path, &data, true)?;
        self.current = next;
        Ok(())
    }
}

// Write complete records under the profile lease before publishing either a marker or JSON.
fn write_private(path: &Path, data: &[u8], replace: bool) -> Result<(), ProfileError> {
    let tmp = path.with_extension(format!("{}.tmp", random_id()?));
    let mut file = private_options().create_new(true).open(&tmp)?;
    let pending = DropGuard::new(tmp, |name: PathBuf| {
        let _ = fs::remove_file(name);
    });
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    if !replace
        && !path
            .symlink_metadata()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    {
        return Err(ProfileError::Conflict);
    }
    fs::rename(&*pending, path)?;
    DropGuard::dismiss(pending);
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = File::open(parent)
    {
        // Directory sync is best effort on filesystems that reject it after rename.
        let _ = dir.sync_all();
    }
    Ok(())
}

fn remove_retired(doc: &mut Document, item: &Reference) -> Result<(), ProfileError> {
    let index = doc
        .retired
        .iter()
        .position(|x| x == item)
        .ok_or(ProfileError::Conflict)?;
    doc.retired.swap_remove(index);
    Ok(())
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
