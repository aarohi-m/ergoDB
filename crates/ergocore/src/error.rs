//! Structured error types and machine-readable error codes for ErgoDB.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::id::{EdgeId, NodeId, PageId};
use crate::span::SourceSpan;

/// Stable machine-readable error code shared across engine, server, and CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// Requested node does not exist.
    NodeNotFound,
    /// Requested edge does not exist.
    EdgeNotFound,
    /// Duplicate entity ID insertion attempted.
    DuplicateId,
    /// Edge references a missing node endpoint.
    ReferentialIntegrity,
    /// Node deletion rejected under `DeleteMode::Restrict` because incident edges exist.
    NodeHasEdges,
    /// On-disk corruption or checksum mismatch detected.
    Corruption,
    /// Incompatible binary file format version detected.
    FormatVersionMismatch,
    /// Data directory is already locked by another open handle or process.
    DatabaseLocked,
    /// Write operation attempted against a read-only handle.
    ReadOnly,
    /// Invalid configuration parameter.
    InvalidConfig,
    /// Invalid value encoding, depth, or type constraint.
    InvalidValue,
    /// Invalid caller input or unsupported algorithm parameter.
    InvalidInput,
    /// Underlying filesystem I/O failure.
    IoError,
    /// Hard capacity or resource limit exceeded (e.g. all buffer pool frames pinned).
    CapacityExceeded,
    /// ErgoQL syntax error.
    SyntaxError,
    /// Semantic validation error.
    SemanticError,
    /// Write-write conflict detected during snapshot commit validation.
    WriteConflict,
    /// Transaction exceeded its configured timeout.
    TxnTimeout,
    /// Query was cancelled cooperatively.
    Cancelled,
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::NodeNotFound => "NODE_NOT_FOUND",
            Self::EdgeNotFound => "EDGE_NOT_FOUND",
            Self::DuplicateId => "DUPLICATE_ID",
            Self::ReferentialIntegrity => "REFERENTIAL_INTEGRITY",
            Self::NodeHasEdges => "NODE_HAS_EDGES",
            Self::Corruption => "CORRUPTION",
            Self::FormatVersionMismatch => "FORMAT_VERSION_MISMATCH",
            Self::DatabaseLocked => "DATABASE_LOCKED",
            Self::ReadOnly => "READ_ONLY",
            Self::InvalidConfig => "INVALID_CONFIG",
            Self::InvalidValue => "INVALID_VALUE",
            Self::InvalidInput => "INVALID_INPUT",
            Self::IoError => "IO_ERROR",
            Self::CapacityExceeded => "CAPACITY_EXCEEDED",
            Self::SyntaxError => "SYNTAX_ERROR",
            Self::SemanticError => "SEMANTIC_ERROR",
            Self::WriteConflict => "WRITE_CONFLICT",
            Self::TxnTimeout => "TXN_TIMEOUT",
            Self::Cancelled => "CANCELLED",
        };
        f.write_str(s)
    }
}

/// Primary error type returned by ErgoDB crates.
#[derive(Debug, Error)]
pub enum ErgoError {
    /// Node was not found.
    #[error("node {0} not found")]
    NodeNotFound(NodeId),

    /// Edge was not found.
    #[error("edge {0} not found")]
    EdgeNotFound(EdgeId),

    /// Attempted to insert a node with an ID that already exists.
    #[error("duplicate node id {0}")]
    DuplicateNodeId(NodeId),

    /// Attempted to insert an edge with an ID that already exists.
    #[error("duplicate edge id {0}")]
    DuplicateEdgeId(EdgeId),

    /// Edge endpoint does not refer to a live node.
    #[error("referential integrity violation: {0}")]
    ReferentialIntegrity(String),

    /// Restrict deletion rejected because node still has incident edges.
    #[error("node {0} cannot be deleted while it has incident edges (use detach delete)")]
    NodeHasEdges(NodeId),

    /// Checksum mismatch, invalid magic, or structural inconsistency.
    #[error("storage corruption detected: {0}")]
    Corruption(String),

