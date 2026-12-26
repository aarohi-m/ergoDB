# ErgoDB Implementation Plan

This document tracks the gated, phase-by-phase execution of ErgoDB. Per repository workflow rules, **explicit user approval is required before starting each phase**, and every phase must pass end-to-end tests and edge-case checks before proceeding.

## Phase Status Summary

| Phase | Scope | Status | Gate |
| --- | --- | --- | --- |
| Phase 1 | Config, docs, and `.gitignore` (repository audit & foundation) | Complete | Pushed (`cfac621`) |
| Phase 2 | `Cargo.toml` workspace, `ergo-core`, `ergo-storage`, integrity/compaction & storage tests | Complete | Pushed (`57d29fb`) |
| Phase 3 | `ergo-transaction`, WAL, checkpoints, snapshot isolation & subprocess crash-recovery tests | Complete | Pushed (`49dd876`) |
| Phase 4 | `ergo-index`, `ergo-parser`, `ergo-planner`, `ergo-executor`, ErgoQL & `EXPLAIN`/`PROFILE` | Complete (core vertical slice; audit fixes verified) | Ready for Phase 5 approval |
| Phase 5 | `ergo-sdk`, `ergo-server` (REST/WS/OpenAPI), `ergo-cli` (ErgoShell + Ratatui monitor) | Not started | User approval required |
| Phase 6 | `studio/` (ErgoDB `/` landing page + `/studio/` ErgoStudio Next.js, Monaco, Sigma.js, Recharts & Playwright E2E) | Complete (UI & static export) | Live E2E pending Phases 4–5 |
| Phase 7 | `ergo-algorithms`, import/export, backups, Argon2id/RBAC/TLS security, Docker, CI & benchmarks | Not started | User approval required |
| Phase 8 | FTS (BM25), exact & HNSW vector search, hybrid search, temporal `AS OF` & change streams | Not started | User approval required |
| Phase 9 | Replication & clustering design finalization (RFC only until single-node durability proven) | Not started | User approval required |
| Phase 10 | **ErgoTrace & ErgoWhy** (`ergo-trace`, `ergo-provenance`): execution tracing, step debugging, `WHY` / bounded `WHY NOT` | Not started | User approval required |
| Phase 11 | **ErgoVersion** (`ergo-version`): commits, branches, CoW snapshots, diffs, 3-way merge | Not started | User approval required |
| Phase 12 | **ErgoSim** (`ergo-simulation`): isolated delta overlays, failure sims, before/after analytics | Not started | User approval required |
| Phase 13 | **ErgoLive** (`ergo-reactive`): commit-ordered reactive streams, bounded IVM, live graph UI | Not started | User approval required |
| Phase 14 | **ErgoWasm & ErgoGuard** (`ergo-extension`, `ergo-constraints`): sandboxed Wasmtime UDFs & atomic structural constraints | Not started | User approval required |
| Phase 15 | **ErgoProof** (`ergo-proof`): canonical hashing, Merkle snapshot/log proofs, Ed25519 signatures, offline verifier | Not started | User approval required |

## Phase 1: Config, Docs, and `.gitignore` (Complete)

- [x] Audit local workspace and remote `https://github.com/aarohi-m/ergoDB.git` (confirmed empty).
- [x] Verify local toolchain (`rustc 1.97.1`, `clippy`, `rustfmt`, `rust-src`, Node.js `v22.23.2`, Docker `28.5.1`).
- [x] Create `.gitignore`, `.editorconfig`, `rustfmt.toml`, `clippy.toml`, `ergodb.example.toml`.
- [x] Create `README.md`, `ARCHITECTURE.md`, `IMPLEMENTATION_PLAN.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`.
- [x] Create `docs/{storage-format,transactions,ergoql,api,benchmarks,replication-design}.md`.
- [x] Validate TOML syntax, `rustfmt.toml` compatibility, `.gitignore` rules, internal markdown links, and UTF-8/LF hygiene.

## Upcoming Phases (Requires Approval Before Each Phase)

