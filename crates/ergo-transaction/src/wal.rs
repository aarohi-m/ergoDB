//! Segmented append-only WAL writer and strict frame-verifying WAL reader.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ergo_core::{DurabilityPolicy, ErgoError, Lsn, Result, TxnId};

use crate::wal_record::{FrameDecodeError, WalFrame, WalPayload};

/// Formats the canonical WAL segment filename (`wal_<seg:016x>.log`).
#[must_use]
pub fn segment_file_name(segment_id: u64) -> String {
    format!("wal_{segment_id:016x}.log")
}

/// Parses a segment ID from `wal_<16-hex-digits>.log`.
#[must_use]
pub fn parse_segment_id(file_name: &str) -> Option<u64> {
    let inner = file_name.strip_prefix("wal_")?.strip_suffix(".log")?;
    if inner.len() != 16 {
        return None;
    }
    u64::from_str_radix(inner, 16).ok()
}

/// Lists all WAL segment `(segment_id, path)` entries sorted ascending by `segment_id`.
pub fn list_segments(wal_dir: &Path) -> Result<Vec<(u64, PathBuf)>> {
    if !wal_dir.exists() {
        return Ok(Vec::new());
    }
    let mut segments = Vec::new();
    for entry in std::fs::read_dir(wal_dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(seg_id) = parse_segment_id(&name) {
            segments.push((seg_id, entry.path()));
        }
    }
    segments.sort_by_key(|(id, _)| *id);
    Ok(segments)
}

/// Result produced by scanning all WAL segments.
#[derive(Debug)]
pub struct WalScanResult {
    /// Number of segment files inspected.
    pub segments_scanned: u64,
    /// Valid decoded frames in strict scan order.
    pub frames: Vec<WalFrame>,
    /// Highest valid LSN observed (`Lsn(0)` when WAL is empty).
    pub max_lsn: Lsn,
    /// Segment ID of the last valid frame (or `0` when empty).
    pub last_valid_segment: u64,
    /// Byte offset immediately after the last valid frame in `last_valid_segment`.
    pub last_valid_offset: u64,
    /// If a torn/corrupt tail was encountered, total trailing bytes requiring truncation.
    pub truncated_bytes: u64,
    /// Segment ID where truncation starts, if any.
    pub truncated_segment: Option<u64>,
    /// Offset in `truncated_segment` where valid frames ended.
    pub truncated_offset: Option<u64>,
    /// Human-readable reason for stopping at a corrupt/truncated tail.
    pub corruption_reason: Option<String>,
}

/// Strict sequential WAL reader.
pub struct WalReader;

impl WalReader {
    /// Scans all WAL segments in `wal_dir` validating magic, version, bounds, and CRC32.
    ///
    /// - Incompatible WAL **format versions** return `Err(ErgoError::FormatVersionMismatch)`
    ///   instead of silently truncating a newer database's log.
    /// - Incomplete/corrupt tails stop scanning cleanly and record exact truncation coordinates.
    pub fn scan(wal_dir: &Path, max_frame_payload_bytes: u32) -> Result<WalScanResult> {
        let segments = list_segments(wal_dir)?;
        let mut result = WalScanResult {
            segments_scanned: 0,
            frames: Vec::new(),
            max_lsn: Lsn(0),
            last_valid_segment: 0,
            last_valid_offset: 0,
            truncated_bytes: 0,
            truncated_segment: None,
            truncated_offset: None,
            corruption_reason: None,
        };

        for (seg_idx, (seg_id, path)) in segments.iter().enumerate() {
            result.segments_scanned += 1;
            let mut file = File::open(path)?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;

            let mut offset = 0usize;
            while offset < bytes.len() {
                match WalFrame::decode(&bytes[offset..], max_frame_payload_bytes) {
                    Ok((frame, consumed)) => {
                        if frame.lsn.get() > result.max_lsn.get() {
                            result.max_lsn = frame.lsn;
                        } else {
                            let trailing = Self::trailing_bytes_from(&segments, seg_idx, offset)?;
                            result.truncated_bytes = trailing;
                            result.truncated_segment = Some(*seg_id);
                            result.truncated_offset = Some(offset as u64);
                            result.corruption_reason = Some(format!(
                                "non-monotonic WAL LSN {} after {} in segment {seg_id}",
                                frame.lsn, result.max_lsn
                            ));
                            return Ok(result);
                        }
                        offset += consumed;
                        result.last_valid_segment = *seg_id;
                        result.last_valid_offset = offset as u64;
                        result.frames.push(frame);
                    }
                    Err(FrameDecodeError::InvalidVersion { found, supported }) => {
                        return Err(ErgoError::FormatVersionMismatch {
                            artifact: format!("WAL segment {seg_id}"),
                            found,
                            supported,
                        });
                    }
                    Err(err) => {
                        let trailing = Self::trailing_bytes_from(&segments, seg_idx, offset)?;
                        result.truncated_bytes = trailing;
                        result.truncated_segment = Some(*seg_id);
                        result.truncated_offset = Some(offset as u64);
                        result.corruption_reason = Some(format!(
                            "stopped at segment {seg_id} offset {offset}: {err:?}"
                        ));
                        return Ok(result);
                    }
                }
            }
        }
        Ok(result)
    }

    fn trailing_bytes_from(
        segments: &[(u64, PathBuf)],
        from_idx: usize,
        offset_in_seg: usize,
    ) -> Result<u64> {
        let mut total = 0u64;
        for (i, (_, path)) in segments.iter().enumerate().skip(from_idx) {
            let len = std::fs::metadata(path)?.len();
            if i == from_idx {
                total = total.saturating_add(len.saturating_sub(offset_in_seg as u64));
            } else {
                total = total.saturating_add(len);
            }
        }
        Ok(total)
    }

