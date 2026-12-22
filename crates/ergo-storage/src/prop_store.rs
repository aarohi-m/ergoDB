//! Slotted property pages and ref-counted chained overflow pages with deterministic deduplication.

use std::collections::{HashMap, HashSet};

use ergo_core::{ErgoError, Lsn, PageId, Result};

use crate::buffer_pool::{BufferPool, FileKind};
use crate::page::{PAGE_HEADER_SIZE, Page, PageType};

/// Encoded pointer to a blob in `properties.dat` (`0` means empty/none).
///
/// Format: `((page_id + 1) << 16) | slot_id`.
/// `slot_id == u16::MAX` marks a chained overflow blob starting at `page_id`.
/// `slot_id < u16::MAX` marks a slotted record at `(page_id, slot_id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlobRef(pub u64);

const OVERFLOW_SLOT_MARKER: u16 = u16::MAX;
const MAX_ENCODED_PAGE_ID: u64 = (1u64 << 48) - 2;

const SLOTTED_HEADER_SIZE: usize = 8; // slot_count(u16), data_end(u16), live_bytes(u16), reserved(u16)
const SLOT_ENTRY_SIZE: usize = 6; // offset(u16), len(u16), flags(u16)
const SLOT_FLAG_LIVE: u16 = 1;

const OVERFLOW_HEADER_SIZE: usize = 24; // next_page(u64), total_len(u32), chunk_len(u32), ref_count(u32), flags(u32)
const OVERFLOW_FLAG_HEAD: u32 = 1;
const OVERFLOW_FLAG_CONT: u32 = 2;
const OVERFLOW_FLAG_DEDUP: u32 = 4;

impl BlobRef {
    /// Sentinel representing no blob (empty labels or empty properties).
    pub const NONE: Self = Self(0);

    /// Returns `true` when non-empty.
    #[must_use]
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }

    /// Returns the raw `u64` value stored inside node/edge records.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Constructs a slotted-record pointer.
    pub fn slotted(page_id: PageId, slot: u16) -> Result<Self> {
        if page_id.get() > MAX_ENCODED_PAGE_ID || slot == OVERFLOW_SLOT_MARKER {
            return Err(ErgoError::CapacityExceeded(
                "slotted BlobRef encoding limit exceeded".into(),
            ));
        }
        Ok(Self(((page_id.get() + 1) << 16) | u64::from(slot)))
    }

    /// Constructs an overflow-chain pointer.
    pub fn overflow(head_page: PageId) -> Result<Self> {
        if head_page.get() > MAX_ENCODED_PAGE_ID {
            return Err(ErgoError::CapacityExceeded(
                "overflow BlobRef encoding limit exceeded".into(),
            ));
        }
        Ok(Self(
            ((head_page.get() + 1) << 16) | u64::from(OVERFLOW_SLOT_MARKER),
        ))
    }

    /// Decodes into `(page_id, Option<slot>)` where `None` indicates an overflow chain.
    pub fn decode(self) -> Result<(PageId, Option<u16>)> {
        if self.0 == 0 {
            return Err(ErgoError::Corruption(
                "attempted to decode BlobRef::NONE".into(),
            ));
        }
        let shifted = self.0 >> 16;
        if shifted == 0 {
            return Err(ErgoError::Corruption(format!(
                "invalid encoded BlobRef {:#x}",
                self.0
            )));
        }
        let page_id = PageId(shifted - 1);
        let slot = (self.0 & 0xFFFF) as u16;
        if slot == OVERFLOW_SLOT_MARKER {
            Ok((page_id, None))
        } else {
            Ok((page_id, Some(slot)))
        }
    }
}

/// Manages slotted property blobs and chained overflow blobs inside `properties.dat`.
pub struct PropertyStore {
    page_size: usize,
    max_inline_len: usize,
    dedup_threshold: usize,
    partial_slotted_pages: Vec<PageId>,
}

impl PropertyStore {
    /// Creates a new property store helper for the given page size and dedup threshold.
    #[must_use]
    pub fn new(page_size: usize, dedup_threshold: usize) -> Self {
        let max_inline_len =
            (page_size - PAGE_HEADER_SIZE - SLOTTED_HEADER_SIZE - SLOT_ENTRY_SIZE) / 2;
        Self {
            page_size,
            max_inline_len,
            dedup_threshold,
            partial_slotted_pages: Vec::new(),
        }
    }