### Phase 2: Workspace, Graph Model & Native Storage Engine (Complete)
- [x] Initialize virtual `Cargo.toml` workspace (Rust 2024 edition, `msrv = "1.89.0"`, `unsafe_code = "forbid"`, strict clippy lints).
- [x] Implement `ergo-core`: IDs (`NodeId`, `EdgeId`, `PropertyId`, `LabelId`, `RelTypeId`, `PropKeyId`, `TxnId`, `Lsn`, `PageId`), native 12-variant `Value` (`total_cmp`, canonical `-0.0`/`NaN` hashing, `Arc`-shared blobs, depth/size-guarded binary codec), graph records, errors (`thiserror`), spans, config, `GraphSnapshotView`.
- [x] Implement `ergo-storage`: `StorageBackend` trait, `InMemoryStorage`, `PagedStorage`, 32-byte CRC32 page headers, shared Clock-eviction buffer pool, doubly-linked outgoing/incoming edge chains, slotted + chained overflow property pages with deterministic `(crc32, len)` ref-counted dedup, `std::fs::File::try_lock()` exclusive locking, atomic 126-byte CRC32 manifest, `catalog.dat`, integrity verifier, and `properties.dat` compaction.
- [x] Verified on `rustc 1.97.1` (MSVC via VS 18 Build Tools): `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, `cargo test --workspace --offline` (11/11 passed including `proptest`, corruption injection, overflow dedup/compaction, and cross-process locking), and `cargo build --workspace --release --offline`.
- **Known Phase 2 note:** `PagedStorage` performs direct auto-committed writes; WAL, atomic multi-entity transactions, snapshot isolation, checkpointing, and crash recovery are scheduled for Phase 3 (`ergo-transaction`).

### Phase 3: Transactions, WAL & Crash Recovery (Complete)
- [x] Prerequisite hooks added: `GraphSnapshotView` expanded with `all_edge_ids`, `get_node`, and `get_edge`; `BufferPool` and `PagedStorage` now propagate real `Lsn` values (`set_current_lsn`, `node_page_lsn`, `persist_checkpoint`).
- [x] Implement `ergo-transaction` (depends only on `ergo-core`): `TxnMode`, `TxnState`, `IsolationLevel::SnapshotIsolation`, `TxnConfig`, CRC32-framed binary `WalFrame`/`WalPayload` (`ERGW` v1), segmented `WalWriter`/`WalReader` (`wal_<seg:016x>.log`, rotation, oversized-frame safety, non-monotonic LSN & torn-tail truncation, `FormatVersionMismatch` protection), atomic `CheckpointMeta` (`ERCK` v1), `TxnWriteSet` (no-steal buffering), `ConflictTracker` (First-Committer-Wins), `VersionStore` (Snapshot Isolation + GC), `TxnManager` (timeout enforcement, `Sync`/`BatchSync`/`None` durability), `recover_wal`, and extension hooks (`TxnApplier`, `RecoveryTarget`, `PreCommitValidator`, `CommitListener`).
- [x] Verified on `rustc 1.97.1` (MSVC via VS 18 Build Tools): `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, `cargo test --workspace --offline` (18/18 passed including 8-thread `Barrier` FCW race, WAL fault injection, interrupted checkpoint, non-monotonic LSN, and real subprocess `Child::kill()` recovery into `PagedStorage` + post-recovery commit & checkpoint), and `cargo build --workspace --release --offline`.
- **Known Phase 3 limits:** Guarantees cover Snapshot Isolation (write skew possible across disjoint write sets), atomic commit at the `ergo-transaction` layer, and WAL crash recovery; binding secondary indexes (`ergo-index`) and ErgoQL execution into `ErgoDb` comes in Phases 4–5.

