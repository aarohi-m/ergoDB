//! Strongly typed identifiers for graph entities, metadata entries, pages, and transactions.
//!
//! Entity and catalog IDs start at `1`; raw value `0` is reserved as a sentinel for
//! "none" in compact fixed-size on-disk records. `PageId` is zero-based and uses `u64::MAX`
//! as its sentinel.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Sentinel raw value indicating absence for `u64` entity/transaction IDs.
pub const NONE_U64: u64 = 0;

/// Sentinel raw value indicating absence for `u32` catalog IDs.
pub const NONE_U32: u32 = 0;

macro_rules! define_u64_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl $name {
            /// Raw zero sentinel representing no ID.
            pub const NONE: Self = Self(NONE_U64);

            /// Returns `true` when this ID holds a non-sentinel value (`!= 0`).
            #[must_use]
            pub const fn is_valid(self) -> bool {
                self.0 != NONE_U64
            }

            /// Returns the underlying `u64`.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }

            /// Converts a raw on-disk `u64` (`0` -> `None`).
            #[must_use]
            pub const fn from_raw(raw: u64) -> Option<Self> {
                if raw == NONE_U64 {
                    None
                } else {
                    Some(Self(raw))
                }
            }

            /// Converts an `Option<Self>` to its raw on-disk `u64` (`None` -> `0`).
            #[must_use]
            pub const fn to_raw(value: Option<Self>) -> u64 {
                match value {
                    Some(id) => id.0,
                    None => NONE_U64,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

macro_rules! define_u32_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u32);

        impl $name {
            /// Raw zero sentinel representing no ID.
            pub const NONE: Self = Self(NONE_U32);

            /// Returns `true` when this ID holds a non-sentinel value (`!= 0`).
            #[must_use]
            pub const fn is_valid(self) -> bool {
                self.0 != NONE_U32
            }

            /// Returns the underlying `u32`.
            #[must_use]
            pub const fn get(self) -> u32 {
                self.0
            }

            /// Converts a raw on-disk `u32` (`0` -> `None`).
            #[must_use]
            pub const fn from_raw(raw: u32) -> Option<Self> {
                if raw == NONE_U32 {
                    None
                } else {
                    Some(Self(raw))
                }
            }

            /// Converts an `Option<Self>` to its raw on-disk `u32` (`None` -> `0`).
            #[must_use]
            pub const fn to_raw(value: Option<Self>) -> u32 {
                match value {
                    Some(id) => id.0,
                    None => NONE_U32,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

define_u64_id!(
    /// Stable unique identifier for a graph node.
    NodeId
);
define_u64_id!(
    /// Stable unique identifier for a directed graph relationship (edge).
    EdgeId
);
define_u64_id!(
    /// Identifier for a stored property payload or blob record.
    PropertyId
);
define_u64_id!(
    /// Monotonic transaction identifier.
    TxnId
);
define_u64_id!(
    /// Monotonic write-ahead log sequence number (LSN).
    Lsn
);

define_u32_id!(
    /// Interned identifier for a node label string.
    LabelId
);
define_u32_id!(
    /// Interned identifier for a relationship type string.
    RelTypeId
);
define_u32_id!(
    /// Interned identifier for a property key string.
    PropKeyId
);

/// Zero-based logical page number within a storage file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PageId(pub u64);

impl PageId {
    /// Sentinel value indicating no page (used for end-of-list links).
    pub const NONE: Self = Self(u64::MAX);

    /// Returns `true` when this page ID is not `PageId::NONE`.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.0 != u64::MAX
    }

    /// Returns the underlying zero-based page index.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Converts a raw on-disk page ID (`u64::MAX` -> `None`).
    #[must_use]
    pub const fn from_raw(raw: u64) -> Option<Self> {
        if raw == u64::MAX {
            None
        } else {
            Some(Self(raw))
        }
    }

    /// Converts an `Option<PageId>` to its raw on-disk `u64` (`None` -> `u64::MAX`).
    #[must_use]
    pub const fn to_raw(value: Option<Self>) -> u64 {
        match value {
            Some(id) => id.0,
            None => u64::MAX,
        }
    }
}

impl fmt::Display for PageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