    /// Rebuilds the in-memory hint list of `PropSlotted` pages on open.
    pub fn scan_slotted_hints(&mut self, pool: &BufferPool) -> Result<()> {
        self.partial_slotted_pages.clear();
        let count = pool.page_count(FileKind::Properties);
        for raw in 0..count {
            let pid = PageId(raw);
            let is_partial = pool.with_page(FileKind::Properties, pid, |page| {
                if page.page_type()? != PageType::PropSlotted {
                    return Ok(false);
                }
                Ok(slotted_reclaimable_bytes(page, self.page_size) > 64)
            })?;
            if is_partial {
                self.partial_slotted_pages.push(pid);
            }
        }
        Ok(())
    }

    /// Maximum bytes carried per overflow page.
    #[must_use]
    pub const fn overflow_chunk_capacity(&self) -> usize {
        self.page_size - PAGE_HEADER_SIZE - OVERFLOW_HEADER_SIZE
    }

    /// Stores `data` into `properties.dat`, using deduplicated overflow chaining when appropriate.
    pub fn put_blob(
        &mut self,
        pool: &BufferPool,
        free_head: &mut Option<PageId>,
        dedup: &mut HashMap<(u32, u32), Vec<u64>>,
        dedup_dirty: &mut bool,
        data: &[u8],
    ) -> Result<BlobRef> {
        if data.is_empty() {
            return Ok(BlobRef::NONE);
        }
        let len_u32 = u32::try_from(data.len())
            .map_err(|_| ErgoError::InvalidValue("blob exceeds u32 length limit".into()))?;
        let use_overflow = data.len() > self.max_inline_len || data.len() >= self.dedup_threshold;

        if use_overflow {
            let dedup_eligible = data.len() >= self.dedup_threshold;
            let key = (crc32fast::hash(data), len_u32);
            if dedup_eligible && let Some(candidates) = dedup.get(&key) {
                for &raw in candidates {
                    let candidate = BlobRef(raw);
                    if let Ok(existing) = self.read_blob(pool, candidate)
                        && existing == data
                    {
                        self.increment_overflow_ref(pool, candidate)?;
                        return Ok(candidate);
                    }
                }
            }
            let blob_ref = self.write_overflow_chain(pool, free_head, data, dedup_eligible)?;
            if dedup_eligible {
                dedup.entry(key).or_default().push(blob_ref.raw());
                *dedup_dirty = true;
            }
            return Ok(blob_ref);
        }

        // Try existing partial slotted pages first.
        let idx = 0;
        while idx < self.partial_slotted_pages.len() {
            let pid = self.partial_slotted_pages[idx];
            let inserted = pool.with_page_mut(FileKind::Properties, pid, Lsn(0), |page| {
                if page.page_type()? != PageType::PropSlotted {
                    return Ok(None);
                }
                Ok(slotted_insert(page, self.page_size, data))
            })?;
            if let Some(slot) = inserted {
                return BlobRef::slotted(pid, slot);
            }
            self.partial_slotted_pages.swap_remove(idx);
            if idx >= self.partial_slotted_pages.len() {
                break;
            }
        }

        // Allocate a fresh PropSlotted page.
        let pid = pool.allocate_page(FileKind::Properties, PageType::PropSlotted, free_head)?;
        let slot = pool.with_page_mut(FileKind::Properties, pid, Lsn(0), |page| {
            init_slotted_page(page, self.page_size);
            slotted_insert(page, self.page_size, data).ok_or_else(|| {
                ErgoError::CapacityExceeded("inline blob did not fit fresh page".into())
            })
        })?;
        self.partial_slotted_pages.push(pid);
        BlobRef::slotted(pid, slot)
    }

