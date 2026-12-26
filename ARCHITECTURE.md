# ErgoDB Architecture

## 1. Current State (Repository Audit)

Audited on `2026-12-22`:

- Local workspace (`ergoDB`) and remote `https://github.com/aarohi-m/ergoDB.git` contained **no commits, branches, tags, `Cargo.toml`, source files, or tests**.
- Phase 1 established configuration files and architectural documentation (commit `cfac621`).
- Phase 2 implemented the virtual `Cargo.toml` workspace (Rust 2024 edition, `unsafe_code = "forbid"`), `ergo-core`, and `ergo-storage` (commit `57d29fb`).
- Phase 3 expanded `GraphSnapshotView` (`get_node`, `get_edge`, `all_edge_ids`), wired real WAL `Lsn` propagation into `BufferPool`/`PagedStorage`, and implemented `ergo-transaction` (CRC32-framed segmented WAL, `CheckpointMeta`, `VersionStore` Snapshot Isolation, First-Committer-Wins `ConflictTracker`, `PreCommitValidator`/`CommitListener` hooks, `RecoveryTarget`/`TxnApplier`, and `recover_wal`). Verified with 18/18 workspace tests including WAL fault injection and real subprocess `Child::kill()` crash recovery.
- Phase 4 (core vertical slice) audited and fixed `f0a5dbf`: restored `ergo-core`, wired `ergo-index`, `ergo-parser`, `ergo-planner`, and `ergo-executor` into the workspace, implemented the missing lexer, fixed AST/parser/executor bugs, added range/edge-type/constraint indexes, CRUD mutations, multi-hop & bounded variable-length paths, `OPTIONAL MATCH`, aggregations, `PlanCache`, and real `PROFILE` counters. Verified with **43/43** workspace tests, zero clippy warnings, and release build.
- Phase 6 (UI & static export) built `studio/` with a rich component-heavy landing page at `/` (interactive architecture topology canvas, `ERGP`/`ERGW` byte-layout inspector, crash recovery stepper, ErgoQL showcase w/ `?q=` Studio handoff, filterable 15-phase roadmap) and the 10-screen ErgoStudio workbench at `/studio/` (offline self-hosted Monaco Editor, Sigma.js v3 WebGL graph canvas, Recharts live telemetry, `Ctrl+K` dialog command palette).
- Verified local environment: Windows 11 Home (x86_64), Intel Core i5-1235U (12 logical cores), 15.69 GiB RAM, Rust `1.97.1` (`stable-x86_64-pc-windows-msvc` linked via VS 18 Build Tools `vcvars64.bat`, with `clippy`, `rustfmt`, `rust-src`), Node.js `v22.23.2`, Docker `28.5.1`.

## 2. Design Principles

1. **Genuine standalone engine:** No embedded or proxied third-party database engines.
2. **Modular, runtime-agnostic core:** `ergo-core` through `ergo-algorithms` are strictly synchronous and independent of Tokio, Axum, Ratatui, and frontend code.
3. **Single engine across modes:** Embedded Rust API (`ergo-sdk`), HTTP/WebSocket server (`ergo-server`), terminal client (`ergo-cli`), and web studio (`studio/`) all operate on the same `ErgoDb` engine.
4. **Shared storage interface:** In-memory mode and persistent paged mode implement the same `StorageBackend` trait.
5. **Correctness & honesty over hype:** No fabricated metrics, mock dashboard data, or unverified ACID/compatibility claims.

## 3. Architectural References (Original Designs)

