# Changelog

All notable changes to ErgoDB will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases will follow Semantic Versioning once the first crate is published.

## [Unreleased]

### Added
- Phase 2: Cargo workspace (`Cargo.toml`, `Cargo.lock`) with Rust 2024 edition and `unsafe_code = "forbid"`.
- Phase 2: `ergo-core` crate — typed IDs, native 12-variant `Value` (canonical `Eq`/`Ord`/`Hash`, bounded binary codec), graph entities & patches, `GraphSnapshotView`, `ErgoError`/`ErrorCode`, `SourceSpan`, `DbConfig`, schema & telemetry types, plus unit/proptest suite.
- Phase 2: `ergo-storage` crate — `StorageBackend` trait, `InMemoryStorage`, `PagedStorage` (`LOCK`, atomic 126-byte CRC32 `manifest`, `nodes.dat`, `edges.dat`, `properties.dat`, `indexes/catalog.dat`), Clock-eviction shared buffer pool, doubly-linked outgoing/incoming edge adjacency chains, slotted + chained overflow property pages with deterministic `(crc32, len)` ref-counted dedup, `verify_integrity()`, and `compact()`, plus contract, corruption, cross-process locking, and reference-model `proptest` suites.
- Phase 1 foundation: `.gitignore`, `.editorconfig`, `rustfmt.toml`, `clippy.toml`, and `ergodb.example.toml`.
- Repository documentation: `README.md`, `ARCHITECTURE.md`, `IMPLEMENTATION_PLAN.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `CHANGELOG.md`.
- Design specifications under `docs/`: `ergoql.md`, `storage-format.md`, `transactions.md`, `api.md`, `benchmarks.md`, and `replication-design.md` (draft RFC).
- Initial audit recorded: repository (`aarohi-m/ergoDB`) started empty locally and on `origin`.