    /// Reads the exact payload bytes for `blob_ref`.
    pub fn read_blob(&self, pool: &BufferPool, blob_ref: BlobRef) -> Result<Vec<u8>> {
        if !blob_ref.is_some() {
            return Ok(Vec::new());
        }
        let (page_id, maybe_slot) = blob_ref.decode()?;
        if let Some(slot) = maybe_slot {
            pool.with_page(FileKind::Properties, page_id, |page| {
                if page.page_type()? != PageType::PropSlotted {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id,
                        reason: "expected PropSlotted page".into(),
                    });
                }
                slotted_read(page, self.page_size, slot)
            })
        } else {
            self.read_overflow_chain(pool, page_id)
        }
    }

    /// Reads the reference count of an overflow head page (`None` for slotted records).
    pub fn overflow_ref_count(&self, pool: &BufferPool, blob_ref: BlobRef) -> Result<Option<u32>> {
        if !blob_ref.is_some() {
            return Ok(None);
        }
        let (page_id, maybe_slot) = blob_ref.decode()?;
        if maybe_slot.is_some() {
            return Ok(None);
        }
        pool.with_page(FileKind::Properties, page_id, |page| {
            if page.page_type()? != PageType::Overflow {
                return Err(ErgoError::CorruptPage {
                    file: "properties.dat".into(),
                    page_id,
                    reason: "expected Overflow head page".into(),
                });
            }
            let hdr = read_overflow_header(page);
            Ok(Some(hdr.ref_count))
        })
    }

    /// Releases a reference to `blob_ref`, reclaiming space when unreferenced.
    pub fn free_blob(
        &mut self,
        pool: &BufferPool,
        free_head: &mut Option<PageId>,
        dedup: &mut HashMap<(u32, u32), Vec<u64>>,
        dedup_dirty: &mut bool,
        blob_ref: BlobRef,
    ) -> Result<()> {
        if !blob_ref.is_some() {
            return Ok(());
        }
        let (page_id, maybe_slot) = blob_ref.decode()?;
        if let Some(slot) = maybe_slot {
            pool.with_page_mut(FileKind::Properties, page_id, Lsn(0), |page| {
                if page.page_type()? != PageType::PropSlotted {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id,
                        reason: "expected PropSlotted page on free".into(),
                    });
                }
                slotted_delete(page, self.page_size, slot)
            })?;
            if !self.partial_slotted_pages.contains(&page_id) {
                self.partial_slotted_pages.push(page_id);
            }
            return Ok(());
        }

        // Overflow chain: decrement ref_count first.
        let (new_refs, is_dedup, total_len) =
            pool.with_page_mut(FileKind::Properties, page_id, Lsn(0), |page| {
                if page.page_type()? != PageType::Overflow {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id,
                        reason: "expected Overflow head page on free".into(),
                    });
                }
                let mut hdr = read_overflow_header(page);
                if hdr.flags & OVERFLOW_FLAG_HEAD == 0 {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id,
                        reason: "overflow free targeted a continuation page".into(),
                    });
                }
                if hdr.ref_count == 0 {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id,
                        reason: "overflow ref_count underflow".into(),
                    });
                }
                hdr.ref_count -= 1;
                write_overflow_header(page, hdr);
                Ok((
                    hdr.ref_count,
                    (hdr.flags & OVERFLOW_FLAG_DEDUP) != 0,
                    hdr.total_len,
                ))
            })?;

        if new_refs > 0 {
            return Ok(());
        }

        if is_dedup {
            let bytes = self.read_overflow_chain(pool, page_id)?;
            let crc = crc32fast::hash(&bytes);
            if let Some(refs) = dedup.get_mut(&(crc, total_len)) {
                if let Some(pos) = refs.iter().position(|&r| r == blob_ref.raw()) {
                    refs.swap_remove(pos);
                    *dedup_dirty = true;
                }
                if refs.is_empty() {
                    dedup.remove(&(crc, total_len));
                }
            }
        }

        // Reclaim every page in the chain with cycle protection.
        let max_pages = pool.page_count(FileKind::Properties).max(1);
        let mut current = Some(page_id);
        let mut visited = 0u64;
        while let Some(pid) = current {
            visited += 1;
            if visited > max_pages {
                return Err(ErgoError::Corruption(format!(
                    "cycle detected freeing overflow chain starting at page {page_id}"
                )));
            }
            let next = pool.with_page(FileKind::Properties, pid, |page| {
                Ok(read_overflow_header(page).next_page)
            })?;
            pool.free_page(FileKind::Properties, pid, free_head)?;
            current = next;
        }
        Ok(())
    }

    /// Validates an overflow chain's structure, lengths, and termination without mutating it.
    pub fn check_overflow_chain(
        &self,
        pool: &BufferPool,
        head_page: PageId,
    ) -> Result<(u32, usize, Vec<PageId>)> {
        let mut seen = HashSet::new();
        let mut chain = Vec::new();
        let mut current = Some(head_page);
        let mut expected_total = 0usize;
        let mut accumulated = 0usize;
        let mut ref_count = 0u32;
        let max_chunk = self.overflow_chunk_capacity();

        while let Some(pid) = current {
            if !seen.insert(pid) {
                return Err(ErgoError::Corruption(format!(
                    "cycle detected in overflow chain at page {pid}"
                )));
            }
            let (hdr, is_first) = pool.with_page(FileKind::Properties, pid, |page| {
                if page.page_type()? != PageType::Overflow {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id: pid,
                        reason: "non-Overflow page inside overflow chain".into(),
                    });
                }
                Ok((read_overflow_header(page), chain.is_empty()))
            })?;
            if hdr.chunk_len as usize > max_chunk {
                return Err(ErgoError::Corruption(format!(
                    "overflow page {pid} chunk_len {} exceeds capacity {max_chunk}",
                    hdr.chunk_len
                )));
            }
            if is_first {
                if hdr.flags & OVERFLOW_FLAG_HEAD == 0 {
                    return Err(ErgoError::Corruption(format!(
                        "overflow head page {pid} missing HEAD flag"
                    )));
                }
                expected_total = hdr.total_len as usize;
                ref_count = hdr.ref_count;
            } else if hdr.flags & OVERFLOW_FLAG_CONT == 0 {
                return Err(ErgoError::Corruption(format!(
                    "overflow continuation page {pid} missing CONT flag"
                )));
            }
            accumulated = accumulated.saturating_add(hdr.chunk_len as usize);
            chain.push(pid);
            current = hdr.next_page;
        }
        if accumulated != expected_total {
            return Err(ErgoError::Corruption(format!(
                "overflow chain at {head_page} total_len mismatch: header={expected_total}, sum={accumulated}"
            )));
        }
        Ok((ref_count, expected_total, chain))
    }

    fn increment_overflow_ref(&self, pool: &BufferPool, blob_ref: BlobRef) -> Result<()> {
        let (page_id, _) = blob_ref.decode()?;
        pool.with_page_mut(FileKind::Properties, page_id, Lsn(0), |page| {
            let mut hdr = read_overflow_header(page);
            hdr.ref_count = hdr
                .ref_count
                .checked_add(1)
                .ok_or_else(|| ErgoError::CapacityExceeded("overflow ref_count overflow".into()))?;
            write_overflow_header(page, hdr);
            Ok(())
        })
    }

    fn write_overflow_chain(
        &self,
        pool: &BufferPool,
        free_head: &mut Option<PageId>,
        data: &[u8],
        dedup_eligible: bool,
    ) -> Result<BlobRef> {
        let max_chunk = self.overflow_chunk_capacity();
        let total_len = u32::try_from(data.len())
            .map_err(|_| ErgoError::InvalidValue("blob exceeds u32 length limit".into()))?;
        let chunks: Vec<&[u8]> = data.chunks(max_chunk).collect();
        let mut pages = Vec::with_capacity(chunks.len());
        for _ in 0..chunks.len() {
            pages.push(pool.allocate_page(FileKind::Properties, PageType::Overflow, free_head)?);
        }

        for (i, chunk) in chunks.iter().enumerate() {
            let pid = pages[i];
            let next_page = pages.get(i + 1).copied();
            let flags = if i == 0 {
                OVERFLOW_FLAG_HEAD
                    | if dedup_eligible {
                        OVERFLOW_FLAG_DEDUP
                    } else {
                        0
                    }
            } else {
                OVERFLOW_FLAG_CONT
            };
            let hdr = OverflowHeader {
                next_page,
                total_len: if i == 0 { total_len } else { 0 },
                chunk_len: chunk.len() as u32,
                ref_count: if i == 0 { 1 } else { 0 },
                flags,
            };
            pool.with_page_mut(FileKind::Properties, pid, Lsn(0), |page| {
                write_overflow_header(page, hdr);
                let start = PAGE_HEADER_SIZE + OVERFLOW_HEADER_SIZE;
                page.as_bytes_mut()[start..start + chunk.len()].copy_from_slice(chunk);
                Ok(())
            })?;
        }
        BlobRef::overflow(pages[0])
    }

    fn read_overflow_chain(&self, pool: &BufferPool, head_page: PageId) -> Result<Vec<u8>> {
        let max_pages = pool.page_count(FileKind::Properties).max(1);
        let max_chunk = self.overflow_chunk_capacity();
        let mut current = Some(head_page);
        let mut out = Vec::new();
        let mut expected_total = 0usize;
        let mut visited = 0u64;

        while let Some(pid) = current {
            visited += 1;
            if visited > max_pages {
                return Err(ErgoError::Corruption(format!(
                    "cycle detected reading overflow chain at page {head_page}"
                )));
            }
            let (hdr, next_chunk) = pool.with_page(FileKind::Properties, pid, |page| {
                if page.page_type()? != PageType::Overflow {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id: pid,
                        reason: "expected Overflow page".into(),
                    });
                }
                let hdr = read_overflow_header(page);
                let chunk_len = hdr.chunk_len as usize;
                if chunk_len > max_chunk {
                    return Err(ErgoError::CorruptPage {
                        file: "properties.dat".into(),
                        page_id: pid,
                        reason: format!("chunk_len {chunk_len} exceeds page capacity {max_chunk}"),
                    });
                }
                let start = PAGE_HEADER_SIZE + OVERFLOW_HEADER_SIZE;
                Ok((hdr, page.as_bytes()[start..start + chunk_len].to_vec()))
            })?;
            if visited == 1 {
                if hdr.flags & OVERFLOW_FLAG_HEAD == 0 {
                    return Err(ErgoError::Corruption(format!(
                        "overflow head page {pid} missing HEAD flag"
                    )));
                }
                expected_total = hdr.total_len as usize;
                if expected_total > ergo_core::MAX_ENCODED_VALUE_BYTES.saturating_mul(4) {
                    return Err(ErgoError::Corruption(format!(
                        "overflow total_len {expected_total} exceeds sanity limit"
                    )));
                }
                out.reserve(expected_total);
            }
            out.extend_from_slice(&next_chunk);
            if out.len() > expected_total {
                return Err(ErgoError::Corruption(format!(
                    "overflow chain at {head_page} exceeded declared length {expected_total}"
                )));
            }
            current = hdr.next_page;
        }
        if out.len() != expected_total {
            return Err(ErgoError::Corruption(format!(
                "overflow chain at {head_page} truncated: expected {expected_total} bytes, got {}",
                out.len()
            )));
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Copy)]
struct OverflowHeader {
    next_page: Option<PageId>,
    total_len: u32,
    chunk_len: u32,
    ref_count: u32,
    flags: u32,
}