| Reference System | Concept Studied | Original ErgoDB Design |
| --- | --- | --- |
| Neo4j | Labeled property graph, declarative queries, index-free adjacency | Doubly-linked outgoing/incoming edge chains in `edges.dat` for O(1) link/unlink without full-edge scans |
| Memgraph | Transactional in-memory graph storage | `InMemoryStorage` implementing the exact `StorageBackend` trait as `PagedStorage` |
| Kuzu | Embedded execution & query optimization | Runtime-agnostic embedded engine, cost-based optimizer, Volcano pull executor with `EXPLAIN`/`PROFILE` |
| JanusGraph | Adjacency indexing & modular storage | Optional vertex-centric B+Tree adjacency indexes for high-degree supernodes |
| Dgraph | Replication & distributed coordination | Phase 9 design RFC separating WAL shipping, sharding, and Raft consensus (post single-node proof) |
| SurrealDB | Embedded & server deployment modes | Unified `ErgoDb` shared by Rust SDK, ErgoShell (`--embedded` or HTTP), Axum server, and ErgoStudio |
| CozoDB | Temporal queries & graph algorithms | Transaction-time version records (`AS OF`) and snapshot-consistent `GraphSnapshotView` for algorithms |
| HelixDB | Hybrid graph & vector search | Native `VECTOR` values, exact & HNSW indexes, and BM25 inverted index composed in query pipelines |

### Extended Research References (Phases 10–15)

None of the capabilities in Phases 10–15 are claimed to be unprecedented; each synthesizes established systems and peer-reviewed database research into ErgoDB's unified Rust property graph architecture.

| Phase | Systems & Academic Work Studied | Original ErgoDB Synthesis |
| --- | --- | --- |
| Phase 10 (ErgoTrace & ErgoWhy) | Green, Karvounarakis & Tannen (*Provenance Semirings*, PODS 2007); Chapman & Jagadish (*Why Not?*, SIGMOD 2009); **ProvSQL** (Senellart et al.); query execution profilers (Neo4j `PROFILE`) | Optional zero-overhead executor trace sink + bounded step recorder + lineage/witness tracking (`WHY`) and bounded predicate/join-rejection explanations (`WHY NOT`) over property graph operators |
| Phase 11 (ErgoVersion) | **Dolt** (content-addressed Prolly Trees for SQL); **TerminusDB** (append-only immutable layer DAG for knowledge graphs); **Noms** / **lakeFS** | Immutable graph commits, named branches, CoW snapshots, name-normalized structural diffs, and 3-way merges decoupled from WAL retention |
| Phase 12 (ErgoSim) | Hypothetical "what-if" database reasoning; copy-on-write delta overlays; branch-and-isolate snapshot analytics | In-memory `OverlayGraphView` wrapping immutable `GraphSnapshotView` for hypothetical mutations, dependency failures, reachability diffs, and schema migration previews with zero base mutation |
| Phase 13 (ErgoLive) | McSherry et al. (**Differential Dataflow**, CIDR 2013); Budiu, McSherry et al. (**DBSP**, VLDB 2023); **Feldera**; **Materialize**; Neo4j CDC & Memgraph triggers/streams | Commit-ordered delta streams with resume tokens, backpressure, and restricted verifiable incremental view maintenance (verified against full recomputation) |
| Phase 14 (ErgoWasm & ErgoGuard) | **Wasmtime** (Bytecode Alliance Rust runtime, instruction fuel & `ResourceLimiter`); Wasm UDFs (e.g. ScyllaDB/PostgreSQL extensions); Angles et al. (**PG-Schema**, SIGMOD 2023); W3C **SHACL** | Feature-gated capability-sandboxed Wasm UDFs/algorithms (`fuel` + memory caps) paired with atomic pre-commit structural constraints (acyclicity, cardinality, endpoint labels, connectivity) returning violation subgraphs |
| Phase 15 (ErgoProof) | **RFC 9162** (Certificate Transparency v2.0 Merkle logs, inclusion & consistency proofs); **immudb**; **Amazon QLDB** (historical reference, AWS EOL); Tamassia authenticated data structures | Canonical graph encoding v1 + domain-separated SHA-256 Merkle snapshot roots, signed tree heads (`Ed25519`), inclusion/consistency proofs, and offline CLI/web verifier with an explicit trust model |

## 4. Proposed Cargo Workspace & Dependency DAG

Core engine crates (`ergo-core` through `ergo-algorithms`, plus Phase 10–15 engine crates) remain **synchronous and independent** of Tokio, Axum, Ratatui, and frontend code. Optional heavy runtimes (such as Wasmtime in `ergo-extension`) are feature-gated.

