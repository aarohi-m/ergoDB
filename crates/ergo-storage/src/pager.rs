//! Single-file page reader/writer with size checks and checksum verification.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use ergo_core::{ErgoError, PageId, Result};

use crate::page::Page;

/// Low-level fixed-size page manager over a single binary file.
pub struct Pager {
    file_name: String,
    path: PathBuf,
    file: File,
    page_size: usize,
    page_count: u64,
    read_only: bool,
}

impl Pager {
    /// Opens or creates a paged storage file, validating exact page-size alignment.
    pub fn open(path: &Path, page_size: usize, create: bool, read_only: bool) -> Result<Self> {
        let file = if read_only {
            OpenOptions::new().read(true).open(path)?
        } else {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(create)
                .open(path)?
        };
        let file_len = file.metadata()?.len();
        let ps = page_size as u64;
        if file_len % ps != 0 {
            return Err(ErgoError::Corruption(format!(
                "file '{}' length {file_len} is not a multiple of page_size {page_size}",
                path.display()
            )));
        }
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Ok(Self {
            file_name,
            path: path.to_path_buf(),
            file,
            page_size,
            page_count: file_len / ps,
            read_only,
        })
    }

    /// Logical display name of this file (e.g. `nodes.dat`).
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Filesystem path backing this pager.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Configured page size in bytes.
    #[must_use]
    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    /// Current number of allocated pages on disk.
    #[must_use]
    pub const fn page_count(&self) -> u64 {
        self.page_count
    }

    /// Current file size in bytes.
    #[must_use]
    pub const fn byte_len(&self) -> u64 {
        self.page_count.saturating_mul(self.page_size as u64)
    }

    /// Reads and checksum-verifies `page_id` from disk.
    pub fn read_page(&mut self, page_id: PageId) -> Result<Page> {
        if page_id.get() >= self.page_count {
            return Err(ErgoError::CorruptPage {
                file: self.file_name.clone(),
                page_id,
                reason: format!("page_id out of range (file has {} pages)", self.page_count),
            });
        }
        let offset = page_id
            .get()
            .checked_mul(self.page_size as u64)
            .ok_or_else(|| ErgoError::Corruption("page byte offset overflow".into()))?;
        self.file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; self.page_size];
        self.file.read_exact(&mut buf)?;
        let page = Page::from_bytes(buf);
        page.verify(&self.file_name, page_id)?;
        Ok(page)
    }

    /// Recomputes checksum and writes `page` at its `page_id` offset.
    pub fn write_page(&mut self, page: &mut Page) -> Result<()> {
        if self.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if page.len() != self.page_size {
            return Err(ErgoError::InvalidInput(format!(
                "page buffer size {} does not match pager page_size {}",
                page.len(),
                self.page_size
            )));
        }
        let page_id = page.page_id();
        if !page_id.is_valid() {
            return Err(ErgoError::InvalidInput("cannot write PageId::NONE".into()));
        }
        page.update_checksum();
        let offset = page_id
            .get()
            .checked_mul(self.page_size as u64)
            .ok_or_else(|| ErgoError::Corruption("page byte offset overflow".into()))?;
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(page.as_bytes())?;
        if page_id.get() >= self.page_count {
            self.page_count = page_id.get() + 1;
        }
        Ok(())
    }

    /// Flushes OS buffers for this file.
    pub fn flush(&mut self) -> Result<()> {
        if !self.read_only {
            self.file.flush()?;
        }
        Ok(())
    }

    /// Flushes and calls `sync_all()` (`FlushFileBuffers` / `fsync`) on this file.
    pub fn sync_all(&mut self) -> Result<()> {
        if !self.read_only {
            self.file.flush()?;
            self.file.sync_all()?;
        }
        Ok(())
    }
}
