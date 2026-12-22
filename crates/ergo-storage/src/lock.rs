//! Cross-platform exclusive advisory file locking preventing incompatible concurrent opens.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use ergo_core::{ErgoError, Result};

/// Guard holding an exclusive OS lock on `data/LOCK` until dropped.
pub struct DbFileLock {
    _file: File,
    _path: PathBuf,
}

impl DbFileLock {
    /// Acquires an exclusive non-blocking lock on `<data_dir>/LOCK`.
    pub fn acquire(data_dir: &Path, read_only: bool) -> Result<Self> {
        let lock_path = data_dir.join("LOCK");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(!read_only)
            .open(&lock_path)
            .map_err(|e| {
                if read_only && e.kind() == std::io::ErrorKind::NotFound {
                    ErgoError::InvalidInput(format!(
                        "database directory '{}' does not contain LOCK file",
                        data_dir.display()
                    ))
                } else {
                    ErgoError::Io(e)
                }
            })?;

        match file.try_lock() {
            Ok(()) => Ok(Self {
                _file: file,
                _path: lock_path,
            }),
            Err(TryLockError::WouldBlock) => {
                Err(ErgoError::DatabaseLocked(data_dir.display().to_string()))
            }
            Err(TryLockError::Error(io_err)) => Err(ErgoError::Io(io_err)),
        }
    }
}
