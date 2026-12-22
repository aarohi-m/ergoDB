//! Shared Clock-eviction buffer pool spanning `nodes.dat`, `edges.dat`, and `properties.dat`.

use std::collections::HashMap;

use ergo_core::{BufferPoolStats, ErgoError, Lsn, PageId, Result};
use parking_lot::Mutex;

use crate::page::{Page, PageType};
use crate::pager::Pager;

/// Logical file managed by the shared buffer pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// `nodes.dat`
    Nodes = 0,
    /// `edges.dat`
    Edges = 1,
    /// `properties.dat`
    Properties = 2,
}

impl FileKind {
    #[inline]
    const fn idx(self) -> usize {
        self as usize
    }
}

/// Unique key identifying a resident page across all managed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameKey {
    /// Storage file.
    pub file: FileKind,
    /// Logical page ID inside that file.
    pub page_id: PageId,
}

struct Frame {
    key: FrameKey,
    page: Page,
    dirty: bool,
    referenced: bool,
    pinned: bool,
}

struct PoolInner {
    capacity: usize,
    page_size: usize,
    read_only: bool,
    current_lsn: Lsn,
    pagers: [Pager; 3],
    logical_page_counts: [u64; 3],
    frames: Vec<Option<Frame>>,
    index: HashMap<FrameKey, usize>,
    clock_hand: usize,
    hits: u64,
    misses: u64,
    evictions: u64,
    flushes: u64,
}

impl PoolInner {
    fn ensure_loaded(&mut self, key: FrameKey) -> Result<usize> {
        if let Some(&slot) = self.index.get(&key) {
            self.hits = self.hits.saturating_add(1);
            if let Some(frame) = &mut self.frames[slot] {
                frame.referenced = true;
            }
            return Ok(slot);
        }

        self.misses = self.misses.saturating_add(1);
        let page = self.pagers[key.file.idx()].read_page(key.page_id)?;
        self.insert_frame(key, page, false)
    }

    fn insert_frame(&mut self, key: FrameKey, page: Page, dirty: bool) -> Result<usize> {
        // First try an empty slot.
        if let Some(slot) = self.frames.iter().position(Option::is_none) {
            self.frames[slot] = Some(Frame {
                key,
                page,
                dirty,
                referenced: true,
                pinned: false,
            });
            self.index.insert(key, slot);
            return Ok(slot);
        }

        // Clock eviction: at most 2 full sweeps.
        let total = self.capacity;
        for _ in 0..(total * 2) {
            let slot = self.clock_hand % total;
            self.clock_hand = (self.clock_hand + 1) % total;

            let can_evict = match &mut self.frames[slot] {
                Some(f) if f.pinned => false,
                Some(f) if f.referenced => {
                    f.referenced = false;
                    false
                }
                Some(_) => true,
                None => true,
            };

            if can_evict {
                if let Some(mut victim) = self.frames[slot].take() {
                    self.index.remove(&victim.key);
                    if victim.dirty {
                        self.pagers[victim.key.file.idx()].write_page(&mut victim.page)?;
                        self.flushes = self.flushes.saturating_add(1);
                    }
                    self.evictions = self.evictions.saturating_add(1);
                }
                self.frames[slot] = Some(Frame {
                    key,
                    page,
                    dirty,
                    referenced: true,
                    pinned: false,
                });
                self.index.insert(key, slot);
                return Ok(slot);
            }
        }

        Err(ErgoError::CapacityExceeded(
            "buffer pool exhausted: all frames are currently pinned".into(),
        ))
    }

    fn flush_file(&mut self, file: FileKind, sync: bool) -> Result<()> {
        for frame in self.frames.iter_mut().flatten() {
            if frame.key.file == file && frame.dirty {
                self.pagers[file.idx()].write_page(&mut frame.page)?;
                frame.dirty = false;
                self.flushes = self.flushes.saturating_add(1);
            }
        }
        if sync {
            self.pagers[file.idx()].sync_all()?;
        } else {
            self.pagers[file.idx()].flush()?;
        }
        Ok(())
    }

    fn flush_all(&mut self, sync: bool) -> Result<()> {
        for file in [FileKind::Nodes, FileKind::Edges, FileKind::Properties] {
            self.flush_file(file, sync)?;
        }
        Ok(())
    }
}

/// Thread-safe bounded buffer pool with Clock eviction and dirty-page tracking.
///
/// Closures passed to `with_page` / `with_page_mut` must **not** call back into the same
/// `BufferPool` instance.
pub struct BufferPool {
    inner: Mutex<PoolInner>,
}