fn read_overflow_header(page: &Page) -> OverflowHeader {
    let b = &page.as_bytes()[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + OVERFLOW_HEADER_SIZE];
    let mut next_buf = [0u8; 8];
    next_buf.copy_from_slice(&b[0..8]);
    let next_page = PageId::from_raw(u64::from_le_bytes(next_buf));
    let total_len = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
    let chunk_len = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    let ref_count = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
    let flags = u32::from_le_bytes([b[20], b[21], b[22], b[23]]);
    OverflowHeader {
        next_page,
        total_len,
        chunk_len,
        ref_count,
        flags,
    }
}

fn write_overflow_header(page: &mut Page, hdr: OverflowHeader) {
    let b = &mut page.as_bytes_mut()[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + OVERFLOW_HEADER_SIZE];
    b[0..8].copy_from_slice(&PageId::to_raw(hdr.next_page).to_le_bytes());
    b[8..12].copy_from_slice(&hdr.total_len.to_le_bytes());
    b[12..16].copy_from_slice(&hdr.chunk_len.to_le_bytes());
    b[16..20].copy_from_slice(&hdr.ref_count.to_le_bytes());
    b[20..24].copy_from_slice(&hdr.flags.to_le_bytes());
}

fn init_slotted_page(page: &mut Page, page_size: usize) {
    let b = page.as_bytes_mut();
    b[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 2].copy_from_slice(&0u16.to_le_bytes());
    b[PAGE_HEADER_SIZE + 2..PAGE_HEADER_SIZE + 4]
        .copy_from_slice(&(page_size as u16).to_le_bytes());
    b[PAGE_HEADER_SIZE + 4..PAGE_HEADER_SIZE + 6].copy_from_slice(&0u16.to_le_bytes());
    b[PAGE_HEADER_SIZE + 6..PAGE_HEADER_SIZE + 8].copy_from_slice(&0u16.to_le_bytes());
}

