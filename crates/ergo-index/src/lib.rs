//! Secondary indexes, edge-type index, ordered range index, and schema constraint checks.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;

use ergo_core::{
    ConstraintDef, EdgeId, EdgeRecord, ErgoError, IndexDef, IndexKind, LabelId, NodeId, NodeRecord,
    PropKeyId, RelTypeId, Result, Value,
};
use ergo_storage::StorageBackend;

/// Node IDs grouped by label.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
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

    fn insert(&mut self, node: &NodeRecord) {
        for label in &node.labels {
            self.by_label.entry(*label).or_default().insert(node.id);
        }
    }

    fn remove(&mut self, node: &NodeRecord) {
        for label in &node.labels {
            if let Some(set) = self.by_label.get_mut(label) {
                set.remove(&node.id);
                if set.is_empty() {
                    self.by_label.remove(label);
                }
            }
        }
    }
}

/// Edge IDs grouped by relationship type.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EdgeTypeIndex {
    by_type: BTreeMap<RelTypeId, BTreeSet<EdgeId>>,
}

impl EdgeTypeIndex {
    /// Edges carrying `rel_type`, in ascending ID order.
    #[must_use]
    pub fn edges(&self, rel_type: RelTypeId) -> Vec<EdgeId> {
        self.by_type
            .get(&rel_type)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Number of edges carrying `rel_type`.
    #[must_use]
    pub fn count(&self, rel_type: RelTypeId) -> u64 {
        self.by_type.get(&rel_type).map_or(0, |s| s.len() as u64)
    }

    fn insert(&mut self, edge: &EdgeRecord) {
        self.by_type
            .entry(edge.rel_type)
            .or_default()
            .insert(edge.id);
    }

    fn remove(&mut self, edge: &EdgeRecord) {
        if let Some(set) = self.by_type.get_mut(&edge.rel_type) {
            set.remove(&edge.id);
            if set.is_empty() {
                self.by_type.remove(&edge.rel_type);
            }
        }
    }
}

/// Hash-equality index over an ordered tuple of property keys for one label.
#[derive(Debug, Clone)]
pub struct EqualityIndex {
    def: IndexDef,
    map: HashMap<Vec<Value>, BTreeSet<NodeId>>,
}

impl EqualityIndex {
    fn new(def: IndexDef) -> Self {
        Self {
            def,
            map: HashMap::new(),
        }
    }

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

    fn insert_node(&mut self, node: &NodeRecord) {
        if !node.labels.contains(&self.def.label_id) {
            return;
        }
        if let Some(key) = extract_key(&self.def.property_keys, &node.properties) {
            self.map.entry(key).or_default().insert(node.id);
        }
    }

    fn remove_node(&mut self, node: &NodeRecord) {
        if !node.labels.contains(&self.def.label_id) {
            return;
        }
        if let Some(key) = extract_key(&self.def.property_keys, &node.properties)
            && let Some(set) = self.map.get_mut(&key)
        {
            set.remove(&node.id);
            if set.is_empty() {
                self.map.remove(&key);
            }
        }
    }
}

/// Ordered range index (backed by `BTreeMap`) over one or more property keys for one label.
///
/// Supports exact lookups, composite prefix lookups, and ordered range scans.
#[derive(Debug, Clone)]
pub struct RangeIndex {
    def: IndexDef,
    tree: BTreeMap<Vec<Value>, BTreeSet<NodeId>>,
}

impl RangeIndex {
    fn new(def: IndexDef) -> Self {
        Self {
            def,
            tree: BTreeMap::new(),
        }
    }

    /// Index definition this structure implements.
    #[must_use]
    pub const fn def(&self) -> &IndexDef {
        &self.def
    }