```mermaid
flowchart TD
  CORE["ergo-core<br/>(IDs, Value, Graph Model, Traits, Errors, Spans)"]
  STORAGE["ergo-storage<br/>(Pages, Buffer Pool, Manifest, Lock, InMem & Paged)"]
  INDEX["ergo-index<br/>(ID, Label, Type, Hash, B+Tree, Composite, FTS, HNSW)"]
  TXN["ergo-transaction<br/>(TxnId, LSN, WAL, Checkpoints, Snapshot/MVCC, Recovery)"]
  PARSER["ergo-parser<br/>(ErgoQL Lexer, Parser, AST, Diagnostics)"]
  ALGOS["ergo-algorithms<br/>(BFS, DFS, Dijkstra, A*, SCC, WCC, PageRank, Louvain)"]
  PLANNER["ergo-planner<br/>(Analyzer, Logical/Physical Plans, Optimizer, Cache)"]
  EXEC["ergo-executor<br/>(Operators, Expressions, Cancellation, PROFILE)"]
  SDK["ergo-sdk<br/>(ErgoDb, CommitCoordinator, Security, IO, Backup, Temporal)"]
  SERVER["ergo-server<br/>(Axum REST, WebSocket, OpenAPI, Auth, TLS, Studio Assets)"]
  CLI["ergo-cli<br/>(ErgoShell REPL, Ratatui Monitor, Subcommands)"]
  STUDIO["studio/<br/>(Next.js + TS + Monaco + Sigma.js + Recharts)"]

  TRACE["ergo-trace (P10)<br/>(Step Sink, Bounded Recorder, Replay)"]
  PROV["ergo-provenance (P10)<br/>(WHY / Bounded WHY NOT)"]
  VER["ergo-version (P11)<br/>(Commits, Branches, CoW, 3-Way Merge)"]
  SIM["ergo-simulation (P12)<br/>(OverlayGraphView, What-If, Impact)"]
  REACT["ergo-reactive (P13)<br/>(Delta Streams, IVM, Backpressure)"]
  EXT["ergo-extension (P14)<br/>(Wasmtime UDFs, Fuel, Caps)"]
  GUARD["ergo-constraints (P14)<br/>(Acyclic, Cardinality, Endpoint, Conn.)"]
  PROOF["ergo-proof (P15)<br/>(Canonical Hash, Merkle, Ed25519 Proofs)"]

  STORAGE --> CORE
  INDEX --> CORE
  INDEX --> STORAGE
  TXN --> CORE
  PARSER --> CORE
  ALGOS --> CORE
  PLANNER --> CORE
  PLANNER --> PARSER
  EXEC --> CORE
  EXEC --> PARSER
  EXEC --> PLANNER
  EXEC --> ALGOS
  TRACE --> CORE
  PROV --> CORE
  PROV --> TRACE
  EXEC -.->|"optional TraceSink hook"| TRACE
  VER --> CORE
  VER --> TXN
  SIM --> CORE
  SIM --> ALGOS
  REACT --> CORE
  REACT --> PLANNER
  EXT --> CORE
  GUARD --> CORE
  GUARD --> ALGOS
  PROOF --> CORE
  SDK --> CORE
  SDK --> STORAGE
  SDK --> INDEX
  SDK --> TXN
  SDK --> PARSER
  SDK --> PLANNER
  SDK --> EXEC
  SDK --> ALGOS
  SDK --> TRACE
  SDK --> PROV
  SDK --> VER
  SDK --> SIM
  SDK --> REACT
  SDK --> EXT
  SDK --> GUARD
  SDK --> PROOF
  SERVER --> CORE
  SERVER --> SDK
  CLI --> CORE
  CLI --> SDK
  CLI --> SERVER
  CLI --> PARSER
  STUDIO -.->|"REST + WS /api/v1"| SERVER
```