fn slotted_header(page: &Page) -> (u16, u16, u16) {
    let b = page.as_bytes();
    let slot_count = u16::from_le_bytes([b[PAGE_HEADER_SIZE], b[PAGE_HEADER_SIZE + 1]]);
    let data_end = u16::from_le_bytes([b[PAGE_HEADER_SIZE + 2], b[PAGE_HEADER_SIZE + 3]]);
    let live_bytes = u16::from_le_bytes([b[PAGE_HEADER_SIZE + 4], b[PAGE_HEADER_SIZE + 5]]);
    (slot_count, data_end, live_bytes)
}

fn set_slotted_header(page: &mut Page, slot_count: u16, data_end: u16, live_bytes: u16) {
    let b = page.as_bytes_mut();
    b[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 2].copy_from_slice(&slot_count.to_le_bytes());
    b[PAGE_HEADER_SIZE + 2..PAGE_HEADER_SIZE + 4].copy_from_slice(&data_end.to_le_bytes());
    b[PAGE_HEADER_SIZE + 4..PAGE_HEADER_SIZE + 6].copy_from_slice(&live_bytes.to_le_bytes());
}

fn slotted_reclaimable_bytes(page: &Page, page_size: usize) -> usize {
    let (slot_count, _data_end, live_bytes) = slotted_header(page);
    let dir_end = PAGE_HEADER_SIZE + SLOTTED_HEADER_SIZE + (slot_count as usize) * SLOT_ENTRY_SIZE;
    page_size
        .saturating_sub(dir_end)
        .saturating_sub(live_bytes as usize)
}