impl BufferPool {
    /// Creates a new buffer pool managing the three core storage files.
    #[must_use]
    pub fn new(
        capacity_pages: usize,
        page_size: usize,
        read_only: bool,
        nodes: Pager,
        edges: Pager,
        properties: Pager,
    ) -> Self {
        let logical_page_counts = [
            nodes.page_count(),
            edges.page_count(),
            properties.page_count(),
        ];
        let mut frames = Vec::with_capacity(capacity_pages);
        frames.resize_with(capacity_pages, || None);
        Self {
            inner: Mutex::new(PoolInner {
                capacity: capacity_pages,
                page_size,
                read_only,
                current_lsn: Lsn(0),
                pagers: [nodes, edges, properties],
                logical_page_counts,
                frames,
                index: HashMap::with_capacity(capacity_pages),
                clock_hand: 0,
                hits: 0,
                misses: 0,
                evictions: 0,
                flushes: 0,
            }),
        }
    }

    /// Configured page size in bytes.
    #[must_use]
    pub fn page_size(&self) -> usize {
        self.inner.lock().page_size
    }

    /// Sets the ambient WAL LSN stamped onto pages modified during commit/redo.
    pub fn set_current_lsn(&self, lsn: Lsn) {
        self.inner.lock().current_lsn = lsn;
    }

    /// Returns the ambient WAL LSN currently configured on this buffer pool.
    #[must_use]
    pub fn current_lsn(&self) -> Lsn {
        self.inner.lock().current_lsn
    }

    /// Logical page count for `file` (includes newly allocated pages still dirty in memory).
    #[must_use]
    pub fn page_count(&self, file: FileKind) -> u64 {
        self.inner.lock().logical_page_counts[file.idx()]
    }

    /// Allocates a new page for `file` (reusing `free_head` if valid, otherwise extending).
    pub fn allocate_page(
        &self,
        file: FileKind,
        page_type: PageType,
        free_head: &mut Option<PageId>,
    ) -> Result<PageId> {
        let mut inner = self.inner.lock();
        if inner.read_only {
            return Err(ErgoError::ReadOnly);
        }

        if let Some(reused) = *free_head {
            let slot = inner.ensure_loaded(FrameKey {
                file,
                page_id: reused,
            })?;
            let page_size = inner.page_size;
            let current_lsn = inner.current_lsn;
            let frame = inner.frames[slot]
                .as_mut()
                .ok_or_else(|| ErgoError::Corruption("missing buffer pool frame".into()))?;
            let current_type = frame.page.page_type()?;
            if current_type != PageType::Free {
                return Err(ErgoError::Corruption(format!(
                    "free-list page {reused} has non-free type {current_type:?}"
                )));
            }
            let next_free = frame.page.free_next();
            let mut new_page = Page::new(page_size, reused, page_type);
            if current_lsn.get() > 0 {
                new_page.set_page_lsn(current_lsn);
            }
            frame.page = new_page;
            frame.dirty = true;
            frame.referenced = true;
            *free_head = next_free;
            return Ok(reused);
        }

        let new_id = PageId(inner.logical_page_counts[file.idx()]);
        let mut page = Page::new(inner.page_size, new_id, page_type);
        if inner.current_lsn.get() > 0 {
            page.set_page_lsn(inner.current_lsn);
        }
        let key = FrameKey {
            file,
            page_id: new_id,
        };
        inner.insert_frame(key, page, true)?;
        inner.logical_page_counts[file.idx()] = new_id.get() + 1;
        Ok(new_id)
    }

    /// Returns a page to the file's free-page list, rejecting double frees.
    pub fn free_page(
        &self,
        file: FileKind,
        page_id: PageId,
        free_head: &mut Option<PageId>,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        if inner.read_only {
            return Err(ErgoError::ReadOnly);
        }
        if page_id.get() >= inner.logical_page_counts[file.idx()] {
            return Err(ErgoError::InvalidInput(format!(
                "cannot free out-of-range page {page_id}"
            )));
        }
        let slot = inner.ensure_loaded(FrameKey { file, page_id })?;
        let page_size = inner.page_size;
        let current_lsn = inner.current_lsn;
        let frame = inner.frames[slot]
            .as_mut()
            .ok_or_else(|| ErgoError::Corruption("missing buffer pool frame".into()))?;
        if frame.page.page_type()? == PageType::Free {
            return Err(ErgoError::Corruption(format!(
                "double free detected for page {page_id}"
            )));
        }
        let mut free_page = Page::new(page_size, page_id, PageType::Free);
        free_page.set_free_next(*free_head);
        if current_lsn.get() > 0 {
            free_page.set_page_lsn(current_lsn);
        }
        frame.page = free_page;
        frame.dirty = true;
        frame.referenced = true;
        *free_head = Some(page_id);
        Ok(())
    }