> **Note on Dependency Hygiene:** Notice the DAG stays strictly acyclic (11 core/interface crates in Phases 2–7 + 8 extension crates in Phases 10–15 = **19 workspace crates total**). `ergo-transaction` defines `RecoveryTarget` and commit hooks implemented by `ergo-sdk`; `ergo-algorithms`, `ergo-simulation`, `ergo-constraints`, `ergo-extension`, and `ergo-proof` operate over read-only snapshot traits defined in `ergo-core` (never reaching into `ergo-storage` internals). `ergo-executor` calls an optional, feature/flag-gated `TraceSink` trait so normal queries incur minimal overhead. In `ergo-extension`, Wasmtime itself contains internal `unsafe` code as a third-party dependency, while ErgoDB's crate glue preserves `unsafe_code = "forbid"` and is isolated behind a Cargo feature flag (`wasm-extensions`).

## 5. Planned Repository Layout

```text
ergoDB/
  Cargo.toml              # Added in Phase 2 once crates exist
  rustfmt.toml
  clippy.toml
  ergodb.example.toml
  .editorconfig
  .gitignore
  README.md
  ARCHITECTURE.md
  IMPLEMENTATION_PLAN.md
  CHANGELOG.md
  CONTRIBUTING.md
  SECURITY.md
  crates/
    ergo-core/
    ergo-storage/
    ergo-transaction/
    ergo-index/
    ergo-parser/
    ergo-planner/
    ergo-executor/
    ergo-algorithms/
    ergo-sdk/
    ergo-server/
    ergo-cli/
    # Phases 10–15 differentiated modules
    ergo-trace/           # Phase 10
    ergo-provenance/      # Phase 10
    ergo-version/         # Phase 11
    ergo-simulation/      # Phase 12
    ergo-reactive/        # Phase 13
    ergo-extension/       # Phase 14
    ergo-constraints/     # Phase 14
    ergo-proof/           # Phase 15
  studio/
  benchmarks/
  fuzz/
  datasets/
  examples/
  tests/
  docs/
    ergoql.md
    storage-format.md
    transactions.md
    api.md
    benchmarks.md
    replication-design.md
  scripts/
  docker/
```

## 6. Core Subsystem Designs

- **Data Model (`ergo-core`):** Labeled property graph with stable `NodeId`/`EdgeId`, multiple labels per node, directed typed edges with optional weight, self-loops, parallel edges, configurable `Restrict`/`Detach` deletion, creation/modification metadata, and 12 native value types (`Null`, `Bool`, `Int`, `Float`, `String`, `Bytes`, `Date`, `DateTime`, `Duration`, `List`, `Map`, `Vector`). Large strings, byte slices, and vectors use `Arc`-backed immutable sharing.
- **Storage (`ergo-storage`):** Versioned paged binary files with CRC32 headers, configurable power-of-two page size (default 8192 bytes), Clock/LRU-2 buffer pool, dirty-page tracking, chained overflow property pages, OS advisory file locking (`std::fs::File::try_lock()`), offline/snapshot integrity checker, and compaction. See [docs/storage-format.md](docs/storage-format.md).
- **Transactions (`ergo-transaction`):** No-steal write-set buffering, force-WAL commit ordering, segmented CRC32-framed WAL, explicit durability policies (`sync` default), snapshot isolation with first-committer-wins conflict detection, checkpointing, and idempotent redo crash recovery. See [docs/transactions.md](docs/transactions.md).
- **ErgoQL Pipeline (`ergo-parser`, `ergo-planner`, `ergo-executor`):** Query string → Lexer → Parser → AST → Semantic Analyzer → Logical Plan → Cost-Based Optimizer → Physical Plan → Pull Executor → Result Set, with `EXPLAIN` and `PROFILE`. See [docs/ergoql.md](docs/ergoql.md).
- **Indexing (`ergo-index`):** Primary ID, label, edge-type, hash equality, paged B+Tree range, composite, and vertex-centric adjacency indexes; uniqueness/required-property constraints; Phase 8 BM25 inverted index and exact/HNSW vector indexes.
- **Analytics (`ergo-algorithms`):** Snapshot-consistent native traversal, pathfinding, connectivity, centrality, community detection, and similarity algorithms callable from Rust SDK and ErgoQL `CALL ergo.*`.
- **Interfaces (`ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`):** Embedded Rust facade, Axum REST/WebSocket/OpenAPI server (see [docs/api.md](docs/api.md)), ErgoShell REPL with Ratatui monitoring, and Next.js **ErgoStudio** (white/porcelain `#F7F7F8`–`#FFFFFF` editorial theme with obsidian-black `#0A0A0B` ink/hero contrast, local Geist + Geist Mono fonts, violet `#6D28D9` & semantic signal colors, React Bits–inspired motion primitives, shadcn/ui, offline self-hosted Monaco, Sigma.js v3/Graphology, and Recharts). Static Next.js export (`output: 'export'`) can be embedded via optional `embedded-studio` feature.
- **Security:** Loopback-by-default, Argon2id password hashing, RBAC (`ReadOnly`, `Writer`, `Admin`), optional Rustls TLS, CORS allowlists, rate/body limits, audit logs with redaction. See [SECURITY.md](SECURITY.md).
- **Replication (Phase 9):** Draft design only until single-node durability passes full verification. See [docs/replication-design.md](docs/replication-design.md).