### Phase 4: Indexing, Constraints, ErgoQL, Planner & Executor (Complete — Core Vertical Slice)
- [x] Audited commits `9a67f90` and `f0a5dbf`; restored `crates/ergocore` -> `crates/ergo-core`, added `Cargo.toml` manifests for all 4 Phase 4 crates, wired them into the root workspace `Cargo.toml`, and aligned `ergo_core` imports.
- [x] Implemented `ergo-parser::lexer` (comments `--`/`//`/`/* */`, single/double strings with escapes & `\u{...}`, `..` ranges, floats/exponents, `$param`, UTF-8 byte & 1-based line/column spans, sorted keyword binary search) and fixed `ast.rs` (duplicate `mode` field, `Statementbody` typo, docs) and `parser.rs` (double-headed arrow `<-[...]->` rejection, keyword property keys, multi-label `:A:B`, multi-hop, var-length `*min..max`, `OPTIONAL MATCH`, `CREATE`/`SET`/`REMOVE`/`[DETACH] DELETE`, `DROP INDEX`, `SHOW`, `BEGIN`/`COMMIT`/`ROLLBACK`, `IN`/`STARTS WITH`/`ENDS WITH`/`CONTAINS`, list/map literals, function/aggregate calls).
- [x] Enhanced `ergo-index`: kept `LabelIndex`/`EqualityIndex`/`IndexStats` compatible; added `EdgeTypeIndex`, ordered `RangeIndex` (exact cross-type `Int`/`Float` range scans with zero precision loss past `2^53` + composite prefix lookup), `ConstraintDef::Unique`/`RequiredProperty` validation, incremental insert/update/delete maintenance, `add_index`/`drop_index`, and extended `verify()`.
- [x] Fixed and expanded `ergo-planner` & `ergo-executor`: clean `Empty` short-circuiting, no double-counted index selectivity, `RangeSeek`, `VarLenExpand` (cycle-free BFS bounded by `max_path_hops`), `Optional` left-outer join, `Aggregate` (`COUNT(*)`/`COUNT`/`SUM`/`AVG`/`MIN`/`MAX`/`COLLECT` + mixed column order), CRUD operators (`execute_mut`), `PlanCache` with schema-epoch invalidation, expanded constant folding (bool/float/string/`IS NULL`), short-circuit `AND`/`OR`, exact `cmp_i64_f64` ordering & canonical `Int`/`Float` `DISTINCT`/`GROUP BY`, `LabelIndex`-backed `NodeScan`, `EXPLAIN` without requiring runtime params, and `PROFILE` real `storage_accesses` + `index_used`.
- [x] Verified on `rustc 1.97.1` (MSVC via VS 18 Build Tools): `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`, `cargo test --workspace --offline` (**43/43** passed: `ergo-core` 5, `ergo-storage` 6, `ergo-transaction` 7, `ergo-parser` 1, `ergo-executor` `e2e_tests` 17 + `phase4_edge_cases` 7), and `cargo build --workspace --release --offline`.
- **Remaining Phase 4 deferred items:** on-disk B+Tree page persistence for secondary indexes; `MERGE`, `WITH`, `UNWIND`, `UNION [ALL]`, `shortestPath(...)`/`allShortestPaths(...)`, `HashJoin`/join reordering, and `ergo-transaction` wiring for `BEGIN`/`COMMIT`/`ROLLBACK` & atomic DDL (scheduled for Phase 5 `ErgoDb`).

### Phase 5: Embedded SDK, Axum Server & ErgoShell CLI/TUI
- Implement `ergo-sdk`: unified `ErgoDb` facade binding storage, indexes, transactions, planner, executor, and telemetry.
- Implement `ergo-server`: Axum `/api/v1` REST API, WebSocket metrics, `utoipa` OpenAPI JSON/UI, request IDs, timeouts, limits, loopback default, CORS, graceful shutdown, optional `embedded-studio` static asset hook.
- Implement `ergo-cli` (`ergodb`): `init`, `start`, `shell` (`--embedded` / `--host`), `monitor` (Ratatui), `studio`, `query`, `inspect`, `rustyline` REPL with syntax highlighting, history, autocompletion, multiline, meta-commands, ASCII graph, `Ctrl+C` cancel, non-interactive CI exit codes.
- Edge-case & E2E verification: embedded vs server parity, malformed HTTP bodies, disconnect cancellation, concurrent clients, CLI error exit codes.