    /// Nodes whose indexed property tuple equals `key` exactly.
    #[must_use]
    pub fn lookup(&self, key: &[Value]) -> Vec<NodeId> {
        self.tree
            .get(key)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Nodes whose leading indexed properties match `prefix`.
    #[must_use]
    pub fn lookup_prefix(&self, prefix: &[Value]) -> Vec<NodeId> {
        let mut found = BTreeSet::new();
        for (k, ids) in &self.tree {
            if k.len() >= prefix.len() && k[..prefix.len()] == *prefix {
                found.extend(ids.iter().copied());
            }
        }
        found.into_iter().collect()
    }

    /// Ordered range scan over the leading indexed property key.
    ///
    /// Numeric bounds (`Value::Int` / `Value::Float`) scan both integer and float domains so
    /// cross-type comparisons such as `age > 20.5` or `age > 20` never miss matching values.
    #[must_use]
    pub fn lookup_range(&self, lower: Bound<&Value>, upper: Bound<&Value>) -> Vec<NodeId> {
        let bound_val = bound_value(lower).or_else(|| bound_value(upper));
        let mut out = BTreeSet::new();
        if matches!(bound_val, Some(Value::Int(_) | Value::Float(_))) {
            self.scan_numeric_domain(lower, upper, &mut out);
        } else {
            self.scan_same_type(lower, upper, &mut out);
        }
        out.into_iter().collect()
    }

    /// Number of distinct indexed key tuples.
    #[must_use]
    pub fn distinct_keys(&self) -> u64 {
        self.tree.len() as u64
    }

    fn scan_same_type(
        &self,
        lower: Bound<&Value>,
        upper: Bound<&Value>,
        out: &mut BTreeSet<NodeId>,
    ) {
        let Some(rank) = bound_value(lower)
            .or_else(|| bound_value(upper))
            .map(Value::type_rank)
        else {
            for ids in self.tree.values() {
                out.extend(ids.iter().copied());
            }
            return;
        };
        for (k, ids) in &self.tree {
            let Some(first) = k.first() else { continue };
            if first.type_rank() != rank {
                continue;
            }
            if matches_bound(first, lower, upper, Value::total_cmp) {
                out.extend(ids.iter().copied());
            }
        }
    }

    fn scan_numeric_domain(
        &self,
        lower: Bound<&Value>,
        upper: Bound<&Value>,
        out: &mut BTreeSet<NodeId>,
    ) {
        // Because Value orders all Int keys contiguously before all Float keys,
        // scanning every key with rank Int or Float preserves exact cross-type math
        // without floating-point precision loss past 2^53.
        let int_lo = vec![Value::Int(i64::MIN)];
        let float_hi_marker = vec![Value::String(std::sync::Arc::from(""))];
        let slice = self.tree.range::<[Value], _>((
            Bound::Included(int_lo.as_slice()),
            Bound::Excluded(float_hi_marker.as_slice()),
        ));
        for (k, ids) in slice {
            let Some(first) = k.first() else { continue };
            if !matches!(first, Value::Int(_) | Value::Float(_)) {
                continue;
            }
            if matches_bound(first, lower, upper, numeric_cmp_exact) {
                out.extend(ids.iter().copied());
            }
        }
    }

    fn insert_node(&mut self, node: &NodeRecord) {
        if !node.labels.contains(&self.def.label_id) {
            return;
        }
        if let Some(key) = extract_key(&self.def.property_keys, &node.properties) {
            self.tree.entry(key).or_default().insert(node.id);
        }
    }

    fn remove_node(&mut self, node: &NodeRecord) {
        if !node.labels.contains(&self.def.label_id) {
            return;
        }
        if let Some(key) = extract_key(&self.def.property_keys, &node.properties)
            && let Some(set) = self.tree.get_mut(&key)
        {
            set.remove(&node.id);
            if set.is_empty() {
                self.tree.remove(&key);
            }
        }
    }
}

/// Per-index statistics used by cardinality estimation and `SHOW INDEXES`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexStats {
    /// Index name.
    pub index: String,
    /// Live nodes carrying the indexed label.
    pub label_count: u64,
    /// Distinct indexed key tuples.
    pub distinct_keys: u64,
}

/// All secondary indexes, label/edge-type indexes, and schema constraints.
#[derive(Debug, Default, Clone)]
pub struct IndexSet {
    labels: LabelIndex,
    edge_types: EdgeTypeIndex,
    equality: Vec<EqualityIndex>,
    ranges: Vec<RangeIndex>,
    defs: Vec<IndexDef>,
    constraints: Vec<ConstraintDef>,
}

impl IndexSet {
    /// Rebuilds the label index, edge-type index, and every equality/range index in `defs`
    /// from `storage`.
    ///
    /// # Errors
    /// Propagates storage read errors, and returns [`ErgoError::InvalidInput`] when a
    /// unique index finds duplicate key tuples.
    pub fn rebuild(storage: &dyn StorageBackend, defs: &[IndexDef]) -> Result<Self> {
        Self::rebuild_with_constraints(storage, defs, &[])
    }

