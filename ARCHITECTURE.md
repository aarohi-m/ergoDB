# ErgoDB Architecture

## 1. Current State (Repository Audit)

Audited on `2026-12-22`:

- Local workspace (`ergoDB`) and remote `https://github.com/aarohi-m/ergoDB.git` contained **no commits, branches, tags, `Cargo.toml`, source files, or tests**.
- Phase 1 established configuration files and architectural documentation (commit `cfac621`).
- Phase 2 implemented the virtual `Cargo.toml` workspace (Rust 2024 edition, `unsafe_code = "forbid"`), `ergo-core` (12-variant `Value`, graph model, errors, config, spans, `GraphSnapshotView`), and `ergo-storage` (`InMemoryStorage` and `PagedStorage` behind `StorageBackend`, CRC32 paged I/O, Clock buffer pool, doubly-linked adjacency lists, slotted + overflow property store with ref-counted dedup, `File::try_lock()`, atomic manifest, integrity checker, compaction). All Phase 2 fmt, clippy, unit, integration, proptest, corruption, cross-process locking, and release-build checks passed.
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

## 4. Proposed Cargo Workspace & Dependency DAG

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
  SDK --> CORE
  SDK --> STORAGE
  SDK --> INDEX
  SDK --> TXN
  SDK --> PARSER
  SDK --> PLANNER
  SDK --> EXEC
  SDK --> ALGOS
  SERVER --> CORE
  SERVER --> SDK
  CLI --> CORE
  CLI --> SDK
  CLI --> SERVER
  CLI --> PARSER
  STUDIO -.->|"REST + WS /api/v1"| SERVER
```

Notice the DAG is strictly acyclic: `ergo-transaction` defines a `RecoveryTarget` trait implemented by `ergo-sdk`, and `ergo-algorithms` operates solely on the `GraphSnapshotView` trait defined in `ergo-core`.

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
- **Interfaces (`ergo-sdk`, `ergo-server`, `ergo-cli`, `studio/`):** Embedded Rust facade, Axum REST/WebSocket/OpenAPI server (see [docs/api.md](docs/api.md)), ErgoShell REPL with Ratatui monitoring, and Next.js ErgoStudio (dark near-black `#09090B`, Geist + Mono, electric purple `#8B5CF6`, Monaco + Sigma.js/Graphology + Recharts + Motion). Static Next.js export (`output: 'export'`) can be embedded via optional `embedded-studio` feature.
- **Security:** Loopback-by-default, Argon2id password hashing, RBAC (`ReadOnly`, `Writer`, `Admin`), optional Rustls TLS, CORS allowlists, rate/body limits, audit logs with redaction. See [SECURITY.md](SECURITY.md).
- **Replication (Phase 9):** Draft design only until single-node durability passes full verification. See [docs/replication-design.md](docs/replication-design.md).