    /// Truncates the corrupt/incomplete tail at `(segment_id, offset)` and removes any
    /// later orphan segments so future appends resume cleanly at a valid frame boundary.
    pub fn truncate_tail(wal_dir: &Path, segment_id: u64, offset: u64) -> Result<()> {
        for (seg_id, path) in list_segments(wal_dir)? {
            if seg_id == segment_id {
                let file = OpenOptions::new().read(true).write(true).open(&path)?;
                file.set_len(offset)?;
                file.sync_all()?;
            } else if seg_id > segment_id {
                std::fs::remove_file(&path)?;
            }
        }
        Ok(())
    }
}

/// Append-only segmented WAL writer.
pub struct WalWriter {
    wal_dir: PathBuf,
    segment_size_bytes: u64,
    max_frame_payload_bytes: u32,
    current_segment_id: u64,
    current_segment_bytes: u64,
    file: File,
    next_lsn: u64,
    bytes_since_checkpoint: u64,
    last_sync: Instant,
}

impl WalWriter {
    /// Opens the WAL directory, resuming from the highest existing segment and `last_lsn + 1`.
    pub fn open(
        wal_dir: &Path,
        segment_size_bytes: u64,
        max_frame_payload_bytes: u32,
        last_lsn: Lsn,
    ) -> Result<Self> {
        std::fs::create_dir_all(wal_dir)?;
        let segments = list_segments(wal_dir)?;
        let (seg_id, path) = match segments.last() {
            Some((id, p)) => (*id, p.clone()),
            None => (0u64, wal_dir.join(segment_file_name(0))),
        };
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len))?;
        Ok(Self {
            wal_dir: wal_dir.to_path_buf(),
            segment_size_bytes,
            max_frame_payload_bytes,
            current_segment_id: seg_id,
            current_segment_bytes: len,
            file,
            next_lsn: last_lsn.get().saturating_add(1),
            bytes_since_checkpoint: 0,
            last_sync: Instant::now(),
        })
    }

    /// Appends a single record and returns its assigned [`Lsn`].
    pub fn append(&mut self, txn_id: TxnId, prev_lsn: Lsn, payload: WalPayload) -> Result<Lsn> {
        let lsn = Lsn(self.next_lsn);
        let frame = WalFrame {
            lsn,
            txn_id,
            prev_lsn,
            payload,
        };
        let encoded = frame.encode(self.max_frame_payload_bytes)?;
        let frame_len = encoded.len() as u64;

        // Rotate only when current segment is non-empty so a frame larger than segment_size_bytes
        // never triggers infinite empty-segment rotation.
        if self.current_segment_bytes > 0
            && self.current_segment_bytes.saturating_add(frame_len) > self.segment_size_bytes
        {
            self.rotate()?;
        }

        self.file.write_all(&encoded)?;
        self.current_segment_bytes = self.current_segment_bytes.saturating_add(frame_len);
        self.bytes_since_checkpoint = self.bytes_since_checkpoint.saturating_add(frame_len);
        self.next_lsn = self.next_lsn.saturating_add(1);
        Ok(lsn)
    }

    /// Applies the configured durability barrier.
    pub fn enforce_durability(
        &mut self,
        policy: DurabilityPolicy,
        batch_sync_interval: Duration,
    ) -> Result<()> {
        match policy {
            DurabilityPolicy::Sync => self.sync_all(),
            DurabilityPolicy::BatchSync => {
                self.file.flush()?;
                if self.last_sync.elapsed() >= batch_sync_interval {
                    self.file.sync_all()?;
                    self.last_sync = Instant::now();
                }
                Ok(())
            }
            DurabilityPolicy::None => {
                self.file.flush()?;
                Ok(())
            }
        }
    }

    /// Flushes OS buffers and calls `sync_all()` (`FlushFileBuffers` / `fsync`).
    pub fn sync_all(&mut self) -> Result<()> {
        self.file.flush()?;
        self.file.sync_all()?;
        self.last_sync = Instant::now();
        Ok(())
    }

    /// Current active segment ID.
    #[must_use]
    pub const fn current_segment_id(&self) -> u64 {
        self.current_segment_id
    }

    /// Current byte offset inside the active segment.
    #[must_use]
    pub const fn current_offset(&self) -> u64 {
        self.current_segment_bytes
    }

    /// Highest LSN written so far (`Lsn(0)` before first append).
    #[must_use]
    pub const fn last_lsn(&self) -> Lsn {
        Lsn(self.next_lsn.saturating_sub(1))
    }

    /// Bytes appended since the last completed checkpoint.
    #[must_use]
    pub const fn bytes_since_checkpoint(&self) -> u64 {
        self.bytes_since_checkpoint
    }

    /// Resets the checkpoint byte counter after a successful checkpoint.
    pub fn reset_checkpoint_counter(&mut self) {
        self.bytes_since_checkpoint = 0;
    }

    /// Number of WAL segment files currently present.
    pub fn segment_count(&self) -> Result<u64> {
        Ok(list_segments(&self.wal_dir)?.len() as u64)
    }

    /// Deletes old WAL segments strictly preceding `keep_from_segment`.
    pub fn purge_segments_before(&self, keep_from_segment: u64) -> Result<u64> {
        let mut removed = 0u64;
        for (seg_id, path) in list_segments(&self.wal_dir)? {
            if seg_id < keep_from_segment {
                std::fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn rotate(&mut self) -> Result<()> {
        self.sync_all()?;
        let next_seg = self.current_segment_id.saturating_add(1);
        let path = self.wal_dir.join(segment_file_name(next_seg));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        self.file = file;
        self.current_segment_id = next_seg;
        self.current_segment_bytes = 0;
        Ok(())
    }
}
