//! Private atomic storage. Cooperating writers serialize through an advisory lock.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug)]
pub(crate) struct Snapshot {
    // Hold the inode to prevent reuse after unlink.
    _file: File,
    bytes: Vec<u8>,
    dev: u64,
    ino: u64,
    mode: u32,
}

impl Snapshot {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Debug)]
pub(crate) enum WriteError {
    Conflict,
    Io(io::Error),
}

impl From<io::Error> for WriteError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub(crate) const MAX_BYTES: usize = 1024 * 1024;

pub(crate) fn read(path: &Path) -> io::Result<Option<Snapshot>> {
    let before = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !before.is_file() {
        return Err(io::Error::other("configuration must be a regular file"));
    }
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if before.dev() != meta.dev() || before.ino() != meta.ino() {
        return Err(io::Error::other("configuration changed while opening"));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(Some(Snapshot {
        _file: file,
        bytes,
        dev: meta.dev(),
        ino: meta.ino(),
        mode: meta.mode(),
    }))
}

pub(super) fn matches(a: Option<&Snapshot>, b: Option<&Snapshot>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.dev == b.dev && a.ino == b.ino && a.bytes == b.bytes,
        _ => false,
    }
}

struct Temporary(std::path::PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
pub(crate) fn replace(
    path: &Path,
    original: Option<&Snapshot>,
    bytes: &[u8],
) -> Result<Snapshot, WriteError> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge).into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(parent)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing configuration filename"))?;
    // Linux flock on the directory needs no auxiliary file.
    let lock = File::open(parent)?;
    lock.lock()?;
    let current = read(path)?;
    if !matches(original, current.as_ref()) {
        return Err(WriteError::Conflict);
    }
    if let Some(current) = current
        && current.bytes == bytes
        && current.mode & 0o7777 == 0o600
    {
        return Ok(current);
    }
    let (temporary, mut file) = loop {
        let candidate = parent.join(format!(
            ".{}.{}.{}.tmp",
            name.to_string_lossy(),
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&candidate)
        {
            Ok(file) => break (Temporary(candidate), file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    };
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    let meta = file.metadata()?;
    let result = Snapshot {
        _file: file,
        bytes: bytes.to_vec(),
        dev: meta.dev(),
        ino: meta.ino(),
        mode: meta.mode(),
    };
    if !matches(original, read(path)?.as_ref()) {
        return Err(WriteError::Conflict);
    }
    if original.is_none() {
        match fs::hard_link(&temporary.0, path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(WriteError::Conflict),
            Err(e) => return Err(e.into()),
        }
    } else {
        fs::rename(&temporary.0, path)?;
    }
    Ok(result)
}
