//! First-Committer-Wins optimistic write-write conflict detection for Snapshot Isolation.

use std::collections::{BTreeSet, HashMap};

use ergo_core::{EdgeId, ErgoError, NodeId, Result};

/// Logical resource key tracked for concurrent write-write conflicts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConflictKey {
    /// Node entity mutation.
    Node(NodeId),
    /// Edge entity mutation.
    Edge(EdgeId),
    /// Unique constraint / secondary index key tuple.
    UniqueIndex {
        /// Owning index identifier.
        index_id: u64,
        /// Encoded unique key tuple bytes.
        key_bytes: Vec<u8>,
    },
}

/// Tracks the highest `commit_ts` touching each [`ConflictKey`], garbage-collected
/// once no active snapshot has `read_ts < commit_ts`.
#[derive(Debug, Default)]
pub struct ConflictTracker {
    latest_commit: HashMap<ConflictKey, u64>,
}

impl ConflictTracker {
    /// Creates an empty conflict tracker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Rejects commit if any key in `keys` was committed strictly after `read_ts`.
    pub fn validate(&self, read_ts: u64, keys: &BTreeSet<ConflictKey>) -> Result<()> {
        for key in keys {
            if let Some(&ts) = self.latest_commit.get(key)
                && ts > read_ts
            {
                return Err(ErgoError::WriteConflict(format!(
                    "key {key:?} modified at commit_ts={ts} after snapshot read_ts={read_ts}"
                )));
            }
        }
        Ok(())
    }

    /// Records all committed write keys at `commit_ts`.
    pub fn record_commit(&mut self, commit_ts: u64, keys: &BTreeSet<ConflictKey>) {
        for key in keys {
            self.latest_commit.insert(key.clone(), commit_ts);
        }
    }

    /// Drops entries with `commit_ts <= min_active_read_ts` since no active transaction
    /// can ever conflict with them.
    pub fn gc(&mut self, min_active_read_ts: Option<u64>) {
        match min_active_read_ts {
            None => self.latest_commit.clear(),
            Some(oldest) => {
                self.latest_commit.retain(|_, &mut ts| ts > oldest);
            }
        }
    }

    /// Number of currently tracked conflict entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.latest_commit.len()
    }

    /// Returns `true` when zero entries are tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.latest_commit.is_empty()
    }
}
