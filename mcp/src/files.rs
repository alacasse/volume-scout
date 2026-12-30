//! Never recurse into a capture directory. Pin known entries with open
//! descriptors so even immediate inode reuse cannot pass an identity check.
use crate::{FAILED, Result};
use rustix::fs::{AtFlags, Mode, OFlags, openat, unlinkat};
use std::{
    fs::{self, DirBuilder, File, Metadata},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

const OUTPUT: &str = "capture.jsonl";
const STOP: &str = "stop";

pub fn token() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| FAILED)?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

fn owned(meta: &Metadata, mode: u32) -> bool {
    meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o777 & !mode == 0
}

pub fn private_dir(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && owned(&m, 0o700))
}

fn same(file: &File, path: &Path) -> bool {
    file.metadata()
        .and_then(|a| {
            path.symlink_metadata()
                .map(|b| a.dev() == b.dev() && a.ino() == b.ino())
        })
        .unwrap_or(false)
}

struct Entry {
    file: File,
    stamp: (i64, i64),
}

impl Entry {
    fn new(file: File) -> Result<Self> {
        let meta = file.metadata().map_err(|_| FAILED)?;
        if !meta.is_file() || !owned(&meta, 0o600) || meta.nlink() != 1 {
            return Err(FAILED);
        }
        Ok(Self {
            file,
            stamp: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        same(&self.file, path)
            && self
                .file
                .metadata()
                .is_ok_and(|m| m.nlink() == 1 && self.stamp == (m.ctime(), m.ctime_nsec()))
    }
}

pub struct Files {
    path: PathBuf,
    dir: File,
    output: Option<Entry>,
    stop: Option<Entry>,
}

impl Files {
    pub fn create(root: &Path) -> Result<Self> {
        if !private_dir(root) {
            return Err(FAILED);
        }
        let path = root.join(format!("scout-{}", token()?));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| FAILED)?;
        let dir = File::open(&path).map_err(|_| FAILED)?;
        Ok(Self {
            path,
            dir,
            output: None,
            stop: None,
        })
    }

    pub fn output(&self) -> PathBuf {
        self.path.join(OUTPUT)
    }
    pub fn marker(&self) -> PathBuf {
        self.path.join(STOP)
    }

    fn intact(&self) -> bool {
        same(&self.dir, &self.path) && private_dir(&self.path)
    }

    pub fn stop(&mut self) -> Result<()> {
        if !self.intact() {
            return Err(FAILED);
        }
        let fd = openat(
            &self.dir,
            STOP,
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| FAILED)?;
        self.stop = Some(Entry::new(fd.into())?);
        Ok(())
    }

    pub fn remember_output(&mut self, limit: u64) -> Result<()> {
        if !self.intact() {
            return Err(FAILED);
        }
        let fd = openat(
            &self.dir,
            OUTPUT,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| FAILED)?;
        let entry = Entry::new(fd.into())?;
        let size = entry.file.metadata().map_err(|_| FAILED)?.len();
        self.output = Some(entry);
        if !(1..=limit).contains(&size) {
            return Err(FAILED);
        }
        Ok(())
    }

    pub fn readable(&self) -> bool {
        self.intact()
            && self
                .output
                .as_ref()
                .is_some_and(|entry| entry.matches(&self.output()))
    }

    pub fn cleanup(self) -> Result<()> {
        if self.intact() {
            let mut verified = true;
            for (name, known) in [(STOP, self.stop), (OUTPUT, self.output)] {
                if let Some(entry) = known {
                    verified &= entry.matches(&self.path.join(name))
                        && unlinkat(&self.dir, name, AtFlags::empty()).is_ok();
                }
            }
            // An empty directory alone cannot prove a moved file was deleted.
            if same(&self.dir, &self.path) && fs::remove_dir(&self.path).is_ok() && verified {
                return Ok(());
            }
        }
        eprintln!("cleanup_incomplete");
        Err("cleanup_incomplete")
    }
}