    /// Runs `f` with immutable access to a resident page.
    pub fn with_page<R>(
        &self,
        file: FileKind,
        page_id: PageId,
        f: impl FnOnce(&Page) -> Result<R>,
    ) -> Result<R> {
        let mut inner = self.inner.lock();
        let slot = inner.ensure_loaded(FrameKey { file, page_id })?;
        let frame = inner.frames[slot]
            .as_mut()
            .ok_or_else(|| ErgoError::Corruption("missing buffer pool frame".into()))?;
        frame.pinned = true;
        let res = f(&frame.page);
        frame.pinned = false;
        res
    }

    /// Runs `f` with mutable access to a resident page, marking it dirty when `f` returns `Ok`.
    pub fn with_page_mut<R>(
        &self,
        file: FileKind,
        page_id: PageId,
        lsn: Lsn,
        f: impl FnOnce(&mut Page) -> Result<R>,
    ) -> Result<R> {
        let mut inner = self.inner.lock();
        if inner.read_only {
            return Err(ErgoError::ReadOnly);
        }
        let slot = inner.ensure_loaded(FrameKey { file, page_id })?;
        let current_lsn = inner.current_lsn;
        let frame = inner.frames[slot]
            .as_mut()
            .ok_or_else(|| ErgoError::Corruption("missing buffer pool frame".into()))?;
        frame.pinned = true;
        let res = f(&mut frame.page);
        if res.is_ok() {
            let effective_lsn = if lsn.get() > 0 { lsn } else { current_lsn };
            if effective_lsn.get() > frame.page.page_lsn().get() {
                frame.page.set_page_lsn(effective_lsn);
            }
            frame.dirty = true;
        }
        frame.pinned = false;
        res
    }

    /// Flushes all dirty pages for all files (`sync == true` calls `sync_all()`).
    pub fn flush_all(&self, sync: bool) -> Result<()> {
        self.inner.lock().flush_all(sync)
    }

    /// Flushes all dirty pages for a single file (`sync == true` calls `sync_all()`).
    pub fn flush_file(&self, file: FileKind, sync: bool) -> Result<()> {
        self.inner.lock().flush_file(file, sync)
    }

    /// Drops cached frames for `file` and installs a replacement `Pager` (used after compaction).
    pub fn replace_pager(
        &self,
        file: FileKind,
        swap_fn: impl FnOnce(&Pager) -> Result<Pager>,
    ) -> Result<()> {
        let mut inner = self.inner.lock();
        if inner.read_only {
            return Err(ErgoError::ReadOnly);
        }
        inner.flush_file(file, true)?;
        let PoolInner {
            frames,
            index,
            pagers,
            logical_page_counts,
            ..
        } = &mut *inner;
        for slot in frames.iter_mut() {
            if let Some(frame) = slot
                && frame.key.file == file
            {
                index.remove(&frame.key);
                *slot = None;
            }
        }
        let new_pager = swap_fn(&pagers[file.idx()])?;
        logical_page_counts[file.idx()] = new_pager.page_count();
        pagers[file.idx()] = new_pager;
        Ok(())
    }

    /// Total bytes across all three managed files (including logically allocated pages).
    #[must_use]
    pub fn total_disk_bytes(&self) -> u64 {
        let inner = self.inner.lock();
        let ps = inner.page_size as u64;
        inner
            .logical_page_counts
            .iter()
            .fold(0u64, |acc, &cnt| acc.saturating_add(cnt.saturating_mul(ps)))
    }

    /// Returns real byte length for a single managed file.
    #[must_use]
    pub fn file_disk_bytes(&self, file: FileKind) -> u64 {
        let inner = self.inner.lock();
        inner.logical_page_counts[file.idx()].saturating_mul(inner.page_size as u64)
    }

    /// Returns a snapshot of live buffer pool statistics.
    #[must_use]
    pub fn stats(&self) -> BufferPoolStats {
        let inner = self.inner.lock();
        let mut resident_pages = 0usize;
        let mut dirty_pages = 0usize;
        for frame in inner.frames.iter().flatten() {
            resident_pages += 1;
            if frame.dirty {
                dirty_pages += 1;
            }
        }
        BufferPoolStats {
            capacity_pages: inner.capacity,
            resident_pages,
            dirty_pages,
            hits: inner.hits,
            misses: inner.misses,
            evictions: inner.evictions,
            flushes: inner.flushes,
        }
    }
}