### Phase 6: ErgoStudio Web Interface (Complete — UI & Static Export)
- [x] Built `studio/` (Next.js 15 App Router, TypeScript, Tailwind CSS v4, Geist + Geist Mono local fonts, shadcn/ui + Radix primitives, React Bits–inspired animated primitives, `motion/react` with `reducedMotion="user"`).
- [x] Theme: light-first white canvas (`#F7F7F8`/`#FFFFFF`) with obsidian-black ink (`#0A0A0B`) hero/active contrast and restrained semantic colors (violet `#6D28D9`, emerald, amber, rose, sky) across logs, diagnostics, badges, and graph visualization.
- [x] Implemented dedicated landing page route (`/`) with scroll progress rail, sticky glass nav, editorial hero + interactive conceptual architecture graph canvas (hover attraction, directed pulses, click-to-BFS ripple), marquee ticker, 12-column bento mosaic, interactive `ERGP` (32B) / `ERGW` (36B) byte-layout inspector, crash recovery stepper, 12-type value matrix, verified facts panel (zero fabricated benchmarks), tabbed ErgoQL showcase with 9-stage pipeline + `Open in Studio` `/studio/?q=...` deep link, filterable 15-phase roadmap explorer, ErgoShell CLI + Studio preview, reference synthesis table, closing obsidian CTA, and footer.
- [x] Moved the 10-screen ErgoStudio workbench to `/studio/` with `?q=` deep-link query loading, logo return link to `/`, and accessible `CommandPalette` (`role="dialog"`, `aria-modal="true"`, `aria-label="Command palette"`).
- [x] Implemented all 10 live-contract screens wired exclusively to `/api/v1/*` and `/api/v1/ws/*` via typed `ErgoClient` (zero hardcoded mock data; honest `Offline` / `"—"` states when disconnected): Overview Dashboard, Query Studio (resizable panes, multi-tab offline self-hosted Monaco Editor w/ `ergo-light` ErgoQL tokenizer + UTF-8→UTF-16 error markers, params, Run/Explain/Profile/Cancel, Table/Graph/JSON/Plan/Stats), Graph Explorer (Sigma.js v3 WebGL + Graphology + ForceAtlas2 + `EdgeArrowProgram` + semantic overlay states + Property Inspector), Schema & Indexes, Performance Monitoring, Import/Export, Transaction Monitoring, Algorithms Playground, Backup & Recovery, and Security & Settings, plus `Ctrl+K` Command Palette.
- [x] Verified `tsc --noEmit`, `next lint` (0 warnings/errors), `next build` (`output: 'export'`, `/` 16.5 kB + `/studio` 171 kB + self-hosted `/monaco/vs`), and browser visual QA across `1440x900` & `390x844` (interactive canvas ripple, `ERGP`/`ERGW` toggle, crash recovery stepper, ErgoQL showcase → `/studio/?q=...` handoff into Monaco, roadmap filters, `Ctrl+K` dialog, logo return, zero JS console errors, zero horizontal overflow).
- **Pending live integration:** Full Playwright E2E runs against a live `ergodb start` server require Phases 4 & 5 to land first.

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

---

## Differentiated Roadmap Phases (Phases 10–15)

