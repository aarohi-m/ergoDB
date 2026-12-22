//! Versioned binary page layout with 32-byte headers and CRC32 checksums.

use ergo_core::{ErgoError, Lsn, PageId, Result};

/// Fixed page magic bytes (`"ERGP"`).
pub const PAGE_MAGIC: [u8; 4] = *b"ERGP";

/// Current binary page format version.
pub const PAGE_FORMAT_VERSION: u16 = 1;

/// Fixed size of every page header in bytes.
pub const PAGE_HEADER_SIZE: usize = 32;

/// Logical page type stored in byte range `[6..8]` of a page header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum PageType {
    /// Unallocated page linked into a file's free-page list.
    Free = 0,
    /// Fixed-slot node record page (`nodes.dat`).
    Node = 1,
    /// Fixed-slot edge record page (`edges.dat`).
    Edge = 2,
    /// Slotted property blob page (`properties.dat`).
    PropSlotted = 3,
    /// Chained overflow property blob page (`properties.dat`).
    Overflow = 4,
    /// B+Tree internal node page (Phase 4).
    BTreeInternal = 5,
    /// B+Tree leaf node page (Phase 4).
    BTreeLeaf = 6,
    /// Metadata page.
    Meta = 7,
    /// Free-space map page.
    Fsm = 8,
}

impl PageType {
    /// Decodes a raw `u16` page type tag.
    pub fn from_u16(raw: u16) -> Result<Self> {
        match raw {
            0 => Ok(Self::Free),
            1 => Ok(Self::Node),
            2 => Ok(Self::Edge),
            3 => Ok(Self::PropSlotted),
            4 => Ok(Self::Overflow),
            5 => Ok(Self::BTreeInternal),
            6 => Ok(Self::BTreeLeaf),
            7 => Ok(Self::Meta),
            8 => Ok(Self::Fsm),
            other => Err(ErgoError::Corruption(format!(
                "unknown page type tag: {other}"
            ))),
        }
    }
}

/// Parsed page header metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageHeader {
    /// Format version (`PAGE_FORMAT_VERSION`).
    pub format_version: u16,
    /// Logical page type.
    pub page_type: PageType,
    /// Reserved page-level flags.
    pub flags: u32,
    /// Logical zero-based page ID within its storage file.
    pub page_id: PageId,
    /// WAL LSN of the last mutation applied to this page.
    pub page_lsn: Lsn,
    /// CRC32 checksum covering `[0..28]` and `[32..page_size]`.
    pub crc32: u32,
}

/// In-memory buffer holding a single fixed-size storage page.
#[derive(Debug, Clone)]
pub struct Page {
    data: Vec<u8>,
}

impl Page {
    /// Allocates a freshly zeroed page initialized with a valid header.
    #[must_use]
    pub fn new(page_size: usize, page_id: PageId, page_type: PageType) -> Self {
        let mut page = Self {
            data: vec![0u8; page_size],
        };
        page.set_header(page_type, 0, page_id, Lsn(0));
        page.update_checksum();
        page
    }

    /// Wraps raw bytes read from disk without verifying yet.
    #[must_use]
    pub fn from_bytes(data: Vec<u8>) -> Self {
        Self { data }
    }

