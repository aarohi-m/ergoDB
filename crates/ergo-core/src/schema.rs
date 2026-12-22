//! Schema, index, and constraint metadata types shared across crates.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::id::{LabelId, PropKeyId, RelTypeId};

/// Logical property value type used in optional schema validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    /// Null value.
    Null,
    /// Boolean value.
    Bool,
    /// Signed 64-bit integer.
    Int,
    /// 64-bit floating-point number.
    Float,
    /// UTF-8 string.
    String,
    /// Raw bytes.
    Bytes,
    /// Calendar date.
    Date,
    /// UTC timestamp.
    DateTime,
    /// Duration in nanoseconds.
    Duration,
    /// Heterogeneous list.
    List,
    /// String-keyed map.
    Map,
    /// Fixed-dimension `f32` vector.
    Vector,
}

/// Optional validation rule for a property on a label or relationship type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertySpec {
    /// Property key name.
    pub key: String,
    /// Expected logical value type, if constrained.
    pub value_type: Option<ValueType>,
    /// Whether the property must be present and non-null.
    pub required: bool,
}

/// Index implementation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexKind {
    /// Hash-based equality index.
    Hash,
    /// Ordered B+Tree range index.
    BTree,
    /// Composite multi-property B+Tree index.
    Composite,
    /// Vertex-centric adjacency index.
    VertexCentric,
    /// Full-text BM25 inverted index (Phase 8).
    FullText,
    /// Vector similarity index (Phase 8).
    Vector,
}

/// Persistent definition of a secondary index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexDef {
    /// Unique numeric index identifier.
    pub id: u64,
    /// User-facing unique index name.
    pub name: String,
    /// Target label ID.
    pub label_id: LabelId,
    /// Target label name.
    pub label: String,
    /// Ordered property key IDs covered by this index.
    pub property_keys: Vec<PropKeyId>,
    /// Ordered property key names.
    pub property_names: Vec<String>,
    /// Index kind.
    pub kind: IndexKind,
    /// Whether uniqueness is enforced on indexed key tuples.
    pub unique: bool,
}

/// Schema-level constraint definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConstraintDef {
    /// Unique property tuple constraint on a node label.
    Unique {
        /// Constraint name.
        name: String,
        /// Target label ID.
        label_id: LabelId,
        /// Property keys forming the unique key.
        property_keys: Vec<PropKeyId>,
    },
    /// Required non-null property constraint on a node label.
    RequiredProperty {
        /// Constraint name.
        name: String,
        /// Target label ID.
        label_id: LabelId,
        /// Required property key.
        property_key: PropKeyId,
    },
}

/// Snapshot of catalog names, indexes, and constraints.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaSnapshot {
    /// Label ID -> name mapping.
    pub labels: BTreeMap<LabelId, String>,
    /// Relationship type ID -> name mapping.
    pub rel_types: BTreeMap<RelTypeId, String>,
    /// Property key ID -> name mapping.
    pub prop_keys: BTreeMap<PropKeyId, String>,
    /// Defined secondary indexes.
    pub indexes: Vec<IndexDef>,
    /// Defined constraints.
    pub constraints: Vec<ConstraintDef>,
}
