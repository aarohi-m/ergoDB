//! Compaction of `properties.dat` reclaiming dead slotted records and unreferenced overflow chains
//! without altering any node or edge identifiers.

use std::collections::HashMap;
use std::path::Path;

use ergo_core::{CompactionReport, ErgoError, PageId, Result};

use crate::buffer_pool::{BufferPool, FileKind};
use crate::catalog_store::CatalogStore;
use crate::edge_store::{EDGE_RECORD_SIZE, RawEdgeSlot, edges_per_page, write_edge_slot};
use crate::manifest::Manifest;
use crate::node_store::{
    NODE_RECORD_SIZE, RawNodeSlot, SlotState, nodes_per_page, write_node_slot,
};
use crate::page::{PAGE_HEADER_SIZE, PageType};
use crate::pager::Pager;
use crate::prop_store::{BlobRef, PropertyStore};

/// Rewrites all live blobs into a fresh `properties.dat.compact` file, updates node/edge
/// blob pointers, closes the old handle, swaps atomically, and updates `manifest` + `catalog`.
pub(crate) fn compact_properties(
    data_dir: &Path,
    pool: &BufferPool,
    manifest: &mut Manifest,
    catalog: &mut CatalogStore,
    prop_store: &mut PropertyStore,
    dedup_threshold: usize,
) -> Result<CompactionReport> {
    let page_size = pool.page_size();
    let bytes_before = pool.total_disk_bytes();
    let pages_before = pool.page_count(FileKind::Properties);

    let tmp_path = data_dir.join("properties.dat.compact");
    let final_path = data_dir.join("properties.dat");
    if tmp_path.exists() {
        std::fs::remove_file(&tmp_path)?;
    }

    // Build a temporary fresh buffer pool over `properties.dat.compact` using dummy read-only pagers
    // for nodes/edges? Simpler: open a standalone Pager and write via a tiny single-purpose BufferPool
    // backed by `tmp_path`? Actually, reuse BufferPool with `tmp_path`? Wait: create a dedicated temp dir
    // file? No, open nodes/edges separately? Even cleaner: create `new_prop_pool` only for writing
    // `properties.dat.compact` with two tiny unused temp files? No — better avoid temp files entirely:
    // keep nodes & edges in `pool` (read pointers & update them cleanly), and create a dedicated
    // temp `prop_pager` with its own small cache! Wait: `BufferPool::new` takes 3 Pagers. Let's open
    // `tmp_path` inside `tmp_nodes.dat`/`tmp_edges.dat`? No, that creates junk. Instead, write a
    // clean helper `compact_with_new_pager` or open `properties.dat.compact` with `Pager` + `HashMap`?
    // Wait: let's simply allocate a fresh `compact_buf_pool` backed by a `tempfile`-free directory
    // OR even cleaner: `Pager::open` for `tmp_path`, `nodes_ro`, `edges_ro`? No, nodes/edges already open!
    // Writing a small `CompactPropWriter` using `Pager` + `PropertyStore` takes ~30 lines and creates
    // ZERO extra files on disk!
    let mut new_pager = Pager::open(&tmp_path, page_size, true, false)?;
    let mut new_dedup: HashMap<(u32, u32), Vec<u64>> = HashMap::new();
    let mut new_free_head: Option<PageId> = None;
    let mut blobs_rewritten = 0u64;

    // Collect live node & edge updates (preserving exact IDs).
    let n_per_page = nodes_per_page(page_size);
    let mut node_updates: Vec<RawNodeSlot> = Vec::new();
    let mut new_prop_pool = TempPropPool::new(new_pager, page_size);
    let mut new_prop_store = PropertyStore::new(page_size, dedup_threshold);
    let mut dedup_dirty = false;

    for raw_pid in 0..pool.page_count(FileKind::Nodes) {
        let pid = PageId(raw_pid);
        let slots = pool.with_page(FileKind::Nodes, pid, |page| {
            if page.page_type()? != PageType::Node {
                return Ok(Vec::new());
            }
            let mut v = Vec::new();
            for s in 0..n_per_page {
                let off = PAGE_HEADER_SIZE + s * NODE_RECORD_SIZE;
                if let Some(slot) =
                    RawNodeSlot::decode(&page.as_bytes()[off..off + NODE_RECORD_SIZE])?
                    && slot.state == SlotState::Live
                {
                    v.push(slot);
                }
            }
            Ok(v)
        })?;
        for mut slot in slots {
            let mut changed = false;
            if slot.labels_ptr.is_some() {
                let data = prop_store.read_blob(pool, slot.labels_ptr)?;
                slot.labels_ptr = new_prop_store.put_bytes_into_pager(
                    &mut new_prop_pool,
                    &mut new_free_head,
                    &mut new_dedup,
                    &mut dedup_dirty,
                    &data,
                    dedup_threshold,
                )?;
                blobs_rewritten += 1;
                changed = true;
            }
            if slot.props_ptr.is_some() {
                let data = prop_store.read_blob(pool, slot.props_ptr)?;
                slot.props_ptr = new_prop_store.put_bytes_into_pager(
                    &mut new_prop_pool,
                    &mut new_free_head,
                    &mut new_dedup,
                    &mut dedup_dirty,
                    &data,
                    dedup_threshold,
                )?;
                blobs_rewritten += 1;
                changed = true;
            }
            if changed {
                node_updates.push(slot);
            }
        }
    }

    let e_per_page = edges_per_page(page_size);
    let mut edge_updates: Vec<RawEdgeSlot> = Vec::new();
    for raw_pid in 0..pool.page_count(FileKind::Edges) {
        let pid = PageId(raw_pid);
        let slots = pool.with_page(FileKind::Edges, pid, |page| {
            if page.page_type()? != PageType::Edge {
                return Ok(Vec::new());
            }
            let mut v = Vec::new();
            for s in 0..e_per_page {
                let off = PAGE_HEADER_SIZE + s * EDGE_RECORD_SIZE;
                if let Some(slot) =
                    RawEdgeSlot::decode(&page.as_bytes()[off..off + EDGE_RECORD_SIZE])?
                    && slot.state == SlotState::Live
                {
                    v.push(slot);
                }
            }
            Ok(v)
        })?;
        for mut slot in slots {
            if slot.props_ptr.is_some() {
                let data = prop_store.read_blob(pool, slot.props_ptr)?;
                slot.props_ptr = new_prop_store.put_bytes_into_pager(
                    &mut new_prop_pool,
                    &mut new_free_head,
                    &mut new_dedup,
                    &mut dedup_dirty,
                    &data,
                    dedup_threshold,
                )?;
                blobs_rewritten += 1;
                edge_updates.push(slot);
            }
        }
    }

    // Flush & sync compacted properties file and close handle before swapping on Windows NTFS.
    new_pager = new_prop_pool.into_synced_pager()?;
    let pages_after = new_pager.page_count();
    drop(new_pager);

    // Swap `properties.dat.compact` -> `properties.dat` safely after dropping old handle.
    pool.replace_pager(FileKind::Properties, |_old| {
        std::fs::rename(&tmp_path, &final_path)?;
        Pager::open(&final_path, page_size, false, false)
    })?;

    // Now update all live node & edge pointers to reference the compacted file.
    for slot in &node_updates {
        write_node_slot(pool, &mut manifest.node_free_head, slot)?;
    }
    for slot in &edge_updates {
        write_edge_slot(pool, &mut manifest.edge_free_head, slot)?;
    }

    manifest.prop_free_head = new_free_head;
    manifest.prop_page_count = pages_after;
    catalog.dedup = new_dedup;
    catalog.mark_dirty();
    *prop_store = new_prop_store;
    prop_store.scan_slotted_hints(pool)?;

    let bytes_after = pool.total_disk_bytes();
    let pages_reclaimed = pages_before.saturating_sub(pages_after);

    Ok(CompactionReport {
        bytes_before,
        bytes_after,
        blobs_rewritten,
        pages_reclaimed,
    })
}