fn slot_entry_offset(slot: u16) -> usize {
    PAGE_HEADER_SIZE + SLOTTED_HEADER_SIZE + (slot as usize) * SLOT_ENTRY_SIZE
}

fn read_slot_entry(page: &Page, slot: u16) -> (u16, u16, u16) {
    let off = slot_entry_offset(slot);
    let b = page.as_bytes();
    let data_off = u16::from_le_bytes([b[off], b[off + 1]]);
    let len = u16::from_le_bytes([b[off + 2], b[off + 3]]);
    let flags = u16::from_le_bytes([b[off + 4], b[off + 5]]);
    (data_off, len, flags)
}

fn write_slot_entry(page: &mut Page, slot: u16, data_off: u16, len: u16, flags: u16) {
    let off = slot_entry_offset(slot);
    let b = page.as_bytes_mut();
    b[off..off + 2].copy_from_slice(&data_off.to_le_bytes());
    b[off + 2..off + 4].copy_from_slice(&len.to_le_bytes());
    b[off + 4..off + 6].copy_from_slice(&flags.to_le_bytes());
}

fn compact_slotted_in_place(page: &mut Page, page_size: usize) {
    let (slot_count, _, _) = slotted_header(page);
    let mut live_records: Vec<(u16, Vec<u8>)> = Vec::new();
    for slot in 0..slot_count {
        let (off, len, flags) = read_slot_entry(page, slot);
        if flags & SLOT_FLAG_LIVE != 0 {
            let start = off as usize;
            let end = start + len as usize;
            live_records.push((slot, page.as_bytes()[start..end].to_vec()));
        }
    }
    let mut write_end = page_size;
    let mut live_total = 0u16;
    for (slot, bytes) in live_records {
        write_end -= bytes.len();
        page.as_bytes_mut()[write_end..write_end + bytes.len()].copy_from_slice(&bytes);
        write_slot_entry(
            page,
            slot,
            write_end as u16,
            bytes.len() as u16,
            SLOT_FLAG_LIVE,
        );
        live_total = live_total.saturating_add(bytes.len() as u16);
    }
    set_slotted_header(page, slot_count, write_end as u16, live_total);
}