## 7. Architectural Prerequisites in Phases 2–9 for Phases 10–15

Audit of the completed Phase 2 code (`ergo-core`, `ergo-storage`) and planned Phases 3–9 surfaced concrete prerequisites so future modules reuse existing infrastructure cleanly without disruptive rewrites:

| Prerequisite | Source Phase / File | Required By | Action |
| --- | --- | --- | --- |
| Expand `GraphSnapshotView` with `get_node`, `get_edge`, `all_edge_ids`, and catalog name resolution (or add companion `ReadableGraphView` trait) | Phase 2/3 (`crates/ergo-core/src/graph.rs`) | Phases 11, 12, 14, 15 | Extend trait before implementing `ergo-algorithms` / `ergo-sdk` wrappers; current trait lacks `get_node`, `get_edge`, and `all_edge_ids` |
| Propagate real `Lsn` into `BufferPool::with_page_mut` (currently `Lsn(0)`) | Phase 3 (`crates/ergo-storage/src/paged.rs`) | Phase 3, 11, 15 | Wire real committed/redo LSNs for idempotent recovery and deterministic commit anchoring |
| Typed commit-ordered mutation delta + pre-commit validator hook (`CommitHook`) | Phase 3 (`ergo-transaction`, `ergo-sdk`) | Phases 11, 13, 14, 15 | Emit `{txn_id, commit_ts, before/after deltas}` atomically; invoke `PreCommitValidator` inside the commit critical section before WAL force |
| Preserve entity lineage (`NodeId`/`EdgeId`) through intermediate executor tuples until final projection | Phase 4 (`ergo-planner`, `ergo-executor`) | Phase 10, 13 | Keep source entity IDs addressable in operator rows so provenance and IVM retraction do not lose lineage |
| Optional zero-overhead `TraceSink` instrumentation in executor | Phase 4 (`ergo-executor`) | Phase 10 | Gate tracing behind a compile-time/bool-checked fast path so untraced queries pay negligible overhead |
| Name-normalized canonical encoding v1 (do **not** hash raw `Value::encode`, which keeps `-0.0` bits and local `u32` catalog IDs) | Phase 2/15 (`crates/ergo-core/src/value.rs`) | Phases 11, 15 | Define `CanonicalEncoder` resolving `LabelId`/`RelTypeId`/`PropKeyId` to UTF-8 names, normalizing `-0.0` → `+0.0`, sorting entities/labels/keys, and domain-separating hashes |
| Keep version/history storage strictly separate from WAL retention | Phase 8 (`ergo-sdk`, `data/versions/`, `data/temporal/`) | Phases 11, 15 | Truncating/rotating `wal/` segments must never discard committed graph versions, branches, or proof roots |
| Capability-scoped read/write context & externalized signing key custody | Phase 7 (`security.rs`) | Phases 11, 13, 14, 15 | Reuse RBAC scopes for Wasm capability grants, branch protection, reactive stream ACLs; never persist Ed25519 private signing keys inside graph data files |
| Overlay-aware graph canvas & pluggable step/diff panel slots | Phase 6 (`studio/`) | Phases 10, 11, 12, 13, 15 | Support visual node/edge status flags (`visited`, `rejected`, `added`, `removed`, `modified`, `violating`, `simulated`) in Sigma.js styling |