/// Minimal cached wrapper around a single `Pager` used strictly during property compaction.
struct TempPropPool {
    pager: Pager,
    page_size: usize,
    pages: HashMap<PageId, crate::page::Page>,
    next_page_id: u64,
}

impl TempPropPool {
    fn new(pager: Pager, page_size: usize) -> Self {
        let next_page_id = pager.page_count();
        Self {
            pager,
            page_size,
            pages: HashMap::new(),
            next_page_id,
        }
    }

    fn alloc(&mut self, page_type: PageType) -> PageId {
        let pid = PageId(self.next_page_id);
        self.next_page_id += 1;
        let page = crate::page::Page::new(self.page_size, pid, page_type);
        self.pages.insert(pid, page);
        pid
    }

    fn get_mut(&mut self, pid: PageId) -> Result<&mut crate::page::Page> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.pages.entry(pid) {
            let page = self.pager.read_page(pid)?;
            e.insert(page);
        }
        self.pages
            .get_mut(&pid)
            .ok_or_else(|| ErgoError::Corruption("missing temp compaction page".into()))
    }

    fn read(&mut self, pid: PageId) -> Result<&crate::page::Page> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.pages.entry(pid) {
            let page = self.pager.read_page(pid)?;
            e.insert(page);
        }
        self.pages
            .get(&pid)
            .ok_or_else(|| ErgoError::Corruption("missing temp compaction page".into()))
    }

    fn into_synced_pager(mut self) -> Result<Pager> {
        let mut ids: Vec<PageId> = self.pages.keys().copied().collect();
        ids.sort_unstable();
        for pid in ids {
            if let Some(mut page) = self.pages.remove(&pid) {
                self.pager.write_page(&mut page)?;
            }
        }
        self.pager.sync_all()?;
        Ok(self.pager)
    }
}

