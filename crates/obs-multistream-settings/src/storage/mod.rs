//! Files are selected by the native picker. No paths, bytes or parser details enter diagnostics.
use crate::application::transfer::{Preview, Transfer};
use obs_multistream_destinations::domain::transfer::{self, MAX_BYTES, TransferError};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    mem::DropGuard,
    path::{Component, Path},
};

#[derive(Debug, PartialEq, Eq)]
pub enum FileError {
    Io,
    Path,
    Exists,
    Unsupported,
    Cancelled,
    Data(TransferError),
}

impl From<io::Error> for FileError {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}

impl From<TransferError> for FileError {
    fn from(error: TransferError) -> Self {
        Self::Data(error)
    }
}

fn linked(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

#[cfg(windows)]
fn local_disk(path: &Path) -> bool {
    use std::path::Prefix;
    // Forbid device namespaces, network shares, DOS devices and alternate data streams.
    // Mapped network drives can still present ordinary drive letters.
    let mut parts = path.components();
    let has_disk_root = matches!(
        parts.next(),
        Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    ) && matches!(parts.next(), Some(Component::RootDir));
    has_disk_root
        && parts.all(|part| {
            let Component::Normal(name) = part else {
                return false;
            };
            let Some(name) = name.to_str() else {
                return false;
            };
            let stem = name
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            !name.contains(':')
                && !name.ends_with([' ', '.'])
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !["COM", "LPT"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|n| {
                        let mut chars = n.chars();
                        matches!(
                            (chars.next(), chars.next()),
                            (Some('0'..='9' | '¹' | '²' | '³'), None)
                        )
                    })
                })
        })
}

fn check_path(path: &Path, request: &Transfer) -> Result<(), FileError> {
    if !request.open() {
        return Err(FileError::Cancelled);
    }
    if !path.is_absolute()
        || path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
        || path.components().any(|part| part == Component::ParentDir)
    {
        return Err(FileError::Path);
    }
    #[cfg(windows)]
    if !local_disk(path) {
        return Err(FileError::Path);
    }
    let directories = path.ancestors().skip(1).collect::<Vec<_>>();
    for directory in directories.into_iter().rev() {
        if !request.open() {
            return Err(FileError::Cancelled);
        }
        let metadata = fs::symlink_metadata(directory)?;
        if !metadata.is_dir() || linked(&metadata) {
            return Err(FileError::Path);
        }
    }
    Ok(())
}

fn regular_file(metadata: &Metadata) -> Result<(), FileError> {
    if !metadata.is_file() || linked(metadata) {
        return Err(FileError::Path);
    }
    if metadata.len() > MAX_BYTES as u64 {
        return Err(TransferError::TooLarge.into());
    }
    Ok(())
}

fn check_identity(before: &Metadata, after: &Metadata) -> Result<(), FileError> {
    regular_file(before)?;
    regular_file(after)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
            return Err(FileError::Path);
        }
    }
    Ok(())
}

const IO_CHUNK: usize = 8192;

fn read_bounded(file: &mut File, request: &Transfer) -> Result<Vec<u8>, FileError> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; IO_CHUNK];
    loop {
        if !request.open() {
            return Err(FileError::Cancelled);
        }
        match file.read(&mut chunk) {
            Ok(0) => return Ok(bytes),
            Ok(count) => {
                // Enforce the byte cap directly even if the file grows after metadata inspection.
                if bytes.len().saturating_add(count) > MAX_BYTES {
                    return Err(TransferError::TooLarge.into());
                }
                bytes.extend_from_slice(chunk.get(..count).ok_or(FileError::Io)?);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FileError::Io),
        }
    }
}

fn write_cancelable(file: &mut File, bytes: &[u8], request: &Transfer) -> Result<(), FileError> {
    for chunk in bytes.chunks(IO_CHUNK) {
        if !request.open() {
            return Err(FileError::Cancelled);
        }
        file.write_all(chunk)?;
    }
    Ok(())
}

pub fn import(
    path: &Path,
    request: &Transfer,
    fresh: impl FnMut() -> Option<String>,
) -> Result<Preview, FileError> {
    check_path(path, request)?;
    let before = fs::symlink_metadata(path)?;
    regular_file(&before)?;
    if !request.open() {
        return Err(FileError::Cancelled);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO or symlink swapped in after metadata inspection must not block or redirect open.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        #[cfg(unix)]
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return Err(FileError::Path),
        Err(_) => return Err(FileError::Io),
    };
    check_identity(&before, &file.metadata()?)?;
    let bytes = read_bounded(&mut file, request)?;
    if !request.open() {
        return Err(FileError::Cancelled);
    }
    let preview = request.preview(&bytes, fresh)?;
    if !request.open() {
        return Err(FileError::Cancelled);
    }
    Ok(preview)
}

pub fn export(
    path: &Path,
    request: &Transfer,
    nonce: impl FnOnce() -> Option<u128>,
) -> Result<(), FileError> {
    check_path(path, request)?;
    match fs::symlink_metadata(path) {
        Ok(_) => return Err(FileError::Exists),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(FileError::Io),
    }
    let bytes = transfer::export(request.base())?;
    let nonce = nonce().ok_or(TransferError::Random)?;
    // Recheck the selected directory after serialization and before staging any bytes.
    check_path(path, request)?;
    let temporary = path.with_file_name(format!(".obs-multistream-{nonce:032x}.tmp"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&temporary)?;
    let cleanup = DropGuard::new(temporary, |name| {
        let _ = fs::remove_file(name);
    });
    // Scope the file handle inside cleanup so Windows always closes it before unlink on error.
    {
        let mut file = file;
        write_cancelable(&mut file, &bytes, request)?;
        if !request.open() {
            return Err(FileError::Cancelled);
        }
        file.sync_all()?;
        check_identity(&file.metadata()?, &fs::symlink_metadata(&*cleanup)?)?;
    }
    check_path(path, request)?;
    if !request.commit() {
        return Err(FileError::Cancelled);
    }
    // Hard linking exposes only the complete file and atomically fails if another writer won.
    // Filesystems without hard links fail closed, without a non-atomic or overwriting fallback.
    fs::hard_link(&*cleanup, path).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => FileError::Exists,
        io::ErrorKind::Unsupported => FileError::Unsupported,
        _ => FileError::Io,
    })?;
    drop(cleanup);
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        use std::os::unix::fs::OpenOptionsExt;
        let mut dir_options = OpenOptions::new();
        dir_options
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK);
        if let Ok(directory) = dir_options.open(parent) {
            let _ = directory.sync_all();
        }
    }
    Ok(())
}
