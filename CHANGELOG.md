# Changelog

All notable changes to ErgoDB will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases will follow Semantic Versioning once the first crate is published.

## [Unreleased]

### Fixed & Added (Phase 4 Audit & Completion)
- Restored `crates/ergocore` -> `crates/ergo-core` and added missing `Cargo.toml` manifests + workspace entries for `ergo-index`, `ergo-parser`, `ergo-planner`, and `ergo-executor`.
- Implemented missing `ergo-parser::lexer` (comments, escapes, `\u{...}`, `..`, floats, `$param`, UTF-8 spans, sorted keyword lookup with guard test), fixed `ast.rs` compile errors (duplicate `mode` field, `Statementbody` typo, missing docs), and fixed `parser.rs` bugs (double-headed `<-[...]->` rejection, keyword property keys, multi-label `:A:B`, multi-hop, var-length paths, `OPTIONAL MATCH`, `CREATE`/`SET`/`REMOVE`/`[DETACH] DELETE`, `DROP INDEX`, `SHOW`, `BEGIN`/`COMMIT`/`ROLLBACK`, `IN`/`STARTS WITH`/`ENDS WITH`/`CONTAINS`, list/map literals, function/aggregate calls).
- Expanded `ergo-index` with `EdgeTypeIndex`, ordered `RangeIndex` (exact `i64`/`f64` cross-type range scans + composite prefix), `ConstraintDef::Unique`/`RequiredProperty` validation, incremental insert/update/delete maintenance, `add_index`/`drop_index`, and extended `verify()`.
- Fixed and expanded `ergo-planner` & `ergo-executor`: clean `Empty` short-circuiting, no double-counted index selectivity, `RangeSeek`, `VarLenExpand`, `Optional`, `Aggregate` (with mixed column order), `execute_mut` CRUD, `PlanCache`, bool/float/string/`IS NULL` constant folding, short-circuit `AND`/`OR`, exact `i64`/`f64` comparisons & canonical `Int`/`Float` `DISTINCT`/`GROUP BY`, `LabelIndex`-backed `NodeScan`, `EXPLAIN` without required params, `PROFILE` real `storage_accesses`/`index_used`, and fixed 3 stale-index `e2e_tests.rs` fixtures plus added `phase4_edge_cases.rs` (**43/43** workspace tests passing).

### Added
- Phase 6: `studio/` (**ErgoDB Web & ErgoStudio**) — Next.js 15 static-export frontend featuring a component-heavy landing page at `/` (interactive topology canvas, `ERGP`/`ERGW` byte-layout inspector, crash recovery stepper, ErgoQL showcase with `/studio/?q=` deep-link handoff, filterable 15-phase roadmap, zero fabricated benchmarks) and the 10-screen ErgoStudio workbench at `/studio/` with white/obsidian editorial theme, local Geist/Geist Mono fonts, React Bits–inspired motion primitives, shadcn/ui/Radix components, offline self-hosted Monaco ErgoQL editor (`ergo-light` theme + UTF-8→UTF-16 error markers), Sigma.js v3 WebGL graph canvas + Property Inspector, Recharts live telemetry charts, accessible `Ctrl+K` command palette, and updated Playwright smoke tests.
- Workspace UI skills under `.agents/skills/` (`ui-visual-craft`, `component-heavy-composition`, `motion-and-microinteractions`, `graph-and-data-viz-ui`).
- Phase 3: `ergo-transaction` crate — `TxnId`/`Lsn` segmented CRC32-framed WAL (`wal_<seg:016x>.log`), `CheckpointMeta` (`ERCK` v1), durability policies (`Sync`/`BatchSync`/`None`), no-steal write-set buffering, MVCC `VersionStore` Snapshot Isolation with GC, First-Committer-Wins `ConflictTracker`, read-only & timeout enforcement, `PreCommitValidator` / `CommitListener` / `RecoveryTarget` / `TxnApplier` hooks, `recover_wal` with torn-tail truncation and version-mismatch protection, plus fault-injection and real subprocess `Child::kill()` crash-recovery tests.
- Phase 3 prerequisites: extended `ergo-core::GraphSnapshotView` (`all_edge_ids`, `get_node`, `get_edge`) and wired real `Lsn` stamping + `persist_checkpoint` into `ergo-storage`.
- Phase 2: Cargo workspace (`Cargo.toml`, `Cargo.lock`) with Rust 2024 edition and `unsafe_code = "forbid"`.
- Phase 2: `ergo-core` crate — typed IDs, native 12-variant `Value` (canonical `Eq`/`Ord`/`Hash`, bounded binary codec), graph entities & patches, `GraphSnapshotView`, `ErgoError`/`ErrorCode`, `SourceSpan`, `DbConfig`, schema & telemetry types, plus unit/proptest suite.
- Phase 2: `ergo-storage` crate — `StorageBackend` trait, `InMemoryStorage`, `PagedStorage` (`LOCK`, atomic 126-byte CRC32 `manifest`, `nodes.dat`, `edges.dat`, `properties.dat`, `indexes/catalog.dat`), Clock-eviction shared buffer pool, doubly-linked outgoing/incoming edge adjacency chains, slotted + chained overflow property pages with deterministic `(crc32, len)` ref-counted dedup, `verify_integrity()`, and `compact()`, plus contract, corruption, cross-process locking, and reference-model `proptest` suites.
- Phase 1 foundation: `.gitignore`, `.editorconfig`, `rustfmt.toml`, `clippy.toml`, and `ergodb.example.toml`.
- Repository documentation: `README.md`, `ARCHITECTURE.md`, `IMPLEMENTATION_PLAN.md`, `CONTRIBUTING.md`, `SECURITY.md`, and `CHANGELOG.md`.
- Design specifications under `docs/`: `ergoql.md`, `storage-format.md`, `transactions.md`, `api.md`, `benchmarks.md`, and `replication-design.md` (draft RFC).
- Initial audit recorded: repository (`aarohi-m/ergoDB`) started empty locally and on `origin`.