impl PropertyStore {
    /// Writes a blob directly into a standalone [`TempPropPool`] during compaction.
    fn put_bytes_into_pager(
        &mut self,
        tmp: &mut TempPropPool,
        _free_head: &mut Option<PageId>,
        dedup: &mut HashMap<(u32, u32), Vec<u64>>,
        dedup_dirty: &mut bool,
        data: &[u8],
        dedup_threshold: usize,
    ) -> Result<BlobRef> {
        if data.is_empty() {
            return Ok(BlobRef::NONE);
        }
        let _ = self;
        compact_write_blob(tmp, dedup, dedup_dirty, data, dedup_threshold)
    }
}

fn compact_write_blob(
    tmp: &mut TempPropPool,
    dedup: &mut HashMap<(u32, u32), Vec<u64>>,
    dedup_dirty: &mut bool,
    data: &[u8],
    dedup_threshold: usize,
) -> Result<BlobRef> {
    let page_size = tmp.page_size;
    let max_inline = (page_size - PAGE_HEADER_SIZE - 8 - 6) / 2;
    let use_overflow = data.len() > max_inline || data.len() >= dedup_threshold;
    if use_overflow {
        let len_u32 = u32::try_from(data.len())
            .map_err(|_| ErgoError::InvalidValue("blob exceeds u32 length limit".into()))?;
        let crc = crc32fast::hash(data);
        let dedup_eligible = data.len() >= dedup_threshold;
        if dedup_eligible && let Some(cands) = dedup.get(&(crc, len_u32)) {
            for &raw in cands {
                let candidate = BlobRef(raw);
                if let Ok(existing) = compact_read_overflow(tmp, candidate)
                    && existing == data
                {
                    let (head, _) = candidate.decode()?;
                    let page = tmp.get_mut(head)?;
                    let b = &mut page.as_bytes_mut()[PAGE_HEADER_SIZE + 16..PAGE_HEADER_SIZE + 20];
                    let rc = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    b.copy_from_slice(&(rc + 1).to_le_bytes());
                    return Ok(candidate);
                }
            }
        }
        let max_chunk = page_size - PAGE_HEADER_SIZE - 24;
        let chunks: Vec<&[u8]> = data.chunks(max_chunk).collect();
        let mut pids = Vec::with_capacity(chunks.len());
        for _ in 0..chunks.len() {
            pids.push(tmp.alloc(PageType::Overflow));
        }
        for (i, chunk) in chunks.iter().enumerate() {
            let pid = pids[i];
            let next = pids.get(i + 1).copied();
            let flags: u32 = if i == 0 {
                1 | if dedup_eligible { 4 } else { 0 }
            } else {
                2
            };
            let page = tmp.get_mut(pid)?;
            let b = page.as_bytes_mut();
            b[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 8]
                .copy_from_slice(&PageId::to_raw(next).to_le_bytes());
            let total = if i == 0 { len_u32 } else { 0 };
            b[PAGE_HEADER_SIZE + 8..PAGE_HEADER_SIZE + 12].copy_from_slice(&total.to_le_bytes());
            b[PAGE_HEADER_SIZE + 12..PAGE_HEADER_SIZE + 16]
                .copy_from_slice(&(chunk.len() as u32).to_le_bytes());
            let rc: u32 = if i == 0 { 1 } else { 0 };
            b[PAGE_HEADER_SIZE + 16..PAGE_HEADER_SIZE + 20].copy_from_slice(&rc.to_le_bytes());
            b[PAGE_HEADER_SIZE + 20..PAGE_HEADER_SIZE + 24].copy_from_slice(&flags.to_le_bytes());
            let start = PAGE_HEADER_SIZE + 24;
            b[start..start + chunk.len()].copy_from_slice(chunk);
        }
        let r = BlobRef::overflow(pids[0])?;
        if dedup_eligible {
            dedup.entry((crc, len_u32)).or_default().push(r.raw());
            *dedup_dirty = true;
        }
        return Ok(r);
    }

    // Slotted record: scan from the back (most recently allocated slotted page).
    let max_pid = tmp.next_page_id;
    if max_pid > 0 {
        for raw in (0..max_pid).rev() {
            let pid = PageId(raw);
            let page = tmp.get_mut(pid)?;
            if page.page_type()? != PageType::PropSlotted {
                continue;
            }
            if let Some(slot) = compact_slotted_try_insert(page, page_size, data) {
                return BlobRef::slotted(pid, slot);
            }
        }
    }
    let pid = tmp.alloc(PageType::PropSlotted);
    let page = tmp.get_mut(pid)?;
    let b = page.as_bytes_mut();
    b[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 2].copy_from_slice(&0u16.to_le_bytes());
    b[PAGE_HEADER_SIZE + 2..PAGE_HEADER_SIZE + 4]
        .copy_from_slice(&(page_size as u16).to_le_bytes());
    b[PAGE_HEADER_SIZE + 4..PAGE_HEADER_SIZE + 8].copy_from_slice(&0u32.to_le_bytes());
    let slot = compact_slotted_try_insert(page, page_size, data)
        .ok_or_else(|| ErgoError::CapacityExceeded("compaction blob did not fit page".into()))?;
    BlobRef::slotted(pid, slot)
}