    /// Rebuilds all indexes and validates all `constraints` against `storage`.
    ///
    /// # Errors
    /// Propagates storage errors and returns [`ErgoError::InvalidInput`] on any unique or
    /// required-property constraint violation.
    pub fn rebuild_with_constraints(
        storage: &dyn StorageBackend,
        defs: &[IndexDef],
        constraints: &[ConstraintDef],
    ) -> Result<Self> {
        let mut set = Self {
            labels: build_labels(storage)?,
            edge_types: build_edge_types(storage)?,
            equality: Vec::new(),
            ranges: Vec::new(),
            defs: defs.to_vec(),
            constraints: constraints.to_vec(),
        };
        for def in defs {
            match def.kind {
                IndexKind::Hash => set.equality.push(build_equality(storage, def.clone())?),
                IndexKind::BTree | IndexKind::Composite => {
                    set.equality.push(build_equality(storage, def.clone())?);
                    set.ranges.push(build_range(storage, def.clone())?);
                }
                _ => {}
            }
        }
        for c in constraints {
            validate_constraint_full(storage, c)?;
        }
        Ok(set)
    }

    /// Label membership index.
    #[must_use]
    pub const fn labels(&self) -> &LabelIndex {
        &self.labels
    }

    /// Relationship type membership index.
    #[must_use]
    pub const fn edge_types(&self) -> &EdgeTypeIndex {
        &self.edge_types
    }

    /// Index definitions this set was built from.
    #[must_use]
    pub fn defs(&self) -> &[IndexDef] {
        &self.defs
    }

    /// Active schema constraints.
    #[must_use]
    pub fn constraints(&self) -> &[ConstraintDef] {
        &self.constraints
    }

    /// Equality index by name, if it exists.
    #[must_use]
    pub fn equality_by_name(&self, name: &str) -> Option<&EqualityIndex> {
        self.equality.iter().find(|i| i.def.name == name)
    }

    /// Equality index covering `label` and exactly the ordered `keys`.
    #[must_use]
    pub fn equality_for(&self, label: LabelId, keys: &[PropKeyId]) -> Option<&EqualityIndex> {
        self.equality
            .iter()
            .find(|i| i.def.label_id == label && i.def.property_keys == keys)
    }

    /// Ordered range index by name, if it exists.
    #[must_use]
    pub fn range_by_name(&self, name: &str) -> Option<&RangeIndex> {
        self.ranges.iter().find(|i| i.def.name == name)
    }

    /// Ordered range index whose leading property key matches `(label, key)`.
    #[must_use]
    pub fn range_for(&self, label: LabelId, key: PropKeyId) -> Option<&RangeIndex> {
        self.ranges
            .iter()
            .find(|i| i.def.label_id == label && i.def.property_keys.first() == Some(&key))
    }

    /// Statistics for every active equality/range index.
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

