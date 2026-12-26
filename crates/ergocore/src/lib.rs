//! Core graph model, native value system, errors, configuration, and shared traits for ErgoDB.

pub mod config;
pub mod error;
pub mod graph;
pub mod id;
pub mod schema;
pub mod span;
pub mod stats;
pub mod value;

pub use config::{
    DEFAULT_BUFFER_POOL_PAGES, DEFAULT_MAX_FRAME_PAYLOAD_BYTES, DEFAULT_MAX_PATH_HOPS,
    DEFAULT_MAX_QUERY_MEMORY_BYTES, DEFAULT_PAGE_SIZE, DEFAULT_QUERY_TIMEOUT_MS,
    DEFAULT_WAL_SEGMENT_BYTES, DbConfig, DurabilityPolicy, SUPPORTED_PAGE_SIZES, StorageMode,
};
pub use error::{ErgoError, ErrorCode, Result};
pub use graph::{
    DeleteMode, Direction, EdgePatch, EdgeRecord, EntityMeta, GraphSnapshotView, NodePatch,
    NodeRecord,
};
pub use id::{
    EdgeId, LabelId, Lsn, NONE_U32, NONE_U64, NodeId, PageId, PropKeyId, PropertyId, RelTypeId,
    TxnId,
};
pub use schema::{ConstraintDef, IndexDef, IndexKind, PropertySpec, SchemaSnapshot, ValueType};
pub use span::SourceSpan;
pub use stats::{BufferPoolStats, CompactionReport, IntegrityIssue, IntegrityReport, StorageStats};
pub use value::{MAX_ENCODED_VALUE_BYTES, MAX_VALUE_DEPTH, Value};
