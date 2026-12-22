# ErgoDB Implementation Plan

This document tracks the gated, phase-by-phase execution of ErgoDB. Per repository workflow rules, **explicit user approval is required before starting each phase**, and every phase must pass end-to-end tests and edge-case checks before proceeding.

## Phase Status Summary

| Phase | Scope | Status | Gate |
| --- | --- | --- | --- |
| Phase 1 | Config, docs, and `.gitignore` (repository audit & foundation) | Complete | Awaiting approval for Phase 2 |
| Phase 2 | `Cargo.toml` workspace, `ergo-core`, `ergo-storage`, integrity/compaction & storage tests | Not started | User approval required |
| Phase 3 | `ergo-transaction`, WAL, checkpoints, snapshot isolation & subprocess crash-recovery tests | Not started | User approval required |
| Phase 4 | `ergo-index`, `ergo-parser`, `ergo-planner`, `ergo-executor`, ErgoQL & `EXPLAIN`/`PROFILE` | Not started | User approval required |
| Phase 5 | `ergo-sdk`, `ergo-server` (REST/WS/OpenAPI), `ergo-cli` (ErgoShell + Ratatui monitor) | Not started | User approval required |
| Phase 6 | `studio/` (ErgoStudio Next.js + Monaco + Sigma.js + Recharts + Playwright E2E) | Not started | User approval required |
| Phase 7 | `ergo-algorithms`, import/export, backups, Argon2id/RBAC/TLS security, Docker, CI & benchmarks | Not started | User approval required |
| Phase 8 | FTS (BM25), exact & HNSW vector search, hybrid search, temporal `AS OF` & change streams | Not started | User approval required |
| Phase 9 | Replication & clustering design finalization (RFC only until single-node durability proven) | Not started | User approval required |

## Phase 1: Config, Docs, and `.gitignore` (Complete)

- [x] Audit local workspace and remote `https://github.com/aarohi-m/ergoDB.git` (confirmed empty).
- [x] Verify local toolchain (`rustc 1.97.1`, `clippy`, `rustfmt`, `rust-src`, Node.js `v22.23.2`, Docker `28.5.1`).
- [x] Create `.gitignore`, `.editorconfig`, `rustfmt.toml`, `clippy.toml`, `ergodb.example.toml`.
- [x] Create `README.md`, `ARCHITECTURE.md`, `IMPLEMENTATION_PLAN.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`.
- [x] Create `docs/{storage-format,transactions,ergoql,api,benchmarks,replication-design}.md`.
- [x] Validate TOML syntax, `rustfmt.toml` compatibility, `.gitignore` rules, internal markdown links, and UTF-8/LF hygiene.

## Upcoming Phases (Requires Approval Before Each Phase)

### Phase 2: Workspace, Graph Model & Native Storage Engine
- Initialize virtual `Cargo.toml` workspace (Rust 2024 edition pending confirmation; `unsafe_code = "forbid"`).
- Implement `ergo-core`: IDs, native 12-variant `Value` (deterministic `total_cmp`, canonical `-0.0`/`NaN` hashing, `Arc`-shared blobs), graph records, errors (`thiserror`), spans, config, `GraphSnapshotView`.
- Implement `ergo-storage`: `StorageBackend` trait, `InMemoryStorage`, `PagedStorage`, 32-byte CRC32 page headers, Clock/LRU-2 buffer pool, doubly-linked outgoing/incoming edge chains, slotted + overflow property pages with optional dedup, `File::try_lock()`, atomic manifest updates, integrity verifier, compaction.
- Edge-case & E2E verification: reference-graph `proptest`, self-loops, parallel edges, `FLOAT` edge cases, bit-flip corruption detection, dual-open lock contention on Windows NTFS.

### Phase 3: Transactions, WAL & Crash Recovery
- Implement `ergo-transaction`: `TxnId`, `Lsn`, CRC32-framed segmented WAL, durability policies (`sync`, `batch_sync`, `none`), no-steal write-set buffering, snapshot isolation, first-committer-wins conflict detection, read-only & timeout enforcement, checkpointing, idempotent redo recovery, `RecoveryTarget` trait.
- Edge-case & E2E verification: torn/truncated WAL tail, bit-flipped payload, oversized `payload_len` rejection, interrupted checkpoint marker, real subprocess `Child::kill()` crash-recovery test verifying committed survive, uncommitted vanish, and indexes match.

