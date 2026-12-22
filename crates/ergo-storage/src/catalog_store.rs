//! Persistent interning catalog (`data/indexes/catalog.dat`) and blob deduplication index.

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use ergo_core::{
    ConstraintDef, ErgoError, IndexDef, LabelId, PropKeyId, RelTypeId, Result, SchemaSnapshot,
};
use serde::{Deserialize, Serialize};

use crate::manifest::sync_parent_dir_best_effort;

/// Magic bytes for `catalog.dat` (`"ERGC"`).
pub const CATALOG_MAGIC: [u8; 4] = *b"ERGC";

/// Current catalog binary format version.
pub const CATALOG_FORMAT_VERSION: u16 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SerializedCatalog {
    next_label_id: u32,
    next_rel_type_id: u32,
    next_prop_key_id: u32,
    labels: Vec<(u32, String)>,
    rel_types: Vec<(u32, String)>,
    prop_keys: Vec<(u32, String)>,
    indexes: Vec<IndexDef>,
    constraints: Vec<ConstraintDef>,
    /// Deterministic dedup table entries: `(crc32, byte_len, blob_ref_raw)`.
    dedup_entries: Vec<(u32, u32, u64)>,
}

/// In-memory catalog backed by atomic CRC32-checksummed `data/indexes/catalog.dat`.
#[derive(Debug, Clone)]
pub struct CatalogStore {
    next_label_id: u32,
    next_rel_type_id: u32,
    next_prop_key_id: u32,
    label_to_id: HashMap<String, LabelId>,
    id_to_label: BTreeMap<LabelId, String>,
    rel_to_id: HashMap<String, RelTypeId>,
    id_to_rel: BTreeMap<RelTypeId, String>,
    prop_to_id: HashMap<String, PropKeyId>,
    id_to_prop: BTreeMap<PropKeyId, String>,
    /// Index definitions persisted alongside catalog metadata.
    pub indexes: Vec<IndexDef>,
    /// Constraint definitions persisted alongside catalog metadata.
    pub constraints: Vec<ConstraintDef>,
    /// Content-addressed deduplication index for large overflow blobs: `(crc32, len) -> [blob_ref]`.
    pub dedup: HashMap<(u32, u32), Vec<u64>>,
    dirty: bool,
}