*(Note: Phase 2's decision to preserve stable, non-reused `NodeId`/`EdgeId` values directly benefits Phases 10–15: trace replay, 3-way merge identity, overlay shadowing, and Merkle leaf keys all rely on stable IDs.)*

## 8. Differentiated Subsystem Architecture (Phases 10–15)

### Phase 10 — ErgoTrace & ErgoWhy (`ergo-trace`, `ergo-provenance`)
- **Tracing & Debugger:** Pull-operator wrappers invoke `TraceSink` only when a query runs under `TRACE` / `DEBUG`. Records bounded ring/buffer events (`EnterOp`, `EmitRow`, `RejectCandidate { reason }`, `ExpandEdge`, `ExitOp`) with configurable `max_trace_events` and `max_trace_bytes` so pathological queries never OOM. Supports step-next, breakpoint by operator/node/label, rewind over recorded trace frames, and deterministic trace replay against the captured snapshot ID.
- **Provenance (`WHY` & Bounded `WHY NOT`):** Forward `WHY` tracks witness subgraphs (edges/nodes/properties that produced each output row, inspired by semiring provenance). Reverse `WHY NOT` operates strictly over a **bounded candidate horizon** (configurable max candidates / hops / frontier nodes) and attributes omission to the first failing stage: missing label, predicate filter mismatch, join mismatch, missing edge/type, hop-limit cutoff, or `LIMIT`/`DISTINCT` pruning. Unbounded global `WHY NOT` is explicitly rejected with a diagnostic limit message.

```mermaid
flowchart LR
  Q["ErgoQL Query (TRACE / WHY / WHY NOT)"] --> EXEC["ergo-executor<br/>(Optional TraceSink)"]
  EXEC -->|"Normal query"| FAST["Fast Path<br/>(no event allocation)"]
  EXEC -->|"Tracing enabled"| SINK["ergo-trace<br/>(Bounded Recorder & Stepper)"]
  SINK --> PROV["ergo-provenance<br/>(Witness DAG / Bounded Rejection)"]
  SINK --> CLI["ErgoShell Step Inspector"]
  PROV --> STUDIO["ErgoStudio Visual Trace<br/>(Visited / Rejected Overlay)"]
```

### Phase 11 — ErgoVersion (`ergo-version`)
- **Model:** Persistent commit DAG (`data/versions/`) storing immutable graph commit metadata (`CommitId` hash, parents, author, timestamp, message, schema version, delta/snapshot root). Named mutable branch refs (`main`, `feature/*`) advance atomically with compare-and-swap semantics.
- **Copy-on-Write Snapshots & Diffs:** Commits share unchanged structural chunks/segments via content-addressed or delta-chained layers (retaining compatibility with `StorageBackend` without replacing `PagedStorage` in-place pages). Structural diffs compare two commits at node, edge, and property granularity using UTF-8 label/type/property names rather than raw local IDs.
- **Three-Way Merge:** Finds lowest common ancestor (`LCA`), applies non-overlapping deltas from `ours` and `theirs`, and emits explicit typed conflicts (`PropertyConflict`, `DeleteModifyConflict`, `LabelConflict`, `EdgeEndpointConflict`, `ConstraintConflict`). Supports pluggable resolution strategies (`ours`, `theirs`, `manual`, abort) and runs Phase 14 structural constraints (if enabled) before committing the merge.

### Phase 12 — ErgoSim (`ergo-simulation`)
- **Zero-Mutation Overlay:** `OverlayGraphView` implements `GraphSnapshotView` (plus node/edge getters) wrapping any immutable base snapshot (`Arc<dyn ReadableGraphView>`) plus a bounded local delta map (virtual inserted nodes/edges, tombstone masks for simulated failures, overridden labels/properties/weights). Adjacency queries merge base incident lists with overlay inserts and filter tombstones in memory. **No base storage write path is reachable from `OverlayGraphView`.**
- **Analytics & Migration Previews:** Runs `ergo-algorithms` identically against base and overlay snapshots to emit structured before/after deltas (reachability loss, newly disconnected components, PageRank shifts, shortest-path detours, schema validation impact previews).

```mermaid
flowchart TD
  BASE["Immutable Base Snapshot<br/>(Read-Only)"] --> VIEW["OverlayGraphView"]
  DELTA["Hypothetical Delta<br/>(+/- Nodes, Edges, Props, Failures)"] --> VIEW
  VIEW --> ALGO["ergo-algorithms / Validator"]
  BASE --> ALGO_BASE["Baseline Run"]
  ALGO --> CMP["Before vs After Diff Report"]
  ALGO_BASE --> CMP
  CMP --> UI["ErgoStudio Side-by-Side Comparison"]
```

### Phase 13 — ErgoLive (`ergo-reactive`)
- **Change Stream Backbone:** Builds directly on Phase 8 commit-ordered mutation streams (monotonic resume tokens, durable ring/log window, RBAC filtering).
- **Bounded Incremental View Maintenance (IVM):** Inspired by Differential Dataflow and DBSP, models updates as signed multiplicities (`+1` insert / `-1` retract) applied strictly in commit order. Initial verifiable query fragment covers single-label filters, equality/range projections, 1-hop and fixed-depth joins, simple `COUNT`/`SUM`/`MIN`/`MAX` aggregations, and restricted incremental graph algorithms (e.g., degree counts, connected components / reachability on bounded subgraphs) — rejecting unsupported arbitrary recursive patterns explicitly rather than serving wrong deltas.
- **Backpressure & Safety:** Per-subscription bounded queues (`DropOldest` vs `PauseWithResync` vs `Disconnect`), memory ceilings, and periodic differential cross-checks against full recomputation in tests.

### Phase 14 — ErgoWasm & ErgoGuard (`ergo-extension`, `ergo-constraints`)
- **ErgoWasm (`ergo-extension`):** Feature-gated (`wasm-extensions`) **Wasmtime** host exposing a versioned, capability-based ABI: extensions declare required capabilities (`read_nodes`, `read_edges`, `labels: [...]`, no filesystem, no network, no clock unless granted). Enforces strict **instruction fuel** limits, **`ResourceLimiter`** linear memory/table caps, epoch interruption timeout backup, semantic version tracking, and immutable registration audit entries.
- **ErgoGuard (`ergo-constraints`):** Declarative structural rules checked atomically inside `PreCommitValidator` (within the transaction commit critical section so concurrent writers cannot race past checks):
  - **Acyclicity** (`ACYCLIC [:REL_TYPE]` — incremental/affected-component DFS/cycle check)
  - **Relationship cardinality** (`min..max` per source/target label & rel type)
  - **Endpoint-label constraints** (`(:Src)-[:REL]->(:Dst)`)
  - **Connectivity constraints** (e.g., required reachability / no orphan subgraphs under scoped labels)
  - On violation, aborts atomically and returns a structured **violation subgraph** (offending nodes, edges, cycle path, and constraint name).

### Phase 15 — ErgoProof (`ergo-proof`)
- **Canonical Encoding v1:** Independent of `Value::encode`, deterministically encodes every live node/edge with UTF-8 label/type/property names, sorted lists/keys, canonical `-0.0` → `+0.0`, finite numeric checks, and domain-separated SHA-256 leaf/interior tags (`0x00 || leaf_bytes`, `0x01 || left || right`, following RFC 9162 conventions to block second-preimage attacks).
- **Authenticated Snapshots & Commit Log:** Computes a Merkle tree root over sorted entity leaves for snapshot inclusion proofs, plus an append-only commit log Merkle tree yielding **consistency proofs** (proving a newer commit history extends an older one without rewriting past entries).
- **Signing & Offline Verification:** Signs snapshot/tree heads using **Ed25519** (`ed25519-dalek` or equivalent audited RustCrypto crate). Private keys reside strictly outside database data directories (OS keystore/env/file with restricted perms). An offline verifier (`ergodb proof verify`) validates proofs using only the public key, exported proof bundle, and trusted root anchor.
- **Explicit Trust Model & Non-Goals:**
  - *Detects:* bit flips, unauthorized record edits/deletes, silent history rewrites, forged inclusion claims relative to a pinned root/public key.
  - *Does NOT protect against:* a compromised host/operator who possesses the private signing key (unless tree heads are externally anchored/witnessed by clients or an external log), side-channel leakage, or confidentiality (ErgoProof provides integrity/authenticity, not encryption).

## 9. Cross-Phase Integration Matrix (Phases 10–15)

| Crate / Phase | `StorageBackend` / `GraphSnapshotView` | `ergo-transaction` | ErgoQL (`parser`/`planner`/`executor`) | `ergo-sdk` | `ergo-server` (REST / WS) | `ergo-cli` (ErgoShell) | `studio/` (ErgoStudio) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **P10** `ergo-trace` / `ergo-provenance` | Read-only snapshot ID & entity lookup | Replays against pinned snapshot `read_ts` | `TRACE`, `DEBUG`, `WHY`, `WHY NOT` + `TraceSink` | `trace()`, `explain_why()`, `explain_why_not()` | `POST /api/v1/trace`, `/why`, `/ws/trace` | `:trace`, `:step`, `:why`, ASCII rejection path | Interactive debugger, visited/rejected graph overlay |
| **P11** `ergo-version` | CoW snapshot adapter implementing readable view | Commit hook captures committed deltas; decoupled from WAL | `BRANCH`, `COMMIT`, `DIFF`, `MERGE`, `AT COMMIT` | `branch()`, `commit()`, `diff()`, `merge()` | `/api/v1/branches`, `/commits`, `/diff`, `/merge` | `:branch`, `:commit`, `:diff`, `:merge`, `:log` | Commit DAG graph, visual diff & conflict resolver |
| **P12** `ergo-simulation` | `OverlayGraphView` over immutable snapshot | Zero write txns acquired; read snapshot only | `SIMULATE { ... } RETURN ...` / `CALL ergo.sim.*` | `simulate(overlay)` | `POST /api/v1/simulate` | `:sim`, JSON/table before-after diff | Split before/after canvas, failure-injection tools |
| **P13** `ergo-reactive` | Reads baseline snapshot + delta stream | Subscribes post-commit ordered delta feed | `SUBSCRIBE MATCH ...` / `CREATE LIVE VIEW` | `subscribe()`, `live_view()` | `/api/v1/live-views`, `/ws/live/{id}` | `:watch`, live Ratatui feed | Live updating graph & subscription health panel |
| **P14** `ergo-extension` / `ergo-constraints` | Capability-scoped read-only snapshot | `PreCommitValidator` inside commit critical section | `CALL wasm.<fn>(...)`, `CREATE CONSTRAINT ...` | `register_extension()`, `add_constraint()` | `/api/v1/extensions`, `/api/v1/constraints` | `:ext`, `:constraints`, violation subgraph dump | Extension registry/fuel panel, violation highlighter |
| **P15** `ergo-proof` | Scans sorted live snapshot via canonical encoder | Anchors commit Merkle root on commit | `SHOW PROOF`, `VERIFY SNAPSHOT`, `CALL ergo.proof.*` | `export_proof()`, `verify_proof()`, `sign_head()` | `/api/v1/proofs/*`, `/api/v1/snapshots/signed` | `ergodb proof verify/inspect` (offline-capable) | Proof tree inspector, signature & anchor status |