> **Entry Rule:** All Phases 10–15 depend on verified single-node storage, transactions, ErgoQL, SDK, server, and Studio foundations (Phases 2–8), plus the architectural prerequisites listed in [ARCHITECTURE.md](ARCHITECTURE.md#7-architectural-prerequisites-in-phases-29-for-phases-1015). Each phase requires explicit user approval before implementation and reuses existing crates rather than duplicating storage, planning, or UI infrastructure.

### Phase 10 — ErgoTrace & ErgoWhy (`ergo-trace`, `ergo-provenance`)

- **Crates:** `crates/ergo-trace`, `crates/ergo-provenance` (extends `ergo-executor`, `ergo-parser`, `ergo-planner`, `ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`).
- **Scope:**
  - Operator-level execution tracing via an optional, low-overhead `TraceSink` hook in `ergo-executor`.
  - Interactive query debugging (step-next, operator/label/node breakpoints, intermediate row inspection, rewind within recorded buffer).
  - Step-by-step traversal inspection with visited and rejected node/edge tracking.
  - Bounded query trace recording (`max_trace_events`, `max_trace_bytes`) and deterministic replay against a pinned snapshot `read_ts`.
  - Result provenance (`WHY` witness subgraphs/derivations) and **bounded** `WHY NOT` diagnostics attributing omissions to the first failing operator (label, predicate, join, missing edge, hop limit, `LIMIT`/`DISTINCT`).
  - ErgoShell (`:trace`, `:step`, `:why`) and ErgoStudio interactive debugger & visited/rejected graph visualization.
- **Prior Art:** Semiring provenance (Green et al., PODS 2007), *Why Not?* (Chapman & Jagadish, SIGMOD 2009), ProvSQL, Neo4j `PROFILE`.
- **Acceptance Criteria:**
  - Queries without tracing enabled show no functional change and minimal overhead (verified by benchmark delta threshold vs. baseline).
  - `TRACE`, `WHY`, and bounded `WHY NOT` produce reproducible, exact explanations tied to real operator decisions (zero fabricated reasons).
  - Unbounded `WHY NOT` requests terminate cleanly with an explicit bound error rather than scanning the entire database indefinitely.
- **Tests & Edge Cases:**
  - *Correctness:* Multi-hop match with filters/joins verifying `WHY` returns minimal witness edges; `WHY NOT` identifies exact failing stage for each omission class (label mismatch, property predicate, broken path, hop cap, `LIMIT`).
  - *Edge cases:* Empty result set, self-loops & parallel edges (multiple alternative witnesses), 3-valued `NULL` predicates, cyclic graphs under variable-length hops, trace buffer overflow truncation flag (must never OOM or corrupt query output), cancelled traced query, replay after subsequent base mutations using pinned snapshot.
  - *Benchmarks:* Criterion microbenchmark comparing traced vs. untraced execution on 10k/100k graphs (verifying untraced fast-path overhead stays within budget, e.g., < 3% latency regression) + trace memory footprint per 1k events.

### Phase 11 — ErgoVersion (`ergo-version`)

- **Crate:** `crates/ergo-version` (reuses temporal/snapshot abstractions, `ergo-transaction` commit hook, `ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`).
- **Scope:**
  - Immutable graph commits (content-hashed commit ID, parent pointers, author, timestamp, message, schema version).
  - Named graph branches with atomic compare-and-swap ref updates and branch protection hooks.
  - Copy-on-write graph snapshots storing deltas/layers under `data/versions/`, **strictly decoupled from WAL retention**.
  - Name-normalized node, edge, and property-level diffs between any two commits/branches.
  - Three-way structural merging (`LCA` + `ours` + `theirs`) with typed conflict detection and resolution (`ours`, `theirs`, `manual`, abort).
  - Historical branch queries, commit history visualization in ErgoStudio, and configurable history retention/GC (protecting reachable branch heads).
- **Prior Art:** Dolt (Prolly Trees), TerminusDB (append-only layer DAG), Noms, lakeFS.
- **Acceptance Criteria:**
  - Branch creation is near-constant time without copying base graph files.
  - Truncating/rotating WAL segments never drops committed branches or version history.
  - Conflicting concurrent branch edits never silently overwrite each other; unresolved conflicts block merge commit atomically.
- **Tests & Edge Cases:**
  - *Correctness:* Linear history, diamond merge with disjoint edits, conflicting property edits, delete-vs-modify conflicts, edge-endpoint deleted on one branch while new edge added on the other, rename/re-interned label IDs compared by UTF-8 name, GC preserving live branch roots while reclaiming unreachable orphaned commits.
  - *Edge cases:* Fast-forward merge, empty commit diff, self-loop/parallel edge merge, crash during branch ref swap (atomic write + rename), merge violating Phase 14 structural constraint if enabled, cross-branch query isolation.
  - *Benchmarks:* Branch creation latency, commit throughput overhead, diff latency proportional to delta size vs. total graph size on 10k/100k graphs, storage amplification factor over 100 incremental commits.

### Phase 12 — ErgoSim (`ergo-simulation`)

- **Crate:** `crates/ergo-simulation` (implements `OverlayGraphView` over `GraphSnapshotView`, reuses `ergo-algorithms`, `ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`).
- **Scope:**
  - Isolated copy-on-write in-memory graph overlays (`OverlayGraphView`) with memory caps.
  - Hypothetical node/edge creation, deletion, label/property/weight overrides.
  - Dependency failure simulations (knockout nodes/edges/subgraphs).
  - Reachability comparisons, structural impact analysis, and before-and-after graph analytics (`PageRank`, WCC/SCC, shortest paths, degree deltas).
  - Schema migration previews validating proposed constraint/type changes without modifying data.
  - Side-by-side visual graph comparison in ErgoStudio (highlighting lost paths, newly isolated nodes, and metric shifts).
- **Prior Art:** Hypothetical "what-if" database overlays, snapshot isolation branching analytics.
- **Acceptance Criteria:**
  - **Hard invariant:** Simulation execution can never invoke any write path on the base `StorageBackend` (enforced by trait typing and verified by post-simulation checksum/count equality).
  - Before/after reports match running the same algorithm on a materialized copy of the mutated graph.
- **Tests & Edge Cases:**
  - *Correctness:* Exact match between `OverlayGraphView` algorithm outputs and a materialized reference clone across node knockouts, edge weight updates, added shortcut edges, and self-loops/parallel edges.
  - *Edge cases:* Deleting a hub node with parallel edges and self-loops in overlay, adding a hypothetical edge connecting a base node to a hypothetical node, double-delete/re-add in overlay, negative weight rejection forwarded cleanly from Dijkstra, concurrent simulations over the same base snapshot without cross-talk, overlay memory cap exceeded.
  - *Benchmarks:* Overlay creation time, traversal overhead factor (base vs. overlay at 0%, 1%, 10% delta density), before/after PageRank & reachability diff latency on 10k/100k graphs.

### Phase 13 — ErgoLive (`ergo-reactive`)

- **Crate:** `crates/ergo-reactive` (builds on Phase 8 commit-ordered mutation streams, `ergo-planner`, `ergo-sdk`, `ergo-server` WebSockets, `ergo-cli`, `studio/`).
- **Scope:**
  - Commit-ordered graph mutation streams with monotonic resume tokens (reusing Phase 8 backbone).
  - Reactive graph queries and incremental materialized query results using signed delta multiplicities (`+1`/`-1`).
  - Dependency-aware invalidation so unrelated label/type writes skip view updates.
  - Backpressure policies (`PauseWithResync`, `DropOldest` with gap marker, `Disconnect`), per-subscription queue/memory limits, and RBAC ACLs.
  - Restricted, **formally verifiable** initial query fragment (label filters, equality/range projections, 1-hop & bounded joins, `COUNT`/`SUM`/`MIN`/`MAX`, incremental degree & scoped connectivity) with explicit rejection of unsupported arbitrary queries.
  - Live graph visualization in ErgoStudio consuming WebSocket delta frames.
- **Prior Art:** Differential Dataflow (McSherry et al., CIDR 2013), DBSP (Budiu et al., VLDB 2023), Feldera, Materialize, Neo4j CDC, Memgraph triggers/streams.
- **Acceptance Criteria:**
  - After any sequence of commits, rollbacks, and deletes, every incremental materialized view equals **exact full recomputation** on the current snapshot.
  - Rolled-back transactions emit zero delta events.
  - Slow/stalled subscribers never block commit throughput or exhaust server memory.
- **Tests & Edge Cases:**
  - *Correctness:* Randomized `proptest` comparing incremental view state (insert, update, delete, rollback, self-loop, parallel edge) against full recomputation after every commit.
  - *Edge cases:* Reconnect with valid resume token (zero missed or duplicated events), expired resume token (forces explicit resync marker), slow consumer backpressure eviction, empty-to-nonempty and nonempty-to-empty `MIN`/`MAX`/`AVG` aggregates, `NULL` value transitions, RBAC revocation disconnecting active subscriber, unsupported query pattern cleanly rejected.
  - *Benchmarks:* End-to-end commit-to-subscriber p50/p95/p99 latency, delta processing throughput under 1k writes/sec with 10/100 active subscriptions, memory per live view, speedup vs. full recomputation on 10k/100k graphs.

### Phase 14 — ErgoWasm & ErgoGuard (`ergo-extension`, `ergo-constraints`)

- **Crates:** `crates/ergo-extension` (feature-gated `wasm-extensions`), `crates/ergo-constraints` (hooks into `ergo-transaction` `PreCommitValidator`, `ergo-algorithms`, `ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`).
- **Scope:**
  - **ErgoWasm:** Embedded **Wasmtime** runtime (keeping ErgoDB glue `unsafe_code = "forbid"`), UDF registration and custom graph algorithms, semantic version management, capability-based access manifest (no filesystem/network/env by default), instruction **fuel** metering, **`ResourceLimiter`** memory/table caps, and epoch timeout guard.
  - **ErgoGuard:** Declarative structural constraints enforced **atomically inside the transaction commit critical section** (including under concurrent writers):
    - Acyclicity (`ACYCLIC [:REL]`)
    - Relationship cardinality (`min..max` per node label & rel type)
    - Endpoint-label constraints (`(:Src)-[:REL]->(:Dst)`)
    - Graph connectivity constraints (scoped reachability / no forbidden orphans)
    - Structured **violation subgraph** reporting (offending nodes, edges, cycle path, constraint name).
- **Prior Art:** Wasmtime (Bytecode Alliance), Wasm database UDFs, PG-Schema (Angles et al., SIGMOD 2023), W3C SHACL.
- **Acceptance Criteria:**
  - Runaway Wasm loops trap cleanly on fuel exhaustion without stalling host threads; memory-bomb modules fail allocation cleanly under `ResourceLimiter`.
  - Concurrent conflicting writes that individually look valid on their snapshots (e.g., two concurrent edges closing a cycle or exceeding `max = 1` cardinality) cannot **both** commit — at least one aborts atomically with a structured violation subgraph.
  - Failed Wasm extensions or constraint checks leave database state and indexes untouched.
- **Tests & Edge Cases:**
  - *ErgoWasm:* Infinite loop fuel trap, huge `memory.grow` rejection, unauthorized capability call denied (e.g. writing or reading forbidden label), invalid/corrupt `.wasm` rejected at register time, extension version upgrade & pinning, deterministic error propagation.
  - *ErgoGuard:* Two-writer concurrent cycle creation (`A -> B` and `B -> A` racing), self-loop violating `ACYCLIC`, concurrent cardinality race (`max = 1` outgoing edge), `DETACH DELETE` dropping below `min = 1`, endpoint-label removal invalidating an existing incident edge, violation subgraph containing exact minimal cycle edges, constraint creation failing cleanly when existing graph violates it.
  - *Benchmarks:* Wasm call invocation overhead (cold instantiate vs. pooled/cached module), fuel overhead per call, commit latency impact of `ACYCLIC`/cardinality/endpoint checks on 1k/10k/100k graphs.

### Phase 15 — ErgoProof (`ergo-proof`)

- **Crate:** `crates/ergo-proof` (depends only on `ergo-core` + audited crypto primitives such as SHA-256 and Ed25519; integrates with `ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`).
- **Scope:**
  - **Canonical Encoding v1** (independent of raw `Value::encode`): UTF-8 interned names, sorted labels/keys/entities, `-0.0` → `+0.0` normalization, finite checks, domain-separated SHA-256 hashing (`0x00` leaf / `0x01` interior per RFC 9162).
  - Merkle-based authenticated graph snapshots and append-only tamper-evident commit history tree.
  - Cryptographic **inclusion proofs** (node/edge/property membership) and **consistency proofs** (newer tree extends older tree without rewriting history).
  - **Ed25519** signed database snapshot/tree heads (private key stored strictly outside graph data files).
  - Offline verification CLI (`ergodb proof verify`) and ErgoStudio proof/signature inspector.
  - Documented trust model & explicit non-goals (does not defend against a compromised host possessing the private key unless tree heads are externally anchored).
- **Prior Art:** RFC 9162 (Certificate Transparency v2.0), immudb, Amazon QLDB (historical reference, AWS EOL), Tamassia authenticated data structures.
- **Acceptance Criteria:**
  - Two independent ErgoDB instances containing identical logical graphs (even with different insertion orders and different internal `u32` catalog IDs) produce **bit-for-bit identical Merkle roots**.
  - Single-bit mutation anywhere in a proved entity, sibling hash, commit record, or signature fails offline verification deterministically.
  - Offline verification succeeds with zero running server and zero private key (public key + proof bundle + pinned root only).
- **Tests & Edge Cases:**
  - *Correctness:* Inclusion proof verification for present & absent entities, consistency proofs across arbitrary tree sizes (powers of two, non-powers of two, empty graph, single-node graph), insertion-order invariance, catalog-ID independence, Ed25519 signature verification.
  - *Edge cases:* `-0.0` vs `+0.0` hashing identically, second-preimage attack rejection (domain separation `0x00` vs `0x01`), truncated/reordered proof path rejection, wrong-key signature rejection, tampered historical commit detection, key-not-in-data-dir hygiene check, large property/overflow blob canonical hashing.
  - *Benchmarks:* Canonical snapshot Merkle-root build time (1k/10k/100k nodes & edges), incremental root update latency per commit, proof generation & offline verification latency, proof byte size vs. `O(log N)`.