    /// Returns the page size in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Returns `true` if the backing buffer is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Returns an immutable slice of the entire page including header.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Returns a mutable slice of the entire page including header.
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Returns an immutable slice of the payload after the 32-byte header.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.data[PAGE_HEADER_SIZE..]
    }

    /// Returns a mutable slice of the payload after the 32-byte header.
    pub fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.data[PAGE_HEADER_SIZE..]
    }

    /// Writes header fields (call [`Self::update_checksum`] before flushing to disk).
    pub fn set_header(&mut self, page_type: PageType, flags: u32, page_id: PageId, page_lsn: Lsn) {
        self.data[0..4].copy_from_slice(&PAGE_MAGIC);
        self.data[4..6].copy_from_slice(&PAGE_FORMAT_VERSION.to_le_bytes());
        self.data[6..8].copy_from_slice(&(page_type as u16).to_le_bytes());
        self.data[8..12].copy_from_slice(&flags.to_le_bytes());
        self.data[12..20].copy_from_slice(&page_id.get().to_le_bytes());
        self.data[20..28].copy_from_slice(&page_lsn.get().to_le_bytes());
    }

    /// Updates only the `page_type` field in the header.
    pub fn set_page_type(&mut self, page_type: PageType) {
        self.data[6..8].copy_from_slice(&(page_type as u16).to_le_bytes());
    }

    /// Updates only the `page_lsn` field in the header.
    pub fn set_page_lsn(&mut self, lsn: Lsn) {
        self.data[20..28].copy_from_slice(&lsn.get().to_le_bytes());
    }

    /// Reads the `page_type` field without recomputing CRC32 (for already-verified resident pages).
    pub fn page_type(&self) -> Result<PageType> {
        let raw = u16::from_le_bytes([self.data[6], self.data[7]]);
        PageType::from_u16(raw)
    }

    /// Reads the `page_id` field without recomputing CRC32.
    #[must_use]
    pub fn page_id(&self) -> PageId {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(&self.data[12..20]);
        PageId(u64::from_le_bytes(buf))
    }

    /// Reads the `page_lsn` field without recomputing CRC32.
    #[must_use]
    pub fn page_lsn(&self) -> Lsn {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(&self.data[20..28]);
        Lsn(u64::from_le_bytes(buf))
    }

    /// Computes CRC32 over header `[0..28]` and payload `[32..page_size]`.
    #[must_use]
    pub fn compute_checksum(&self) -> u32 {
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&self.data[0..28]);
        hasher.update(&self.data[PAGE_HEADER_SIZE..]);
        hasher.finalize()
    }

    /// Recomputes and writes the CRC32 field at `[28..32]`.
    pub fn update_checksum(&mut self) {
        let crc = self.compute_checksum();
        self.data[28..32].copy_from_slice(&crc.to_le_bytes());
    }

    /// Strictly verifies magic, format version, expected page ID, and CRC32 checksum.
    pub fn verify(&self, file_name: &str, expected_page_id: PageId) -> Result<PageHeader> {
        if self.data.len() < PAGE_HEADER_SIZE {
            return Err(ErgoError::CorruptPage {
                file: file_name.to_owned(),
                page_id: expected_page_id,
                reason: format!("page buffer too small ({} bytes)", self.data.len()),
            });
        }
        if self.data[0..4] != PAGE_MAGIC {
            return Err(ErgoError::CorruptPage {
                file: file_name.to_owned(),
                page_id: expected_page_id,
                reason: "invalid page magic bytes".into(),
            });
        }
        let version = u16::from_le_bytes([self.data[4], self.data[5]]);
        if version != PAGE_FORMAT_VERSION {
            return Err(ErgoError::FormatVersionMismatch {
                artifact: format!("page in {file_name}"),
                found: version,
                supported: PAGE_FORMAT_VERSION,
            });
        }
        let raw_type = u16::from_le_bytes([self.data[6], self.data[7]]);
        let page_type = PageType::from_u16(raw_type).map_err(|e| ErgoError::CorruptPage {
            file: file_name.to_owned(),
            page_id: expected_page_id,
            reason: e.to_string(),
        })?;
        let flags = u32::from_le_bytes([self.data[8], self.data[9], self.data[10], self.data[11]]);
        let mut id_buf = [0u8; 8];
        id_buf.copy_from_slice(&self.data[12..20]);
        let page_id = PageId(u64::from_le_bytes(id_buf));
        if page_id != expected_page_id {
            return Err(ErgoError::CorruptPage {
                file: file_name.to_owned(),
                page_id: expected_page_id,
                reason: format!("header page_id mismatch: found {page_id}"),
            });
        }
        let mut lsn_buf = [0u8; 8];
        lsn_buf.copy_from_slice(&self.data[20..28]);
        let page_lsn = Lsn(u64::from_le_bytes(lsn_buf));
        let stored_crc =
            u32::from_le_bytes([self.data[28], self.data[29], self.data[30], self.data[31]]);
        let computed_crc = self.compute_checksum();
        if stored_crc != computed_crc {
            return Err(ErgoError::CorruptPage {
                file: file_name.to_owned(),
                page_id: expected_page_id,
                reason: format!(
                    "CRC32 mismatch (stored={stored_crc:#010x}, computed={computed_crc:#010x})"
                ),
            });
        }
        Ok(PageHeader {
            format_version: version,
            page_type,
            flags,
            page_id,
            page_lsn,
            crc32: stored_crc,
        })
    }

    /// Reads the next free-page ID stored at payload offset `[32..40]` of a `PageType::Free` page.
    #[must_use]
    pub fn free_next(&self) -> Option<PageId> {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(&self.data[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 8]);
        PageId::from_raw(u64::from_le_bytes(buf))
    }

    /// Stores the next free-page link at payload offset `[32..40]`.
    pub fn set_free_next(&mut self, next: Option<PageId>) {
        let raw = PageId::to_raw(next);
        self.data[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 8].copy_from_slice(&raw.to_le_bytes());
    }
}
