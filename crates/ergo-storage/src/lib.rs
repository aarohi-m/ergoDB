//! Native paged persistent and in-memory storage engine for ErgoDB.
//!
//! Both [`InMemoryStorage`] and [`PagedStorage`] implement [`StorageBackend`], ensuring
//! identical logical semantics across temporary and durable modes.

pub mod buffer_pool;
pub mod catalog_store;
pub mod codec;
pub mod compaction;
pub mod edge_store;
pub mod in_memory;
pub mod integrity;
pub mod lock;
pub mod manifest;
pub mod node_store;
pub mod page;
pub mod paged;
pub mod pager;
pub mod prop_store;
pub mod traits;

pub use in_memory::InMemoryStorage;
pub use paged::PagedStorage;
pub use traits::StorageBackend;