impl Default for CatalogStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogStore {
    /// Creates an empty catalog with ID counters starting at `1`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_label_id: 1,
            next_rel_type_id: 1,
            next_prop_key_id: 1,
            label_to_id: HashMap::new(),
            id_to_label: BTreeMap::new(),
            rel_to_id: HashMap::new(),
            id_to_rel: BTreeMap::new(),
            prop_to_id: HashMap::new(),
            id_to_prop: BTreeMap::new(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            dedup: HashMap::new(),
            dirty: false,
        }
    }

    /// Loads `<data_dir>/indexes/catalog.dat`, validating magic, version, and CRC32.
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("indexes").join("catalog.dat");
        let mut file = File::open(&path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.len() < 16 {
            return Err(ErgoError::Corruption("catalog.dat is truncated".into()));
        }
        let body = &bytes[..bytes.len() - 4];
        let stored_crc = u32::from_le_bytes([
            bytes[bytes.len() - 4],
            bytes[bytes.len() - 3],
            bytes[bytes.len() - 2],
            bytes[bytes.len() - 1],
        ]);
        let computed_crc = crc32fast::hash(body);
        if stored_crc != computed_crc {
            return Err(ErgoError::Corruption(format!(
                "catalog.dat CRC32 mismatch (stored={stored_crc:#010x}, computed={computed_crc:#010x})"
            )));
        }
        if body[0..4] != CATALOG_MAGIC {
            return Err(ErgoError::Corruption("invalid catalog.dat magic".into()));
        }
        let version = u16::from_le_bytes([body[4], body[5]]);
        if version != CATALOG_FORMAT_VERSION {
            return Err(ErgoError::FormatVersionMismatch {
                artifact: "catalog.dat".into(),
                found: version,
                supported: CATALOG_FORMAT_VERSION,
            });
        }
        let payload_len = u32::from_le_bytes([body[8], body[9], body[10], body[11]]) as usize;
        if body.len() != 12 + payload_len {
            return Err(ErgoError::Corruption(
                "catalog.dat payload length mismatch".into(),
            ));
        }
        let raw: SerializedCatalog = serde_json::from_slice(&body[12..])
            .map_err(|e| ErgoError::Corruption(format!("invalid catalog JSON: {e}")))?;

        let mut store = Self::new();
        store.next_label_id = raw.next_label_id.max(1);
        store.next_rel_type_id = raw.next_rel_type_id.max(1);
        store.next_prop_key_id = raw.next_prop_key_id.max(1);
        for (id, name) in raw.labels {
            let lid = LabelId::from_raw(id)
                .ok_or_else(|| ErgoError::Corruption("catalog contains LabelId(0)".into()))?;
            store.label_to_id.insert(name.clone(), lid);
            store.id_to_label.insert(lid, name);
        }
        for (id, name) in raw.rel_types {
            let rid = RelTypeId::from_raw(id)
                .ok_or_else(|| ErgoError::Corruption("catalog contains RelTypeId(0)".into()))?;
            store.rel_to_id.insert(name.clone(), rid);
            store.id_to_rel.insert(rid, name);
        }
        for (id, name) in raw.prop_keys {
            let pid = PropKeyId::from_raw(id)
                .ok_or_else(|| ErgoError::Corruption("catalog contains PropKeyId(0)".into()))?;
            store.prop_to_id.insert(name.clone(), pid);
            store.id_to_prop.insert(pid, name);
        }
        store.indexes = raw.indexes;
        store.constraints = raw.constraints;
        for (crc, len, blob_ref) in raw.dedup_entries {
            store.dedup.entry((crc, len)).or_default().push(blob_ref);
        }
        store.dirty = false;
        Ok(store)
    }

    /// Atomically persists `<data_dir>/indexes/catalog.dat` when dirty (or always if `force`).
    pub fn save_atomic(&mut self, data_dir: &Path, force: bool) -> Result<()> {
        if !force && !self.dirty {
            return Ok(());
        }
        let indexes_dir = data_dir.join("indexes");
        std::fs::create_dir_all(&indexes_dir)?;
        let tmp_path = indexes_dir.join("catalog.dat.tmp");
        let final_path = indexes_dir.join("catalog.dat");

        let mut dedup_entries = Vec::new();
        for (&(crc, len), refs) in &self.dedup {
            for &r in refs {
                dedup_entries.push((crc, len, r));
            }
        }
        dedup_entries.sort_unstable();

        let serialized = SerializedCatalog {
            next_label_id: self.next_label_id,
            next_rel_type_id: self.next_rel_type_id,
            next_prop_key_id: self.next_prop_key_id,
            labels: self
                .id_to_label
                .iter()
                .map(|(k, v)| (k.get(), v.clone()))
                .collect(),
            rel_types: self
                .id_to_rel
                .iter()
                .map(|(k, v)| (k.get(), v.clone()))
                .collect(),
            prop_keys: self
                .id_to_prop
                .iter()
                .map(|(k, v)| (k.get(), v.clone()))
                .collect(),
            indexes: self.indexes.clone(),
            constraints: self.constraints.clone(),
            dedup_entries,
        };
        let payload = serde_json::to_vec(&serialized)
            .map_err(|e| ErgoError::InvalidValue(format!("failed to serialize catalog: {e}")))?;
        let payload_len = u32::try_from(payload.len())
            .map_err(|_| ErgoError::CapacityExceeded("catalog exceeds u32 byte limit".into()))?;

        let mut buf = Vec::with_capacity(12 + payload.len() + 4);
        buf.extend_from_slice(&CATALOG_MAGIC);
        buf.extend_from_slice(&CATALOG_FORMAT_VERSION.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&payload_len.to_le_bytes());
        buf.extend_from_slice(&payload);
        let crc = crc32fast::hash(&buf);
        buf.extend_from_slice(&crc.to_le_bytes());

        {
            let mut file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp_path)?;
            file.write_all(&buf)?;
            file.flush()?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp_path, &final_path)?;
        sync_parent_dir_best_effort(&indexes_dir);
        self.dirty = false;
        Ok(())
    }

    /// Marks the catalog dirty (e.g. after updating the dedup table).
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Gets or interns a node label name.
    pub fn get_or_create_label(&mut self, name: &str) -> Result<LabelId> {
        validate_name(name, "label")?;
        if let Some(&id) = self.label_to_id.get(name) {
            return Ok(id);
        }
        let raw = self.next_label_id;
        self.next_label_id = self
            .next_label_id
            .checked_add(1)
            .ok_or_else(|| ErgoError::CapacityExceeded("label ID space exhausted".into()))?;
        let id = LabelId(raw);
        self.label_to_id.insert(name.to_owned(), id);
        self.id_to_label.insert(id, name.to_owned());
        self.dirty = true;
        Ok(id)
    }

    /// Looks up a label ID by name.
    #[must_use]
    pub fn label_id(&self, name: &str) -> Option<LabelId> {
        self.label_to_id.get(name).copied()
    }

    /// Looks up a label name by ID.
    #[must_use]
    pub fn label_name(&self, id: LabelId) -> Option<String> {
        self.id_to_label.get(&id).cloned()
    }

    /// Gets or interns a relationship type name.
    pub fn get_or_create_rel_type(&mut self, name: &str) -> Result<RelTypeId> {
        validate_name(name, "relationship type")?;
        if let Some(&id) = self.rel_to_id.get(name) {
            return Ok(id);
        }
        let raw = self.next_rel_type_id;
        self.next_rel_type_id = self.next_rel_type_id.checked_add(1).ok_or_else(|| {
            ErgoError::CapacityExceeded("relationship type ID space exhausted".into())
        })?;
        let id = RelTypeId(raw);
        self.rel_to_id.insert(name.to_owned(), id);
        self.id_to_rel.insert(id, name.to_owned());
        self.dirty = true;
        Ok(id)
    }

    /// Looks up a relationship type ID by name.
    #[must_use]
    pub fn rel_type_id(&self, name: &str) -> Option<RelTypeId> {
        self.rel_to_id.get(name).copied()
    }

    /// Looks up a relationship type name by ID.
    #[must_use]
    pub fn rel_type_name(&self, id: RelTypeId) -> Option<String> {
        self.id_to_rel.get(&id).cloned()
    }

    /// Gets or interns a property key name.
    pub fn get_or_create_prop_key(&mut self, name: &str) -> Result<PropKeyId> {
        validate_name(name, "property key")?;
        if let Some(&id) = self.prop_to_id.get(name) {
            return Ok(id);
        }
        let raw = self.next_prop_key_id;
        self.next_prop_key_id = self
            .next_prop_key_id
            .checked_add(1)
            .ok_or_else(|| ErgoError::CapacityExceeded("property key ID space exhausted".into()))?;
        let id = PropKeyId(raw);
        self.prop_to_id.insert(name.to_owned(), id);
        self.id_to_prop.insert(id, name.to_owned());
        self.dirty = true;
        Ok(id)
    }

    /// Looks up a property key ID by name.
    #[must_use]
    pub fn prop_key_id(&self, name: &str) -> Option<PropKeyId> {
        self.prop_to_id.get(name).copied()
    }

    /// Looks up a property key name by ID.
    #[must_use]
    pub fn prop_key_name(&self, id: PropKeyId) -> Option<String> {
        self.id_to_prop.get(&id).cloned()
    }

    /// Returns a cloned snapshot of catalog names, indexes, and constraints.
    #[must_use]
    pub fn schema_snapshot(&self) -> SchemaSnapshot {
        SchemaSnapshot {
            labels: self.id_to_label.clone(),
            rel_types: self.id_to_rel.clone(),
            prop_keys: self.id_to_prop.clone(),
            indexes: self.indexes.clone(),
            constraints: self.constraints.clone(),
        }
    }

    /// Number of interned labels.
    #[must_use]
    pub fn label_count(&self) -> u64 {
        self.id_to_label.len() as u64
    }

    /// Number of interned relationship types.
    #[must_use]
    pub fn rel_type_count(&self) -> u64 {
        self.id_to_rel.len() as u64
    }

    /// Number of interned property keys.
    #[must_use]
    pub fn prop_key_count(&self) -> u64 {
        self.id_to_prop.len() as u64
    }

    /// Number of currently indexed deduplicated blobs.
    #[must_use]
    pub fn dedup_blob_count(&self) -> u64 {
        self.dedup.values().map(|v| v.len() as u64).sum()
    }

    /// Records a dedup blob entry.
    pub fn insert_dedup(&mut self, crc: u32, len: u32, blob_ref: u64) {
        let refs = self.dedup.entry((crc, len)).or_default();
        if !refs.contains(&blob_ref) {
            refs.push(blob_ref);
            self.dirty = true;
        }
    }

    /// Removes a dedup blob entry.
    pub fn remove_dedup(&mut self, crc: u32, len: u32, blob_ref: u64) {
        let remove_key = if let Some(refs) = self.dedup.get_mut(&(crc, len)) {
            if let Some(pos) = refs.iter().position(|&r| r == blob_ref) {
                refs.swap_remove(pos);
                self.dirty = true;
            }
            refs.is_empty()
        } else {
            false
        };
        if remove_key {
            self.dedup.remove(&(crc, len));
        }
    }
}

fn validate_name(name: &str, kind: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(ErgoError::InvalidInput(format!(
            "{kind} name cannot be empty"
        )));
    }
    if name.len() > 256 {
        return Err(ErgoError::InvalidInput(format!(
            "{kind} name exceeds maximum length of 256 bytes"
        )));
    }
    Ok(())
}
