
use std::collections::{BTreeMap, BTreeSet, HashMap};

use ergo_storage::StorageBackend;
use ergocore::{ErgoError, IndexDef, IndexKind, LabelId, NodeId, PropKeyId, Result, Value};

/// Node IDs grouped by label.
#[derive(Debug, Default, Clone)]
pub struct LabelIndex {
    by_label: BTreeMap<LabelId, BTreeSet<NodeId>>,
}

impl LabelIndex {
    /// Nodes carrying `label`, in ascending ID order.
    #[must_use]
    pub fn nodes(&self, label: LabelId) -> Vec<NodeId> {
        self.by_label
            .get(&label)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Number of nodes carrying `label`.
    #[must_use]
    pub fn count(&self, label: LabelId) -> u64 {
        self.by_label.get(&label).map_or(0, |s| s.len() as u64)
    }
}

/// Hash-equality index over an ordered tuple of property keys for one label.
#[derive(Debug, Clone)]
pub struct EqualityIndex {
    def: IndexDef,
    map: HashMap<Vec<Value>, BTreeSet<NodeId>>,
}

impl EqualityIndex {
    /// Index definition this structure implements.
    #[must_use]
    pub const fn def(&self) -> &IndexDef {
        &self.def
    }

    /// Nodes whose indexed properties equal `key` exactly. Nodes with a missing or
    /// `NULL` component are never indexed, so `NULL` never matches.
    #[must_use]
    pub fn lookup(&self, key: &[Value]) -> Vec<NodeId> {
        self.map
            .get(key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Number of distinct indexed key tuples.
    #[must_use]
    pub fn distinct_keys(&self) -> u64 {
        self.map.len() as u64
    }
}

/// Per-label statistics used by cardinality estimation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexStats {
    /// Index name.
    pub index: String,
    /// Live nodes carrying the indexed label.
    pub label_count: u64,
    /// Distinct indexed key tuples.
    pub distinct_keys: u64,
}

/// All secondary indexes plus the label index.
#[derive(Debug, Default, Clone)]
pub struct IndexSet {
    labels: LabelIndex,
    equality: Vec<EqualityIndex>,
    defs: Vec<IndexDef>,
}

impl IndexSet {
    /// Rebuilds the label index and every equality index in `defs` from `storage`.
    ///
    /// Definitions are supplied by the caller (the catalog owner), so the same function serves
    /// open, post-recovery rebuild, and verification. Only [`IndexKind::Hash`],
    /// [`IndexKind::BTree`] and [`IndexKind::Composite`] are built; they all serve point
    /// equality lookups in this release. Other kinds are ignored until their phases land.
    ///
    /// # Errors
    /// Propagates storage read errors, and returns [`ErgoError::InvalidInput`] when a
    /// unique index finds duplicate key tuples.
    pub fn rebuild(storage: &dyn StorageBackend, defs: &[IndexDef]) -> Result<Self> {
        let mut set = Self {
            labels: build_labels(storage)?,
            equality: Vec::new(),
            defs: defs.to_vec(),
        };
        for def in defs {
            if matches!(
                def.kind,
                IndexKind::Hash | IndexKind::BTree | IndexKind::Composite
            ) {
                set.equality.push(build_equality(storage, def.clone())?);
            }
        }
        Ok(set)
    }

    /// Label membership index.
    #[must_use]
    pub const fn labels(&self) -> &LabelIndex {
        &self.labels
    }

    /// Index definitions this set was built from.
    #[must_use]
    pub fn defs(&self) -> &[IndexDef] {
        &self.defs
    }

    /// Equality index by name, if it exists.
    #[must_use]
    pub fn equality_by_name(&self, name: &str) -> Option<&EqualityIndex> {
        self.equality.iter().find(|i| i.def.name == name)
    }

    /// All equality indexes covering `label` and exactly the ordered `keys`.
    #[must_use]
    pub fn equality_for(&self, label: LabelId, keys: &[PropKeyId]) -> Option<&EqualityIndex> {
        self.equality
            .iter()
            .find(|i| i.def.label_id == label && i.def.property_keys == keys)
    }

    /// Statistics for every equality index.
    #[must_use]
    pub fn stats(&self) -> Vec<IndexStats> {
        self.equality
            .iter()
            .map(|i| IndexStats {
                index: i.def.name.clone(),
                label_count: self.labels.count(i.def.label_id),
                distinct_keys: i.distinct_keys(),
            })
            .collect()
    }

    /// Compares every index against a fresh build from storage. Returns human-readable
    /// discrepancies; an empty vector means the indexes are consistent.
    ///
    /// # Errors
    /// Propagates storage read errors.
    pub fn verify(&self, storage: &dyn StorageBackend) -> Result<Vec<String>> {
        let mut issues = Vec::new();
        let fresh = Self::rebuild(storage, &self.defs)?;
        if fresh.labels.by_label != self.labels.by_label {
            issues.push("label index differs from storage".to_owned());
        }
        for mine in &self.equality {
            match fresh.equality_by_name(&mine.def.name) {
                Some(theirs) if theirs.map == mine.map => {}
                Some(_) => issues.push(format!("index '{}' differs from storage", mine.def.name)),
                None => issues.push(format!("index '{}' missing after rebuild", mine.def.name)),
            }
        }
        Ok(issues)
    }
}

impl EqualityIndex {
    fn new(def: IndexDef) -> Self {
        Self {
            def,
            map: HashMap::new(),
        }
    }
}

fn build_labels(storage: &dyn StorageBackend) -> Result<LabelIndex> {
    let mut idx = LabelIndex::default();
    for id in storage.all_node_ids()? {
        if let Some(node) = storage.get_node(id)? {
            for label in node.labels {
                idx.by_label.entry(label).or_default().insert(node.id);
            }
        }
    }
    Ok(idx)
}

fn build_equality(storage: &dyn StorageBackend, def: IndexDef) -> Result<EqualityIndex> {
    let mut idx = EqualityIndex::new(def.clone());
    for id in storage.all_node_ids()? {
        let Some(node) = storage.get_node(id)? else {
            continue;
        };
        if !node.labels.contains(&def.label_id) {
            continue;
        }
        let key: Option<Vec<Value>> = def
            .property_keys
            .iter()
            .map(|k| {
                node.properties
                    .get(k)
                    .filter(|v| !matches!(v, Value::Null))
                    .cloned()
            })
            .collect();
        let Some(key) = key else { continue };
        let entry = idx.map.entry(key).or_default();
        if def.unique && !entry.is_empty() {
            return Err(ErgoError::InvalidInput(format!(
                "unique index '{}' violated by node {}",
                def.name, node.id
            )));
        }
        entry.insert(node.id);
    }
    Ok(idx)
}