fn compact_slotted_try_insert(
    page: &mut crate::page::Page,
    _page_size: usize,
    data: &[u8],
) -> Option<u16> {
    let b = page.as_bytes_mut();
    let slot_count = u16::from_le_bytes([b[PAGE_HEADER_SIZE], b[PAGE_HEADER_SIZE + 1]]);
    let data_end = u16::from_le_bytes([b[PAGE_HEADER_SIZE + 2], b[PAGE_HEADER_SIZE + 3]]);
    let live_bytes = u16::from_le_bytes([b[PAGE_HEADER_SIZE + 4], b[PAGE_HEADER_SIZE + 5]]);
    let new_dir_end = PAGE_HEADER_SIZE + 8 + ((slot_count as usize) + 1) * 6;
    let new_data_end = (data_end as usize).checked_sub(data.len())?;
    if new_data_end < new_dir_end || slot_count >= u16::MAX - 2 {
        return None;
    }
    b[new_data_end..new_data_end + data.len()].copy_from_slice(data);
    let entry_off = PAGE_HEADER_SIZE + 8 + (slot_count as usize) * 6;
    b[entry_off..entry_off + 2].copy_from_slice(&(new_data_end as u16).to_le_bytes());
    b[entry_off + 2..entry_off + 4].copy_from_slice(&(data.len() as u16).to_le_bytes());
    b[entry_off + 4..entry_off + 6].copy_from_slice(&1u16.to_le_bytes());
    b[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 2].copy_from_slice(&(slot_count + 1).to_le_bytes());
    b[PAGE_HEADER_SIZE + 2..PAGE_HEADER_SIZE + 4]
        .copy_from_slice(&(new_data_end as u16).to_le_bytes());
    b[PAGE_HEADER_SIZE + 4..PAGE_HEADER_SIZE + 6]
        .copy_from_slice(&live_bytes.saturating_add(data.len() as u16).to_le_bytes());
    Some(slot_count)
}

fn compact_read_overflow(tmp: &mut TempPropPool, ptr: BlobRef) -> Result<Vec<u8>> {
    let (head, _) = ptr.decode()?;
    let mut cur = Some(head);
    let mut out = Vec::new();
    let mut first = true;
    while let Some(pid) = cur {
        let page = tmp.read(pid)?;
        let b = &page.as_bytes()[PAGE_HEADER_SIZE..PAGE_HEADER_SIZE + 24];
        let mut nb = [0u8; 8];
        nb.copy_from_slice(&b[0..8]);
        let next = PageId::from_raw(u64::from_le_bytes(nb));
        let total = u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize;
        let chunk_len = u32::from_le_bytes([b[12], b[13], b[14], b[15]]) as usize;
        if first {
            out.reserve(total);
            first = false;
        }
        let start = PAGE_HEADER_SIZE + 24;
        out.extend_from_slice(&page.as_bytes()[start..start + chunk_len]);
        cur = next;
    }
    Ok(out)
}