    /// Specific page failed validation.
    #[error("corrupt page {page_id} in {file}: {reason}")]
    CorruptPage {
        /// Logical storage file name.
        file: String,
        /// Page index that failed validation.
        page_id: PageId,
        /// Human-readable cause.
        reason: String,
    },

    /// Binary format version does not match supported version.
    #[error("unsupported format version {found} for {artifact} (supported: {supported})")]
    FormatVersionMismatch {
        /// Artifact name (e.g. `manifest`, `page`, `catalog`).
        artifact: String,
        /// Version found on disk.
        found: u16,
        /// Version supported by this build.
        supported: u16,
    },

    /// Exclusive directory lock could not be acquired.
    #[error("database directory '{0}' is already locked by another handle or process")]
    DatabaseLocked(String),

    /// Mutation rejected on a read-only database or transaction.
    #[error("write operation rejected in read-only mode")]
    ReadOnly,

    /// Invalid configuration setting.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// Invalid value or encoding limit violation.
    #[error("invalid value: {0}")]
    InvalidValue(String),

    /// Invalid user input or unsupported argument.
    #[error("invalid input: {0}")]
    InvalidInput(String),

    /// Filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Resource or capacity limit reached.
    #[error("capacity exceeded: {0}")]
    CapacityExceeded(String),

    /// ErgoQL syntax failure with optional source span.
    #[error("syntax error: {message}")]
    Syntax {
        /// Error message.
        message: String,
        /// Location inside query string.
        span: Option<SourceSpan>,
    },

    /// Semantic analysis failure with optional source span.
    #[error("semantic error: {message}")]
    Semantic {
        /// Error message.
        message: String,
        /// Location inside query string.
        span: Option<SourceSpan>,
    },

    /// Optimistic write-write conflict on commit.
    #[error("write conflict: {0}")]
    WriteConflict(String),

    /// Transaction timeout exceeded.
    #[error("transaction timed out after {0} ms")]
    TxnTimeout(u64),

    /// Execution cancelled cooperatively.
    #[error("operation cancelled")]
    Cancelled,
}

impl ErgoError {
    /// Returns the stable machine-readable error code for this error.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::NodeNotFound(_) => ErrorCode::NodeNotFound,
            Self::EdgeNotFound(_) => ErrorCode::EdgeNotFound,
            Self::DuplicateNodeId(_) | Self::DuplicateEdgeId(_) => ErrorCode::DuplicateId,
            Self::ReferentialIntegrity(_) => ErrorCode::ReferentialIntegrity,
            Self::NodeHasEdges(_) => ErrorCode::NodeHasEdges,
            Self::Corruption(_) | Self::CorruptPage { .. } => ErrorCode::Corruption,
            Self::FormatVersionMismatch { .. } => ErrorCode::FormatVersionMismatch,
            Self::DatabaseLocked(_) => ErrorCode::DatabaseLocked,
            Self::ReadOnly => ErrorCode::ReadOnly,
            Self::InvalidConfig(_) => ErrorCode::InvalidConfig,
            Self::InvalidValue(_) => ErrorCode::InvalidValue,
            Self::InvalidInput(_) => ErrorCode::InvalidInput,
            Self::Io(_) => ErrorCode::IoError,
            Self::CapacityExceeded(_) => ErrorCode::CapacityExceeded,
            Self::Syntax { .. } => ErrorCode::SyntaxError,
            Self::Semantic { .. } => ErrorCode::SemanticError,
            Self::WriteConflict(_) => ErrorCode::WriteConflict,
            Self::TxnTimeout(_) => ErrorCode::TxnTimeout,
            Self::Cancelled => ErrorCode::Cancelled,
        }
    }

    /// Returns the associated query source span, if present.
    #[must_use]
    pub const fn span(&self) -> Option<SourceSpan> {
        match self {
            Self::Syntax { span, .. } | Self::Semantic { span, .. } => *span,
            _ => None,
        }
    }
}

/// Convenience result alias using [`ErgoError`].
pub type Result<T> = std::result::Result<T, ErgoError>;