    /// Registers and builds a new index from `storage`, rejecting duplicate names or unique
    /// violations.
    ///
    /// # Errors
    /// Returns [`ErgoError::InvalidInput`] on duplicate index name or unique violation.
    pub fn add_index(&mut self, storage: &dyn StorageBackend, def: IndexDef) -> Result<()> {
        if self.defs.iter().any(|d| d.name == def.name) {
            return Err(ErgoError::InvalidInput(format!(
                "index '{}' already exists",
                def.name
            )));
        }
        match def.kind {
            IndexKind::Hash => {
                let eq = build_equality(storage, def.clone())?;
                self.equality.push(eq);
            }
            IndexKind::BTree | IndexKind::Composite => {
                let eq = build_equality(storage, def.clone())?;
                let range = build_range(storage, def.clone())?;
                self.equality.push(eq);
                self.ranges.push(range);
            }
            _ => {}
        }
        self.defs.push(def);
        Ok(())
    }

    /// Removes an index definition and its in-memory structures by name.
    ///
    /// # Errors
    /// Returns [`ErgoError::InvalidInput`] if no index named `name` exists.
    pub fn drop_index(&mut self, name: &str) -> Result<IndexDef> {
        let Some(pos) = self.defs.iter().position(|d| d.name == name) else {
            return Err(ErgoError::InvalidInput(format!("index '{name}' not found")));
        };
        let removed = self.defs.remove(pos);
        self.equality.retain(|i| i.def.name != name);
        self.ranges.retain(|i| i.def.name != name);
        Ok(removed)
    }

    /// Adds a schema constraint after validating all existing nodes in `storage`.
    ///
    /// # Errors
    /// Returns [`ErgoError::InvalidInput`] if existing data violates the constraint.
    pub fn add_constraint(
        &mut self,
        storage: &dyn StorageBackend,
        constraint: ConstraintDef,
    ) -> Result<()> {
        validate_constraint_full(storage, &constraint)?;
        self.constraints.push(constraint);
        Ok(())
    }