fn slotted_insert(page: &mut Page, page_size: usize, data: &[u8]) -> Option<u16> {
    let (mut slot_count, mut data_end, mut live_bytes) = slotted_header(page);
    let needed = data.len();

    // Reuse a deleted slot entry when available.
    let mut reusable_slot = None;
    for s in 0..slot_count {
        let (_, _, flags) = read_slot_entry(page, s);
        if flags & SLOT_FLAG_LIVE == 0 {
            reusable_slot = Some(s);
            break;
        }
    }

    let extra_dir = if reusable_slot.is_some() {
        0
    } else {
        SLOT_ENTRY_SIZE
    };
    let dir_end = PAGE_HEADER_SIZE + SLOTTED_HEADER_SIZE + (slot_count as usize) * SLOT_ENTRY_SIZE;
    let contiguous_free = (data_end as usize).saturating_sub(dir_end);

    if contiguous_free < needed + extra_dir {
        let total_free = page_size
            .saturating_sub(dir_end + extra_dir)
            .saturating_sub(live_bytes as usize);
        if total_free < needed {
            return None;
        }
        compact_slotted_in_place(page, page_size);
        let refreshed = slotted_header(page);
        slot_count = refreshed.0;
        data_end = refreshed.1;
        live_bytes = refreshed.2;
    }

    let slot = match reusable_slot {
        Some(s) => s,
        None => {
            if slot_count >= OVERFLOW_SLOT_MARKER - 1 {
                return None;
            }
            let s = slot_count;
            slot_count += 1;
            s
        }
    };

    let new_data_end = (data_end as usize).checked_sub(needed)?;
    let new_dir_end =
        PAGE_HEADER_SIZE + SLOTTED_HEADER_SIZE + (slot_count as usize) * SLOT_ENTRY_SIZE;
    if new_data_end < new_dir_end {
        return None;
    }
    page.as_bytes_mut()[new_data_end..new_data_end + needed].copy_from_slice(data);
    write_slot_entry(
        page,
        slot,
        new_data_end as u16,
        needed as u16,
        SLOT_FLAG_LIVE,
    );
    set_slotted_header(
        page,
        slot_count,
        new_data_end as u16,
        live_bytes.saturating_add(needed as u16),
    );
    Some(slot)
}

fn slotted_read(page: &Page, page_size: usize, slot: u16) -> Result<Vec<u8>> {
    let (slot_count, _, _) = slotted_header(page);
    if slot >= slot_count {
        return Err(ErgoError::Corruption(format!(
            "slotted slot {slot} out of range (slot_count={slot_count})"
        )));
    }
    let (off, len, flags) = read_slot_entry(page, slot);
    if flags & SLOT_FLAG_LIVE == 0 {
        return Err(ErgoError::Corruption(format!(
            "slotted slot {slot} points to deleted record"
        )));
    }
    let start = off as usize;
    let end = start + len as usize;
    if start < PAGE_HEADER_SIZE + SLOTTED_HEADER_SIZE || end > page_size {
        return Err(ErgoError::Corruption(format!(
            "slotted slot {slot} bounds [{start}..{end}] outside page ({page_size})"
        )));
    }
    Ok(page.as_bytes()[start..end].to_vec())
}

fn slotted_delete(page: &mut Page, _page_size: usize, slot: u16) -> Result<()> {
    let (slot_count, data_end, live_bytes) = slotted_header(page);
    if slot >= slot_count {
        return Err(ErgoError::Corruption(format!(
            "slotted delete slot {slot} out of range (slot_count={slot_count})"
        )));
    }
    let (_, len, flags) = read_slot_entry(page, slot);
    if flags & SLOT_FLAG_LIVE == 0 {
        return Err(ErgoError::Corruption(format!(
            "double delete on slotted slot {slot}"
        )));
    }
    write_slot_entry(page, slot, 0, 0, 0);
    set_slotted_header(page, slot_count, data_end, live_bytes.saturating_sub(len));
    Ok(())
}