### Phase 4: Indexing, Constraints, ErgoQL, Planner & Executor
- Implement `ergo-index`: primary ID, label, edge-type, hash equality, paged B+Tree range, composite, vertex-centric adjacency indexes, uniqueness/required-property constraints, statistics, rebuild & consistency verifier.
- Implement `ergo-parser`: span-tracked lexer, recursive-descent + Pratt parser, rich error diagnostics, syntax token classifier.
- Implement `ergo-planner`: semantic analyzer, logical/physical plans, constant folding, predicate/limit pushdown, index selection, cardinality estimation, join ordering, cost-based selection, plan cache, `EXPLAIN`.
- Implement `ergo-executor`: pull-based operators, 3-valued `NULL` logic, parameters, cooperative cancellation, memory budget, `PROFILE` real metrics.
- Edge-case & E2E verification: full ErgoQL suite, `NULL` truth tables, cyclic variable-length path limits, `DETACH DELETE` with self-loops & parallel edges, index consistency post-rollback/recovery.

### Phase 5: Embedded SDK, Axum Server & ErgoShell CLI/TUI
- Implement `ergo-sdk`: unified `ErgoDb` facade binding storage, indexes, transactions, planner, executor, and telemetry.
- Implement `ergo-server`: Axum `/api/v1` REST API, WebSocket metrics, `utoipa` OpenAPI JSON/UI, request IDs, timeouts, limits, loopback default, CORS, graceful shutdown, optional `embedded-studio` static asset hook.
- Implement `ergo-cli` (`ergodb`): `init`, `start`, `shell` (`--embedded` / `--host`), `monitor` (Ratatui), `studio`, `query`, `inspect`, `rustyline` REPL with syntax highlighting, history, autocompletion, multiline, meta-commands, ASCII graph, `Ctrl+C` cancel, non-interactive CI exit codes.
- Edge-case & E2E verification: embedded vs server parity, malformed HTTP bodies, disconnect cancellation, concurrent clients, CLI error exit codes.

### Phase 6: ErgoStudio Web Interface
- Build Next.js + TypeScript + Tailwind + shadcn/ui app under `studio/` (dark `#09090B`, monochrome Geist/Mono, `#8B5CF6` electric purple accent) covering all 10 live screens wired strictly to `/api/v1/*` and `/api/v1/ws/*`.
- Static export (`output: 'export'`) embeddable into `ergodb studio`.
- Edge-case & E2E verification: lint, `tsc --noEmit`, production build, Playwright E2E against live ErgoDB instance, disconnected/empty/large-graph cap states.

### Phase 7: Graph Analytics, Import/Export, Security & Benchmarks
- Implement `ergo-algorithms`: core & advanced algorithms + `CALL ergo.*` procedures (rejecting negative weights for Dijkstra, cycles for toposort, etc.).
- Implement streaming JSON/JSONL/CSV/GraphML/edge-list import & export, consistent backup/restore/verify.
- Implement Argon2id auth, CSPRNG sessions, RBAC matrix, optional `tls` (rustls), rate limiting, audit log redaction.
- Add deterministic datasets, Criterion benchmarks (`docs/benchmarks.md` with real measured results), Dockerfile, Docker Compose, GitHub Actions CI, and `fuzz/` targets for Linux/Docker CI.

### Phase 8: Full-Text, Vector, Hybrid Search, Temporal Graphs & Change Streams
- Implement BM25 inverted index, exact & HNSW vector search, hybrid query pipeline (no AI keys required).
- Implement transaction-time version history (`AS OF`, version history, diffs, independent retention) and commit-ordered change streams with WebSocket resume tokens.

### Phase 9: Experimental Replication & Clustering Design
- Audit single-node durability results and finalize `docs/replication-design.md` RFC (WAL shipping, Raft consensus, sharding trade-offs, failure matrix).