    /// Validates unique indexes and schema constraints for a proposed node insertion or update.
    ///
    /// Pass `exclude = Some(node.id)` when validating an update to an existing node.
    ///
    /// # Errors
    /// Returns [`ErgoError::InvalidInput`] on any uniqueness or required-property violation.
    pub fn validate_node(
        &self,
        storage: &dyn StorageBackend,
        exclude: Option<NodeId>,
        labels: &[LabelId],
        props: &BTreeMap<PropKeyId, Value>,
    ) -> Result<()> {
        for eq in &self.equality {
            if !eq.def.unique || !labels.contains(&eq.def.label_id) {
                continue;
            }
            if let Some(key) = extract_key(&eq.def.property_keys, props) {
                let hits = eq.lookup(&key);
                if hits.iter().any(|id| Some(*id) != exclude) {
                    return Err(ErgoError::InvalidInput(format!(
                        "unique index '{}' violated",
                        eq.def.name
                    )));
                }
            }
        }
        for c in &self.constraints {
            match c {
                ConstraintDef::RequiredProperty {
                    name,
                    label_id,
                    property_key,
                } => {
                    if labels.contains(label_id)
                        && !props
                            .get(property_key)
                            .is_some_and(|v| !matches!(v, Value::Null))
                    {
                        return Err(ErgoError::InvalidInput(format!(
                            "required-property constraint '{name}' violated"
                        )));
                    }
                }
                ConstraintDef::Unique {
                    name,
                    label_id,
                    property_keys,
                } => {
                    if !labels.contains(label_id) {
                        continue;
                    }
                    let Some(key) = extract_key(property_keys, props) else {
                        continue;
                    };
                    for id in self.labels.nodes(*label_id) {
                        if Some(id) == exclude {
                            continue;
                        }
                        if let Some(other) = storage.get_node(id)?
                            && extract_key(property_keys, &other.properties).as_deref()
                                == Some(key.as_slice())
                        {
                            return Err(ErgoError::InvalidInput(format!(
                                "unique constraint '{name}' violated"
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Updates all indexes after inserting `node` into storage.
    pub fn on_node_inserted(&mut self, node: &NodeRecord) {
        self.labels.insert(node);
        for eq in &mut self.equality {
            eq.insert_node(node);
        }
        for range in &mut self.ranges {
            range.insert_node(node);
        }
    }

    /// Updates all indexes after updating `old` to `new` in storage.
    pub fn on_node_updated(&mut self, old: &NodeRecord, new: &NodeRecord) {
        self.on_node_deleted(old);
        self.on_node_inserted(new);
    }

    /// Updates all indexes after deleting `old` from storage.
    pub fn on_node_deleted(&mut self, old: &NodeRecord) {
        self.labels.remove(old);
        for eq in &mut self.equality {
            eq.remove_node(old);
        }
        for range in &mut self.ranges {
            range.remove_node(old);
        }
    }

    /// Updates the edge-type index after inserting `edge`.
    pub fn on_edge_inserted(&mut self, edge: &EdgeRecord) {
        self.edge_types.insert(edge);
    }

    /// Updates the edge-type index after deleting `old`.
    pub fn on_edge_deleted(&mut self, old: &EdgeRecord) {
        self.edge_types.remove(old);
    }

    /// Compares every index against a fresh build from storage. Returns human-readable
    /// discrepancies; an empty vector means all indexes are consistent.
    ///
    /// # Errors
    /// Propagates storage read errors.
    pub fn verify(&self, storage: &dyn StorageBackend) -> Result<Vec<String>> {
        let mut issues = Vec::new();
        let fresh = Self::rebuild(storage, &self.defs)?;
        if fresh.labels != self.labels {
            issues.push("label index differs from storage".to_owned());
        }
        if fresh.edge_types != self.edge_types {
            issues.push("edge-type index differs from storage".to_owned());
        }
        for mine in &self.equality {
            match fresh.equality_by_name(&mine.def.name) {
                Some(theirs) if theirs.map == mine.map => {}
                Some(_) => issues.push(format!("index '{}' differs from storage", mine.def.name)),
                None => issues.push(format!("index '{}' missing after rebuild", mine.def.name)),
            }
        }
        for mine in &self.ranges {
            match fresh.range_by_name(&mine.def.name) {
                Some(theirs) if theirs.tree == mine.tree => {}
                Some(_) => issues.push(format!(
                    "range index '{}' differs from storage",
                    mine.def.name
                )),
                None => issues.push(format!(
                    "range index '{}' missing after rebuild",
                    mine.def.name
                )),
            }
        }
        Ok(issues)
    }
}

fn extract_key(keys: &[PropKeyId], props: &BTreeMap<PropKeyId, Value>) -> Option<Vec<Value>> {
    keys.iter()
        .map(|k| props.get(k).filter(|v| !matches!(v, Value::Null)).cloned())
        .collect()
}

fn build_labels(storage: &dyn StorageBackend) -> Result<LabelIndex> {
    let mut idx = LabelIndex::default();
    for id in storage.all_node_ids()? {
        if let Some(node) = storage.get_node(id)? {
            idx.insert(&node);
        }
    }
    Ok(idx)
}

fn build_edge_types(storage: &dyn StorageBackend) -> Result<EdgeTypeIndex> {
    let mut idx = EdgeTypeIndex::default();
    for id in storage.all_edge_ids()? {
        if let Some(edge) = storage.get_edge(id)? {
            idx.insert(&edge);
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
        let Some(key) = extract_key(&def.property_keys, &node.properties) else {
            continue;
        };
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

fn build_range(storage: &dyn StorageBackend, def: IndexDef) -> Result<RangeIndex> {
    let mut idx = RangeIndex::new(def.clone());
    for id in storage.all_node_ids()? {
        let Some(node) = storage.get_node(id)? else {
            continue;
        };
        if !node.labels.contains(&def.label_id) {
            continue;
        }
        let Some(key) = extract_key(&def.property_keys, &node.properties) else {
            continue;
        };
        let entry = idx.tree.entry(key).or_default();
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

fn validate_constraint_full(storage: &dyn StorageBackend, c: &ConstraintDef) -> Result<()> {
    match c {
        ConstraintDef::RequiredProperty {
            name,
            label_id,
            property_key,
        } => {
            for id in storage.all_node_ids()? {
                let Some(node) = storage.get_node(id)? else {
                    continue;
                };
                if node.labels.contains(label_id)
                    && !node
                        .properties
                        .get(property_key)
                        .is_some_and(|v| !matches!(v, Value::Null))
                {
                    return Err(ErgoError::InvalidInput(format!(
                        "required-property constraint '{name}' violated by node {}",
                        node.id
                    )));
                }
            }
            Ok(())
        }
        ConstraintDef::Unique {
            name,
            label_id,
            property_keys,
        } => {
            let mut seen: BTreeSet<Vec<Value>> = BTreeSet::new();
            for id in storage.all_node_ids()? {
                let Some(node) = storage.get_node(id)? else {
                    continue;
                };
                if !node.labels.contains(label_id) {
                    continue;
                }
                let Some(key) = extract_key(property_keys, &node.properties) else {
                    continue;
                };
                if !seen.insert(key) {
                    return Err(ErgoError::InvalidInput(format!(
                        "unique constraint '{name}' violated by node {}",
                        node.id
                    )));
                }
            }
            Ok(())
        }
    }
}

fn bound_value(b: Bound<&Value>) -> Option<&Value> {
    match b {
        Bound::Included(v) | Bound::Excluded(v) => Some(v),
        Bound::Unbounded => None,
    }
}

fn matches_bound(
    val: &Value,
    lower: Bound<&Value>,
    upper: Bound<&Value>,
    cmp: fn(&Value, &Value) -> std::cmp::Ordering,
) -> bool {
    let lo_ok = match lower {
        Bound::Unbounded => true,
        Bound::Included(b) => cmp(val, b) != std::cmp::Ordering::Less,
        Bound::Excluded(b) => cmp(val, b) == std::cmp::Ordering::Greater,
    };
    let hi_ok = match upper {
        Bound::Unbounded => true,
        Bound::Included(b) => cmp(val, b) != std::cmp::Ordering::Greater,
        Bound::Excluded(b) => cmp(val, b) == std::cmp::Ordering::Less,
    };
    lo_ok && hi_ok
}

fn numeric_cmp_exact(l: &Value, r: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => a.cmp(b),
        (Value::Float(a), Value::Float(b)) => {
            if a.is_nan() && b.is_nan() {
                Ordering::Equal
            } else if a.is_nan() {
                Ordering::Greater
            } else if b.is_nan() {
                Ordering::Less
            } else if *a == 0.0 && *b == 0.0 {
                Ordering::Equal
            } else {
                a.total_cmp(b)
            }
        }
        (Value::Int(a), Value::Float(b)) => cmp_i64_f64(*a, *b),
        (Value::Float(a), Value::Int(b)) => cmp_i64_f64(*b, *a).reverse(),
        _ => l.total_cmp(r),
    }
}

/// Exact comparison between `i64` and `f64` with zero precision loss above `2^53`.
fn cmp_i64_f64(i: i64, f: f64) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if f.is_nan() {
        return Ordering::Less;
    }
    if f >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    if f < -9_223_372_036_854_775_808.0 {
        return Ordering::Greater;
    }
    let trunc = f.trunc();
    let fi = trunc as i64;
    match i.cmp(&fi) {
        Ordering::Equal => {
            if f > trunc {
                Ordering::Less
            } else if f < trunc {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
        other => other,
    }
}
