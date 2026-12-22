# ErgoDB

**ErgoDB** is a standalone, local-first labeled property graph database designed in Rust. It is not a wrapper around Neo4j, PostgreSQL, SQLite, Firebase, or another existing database engine.

> **Project Status:** Phase 1 (Configuration, Documentation, and Repository Hygiene) complete. No database engine crates or frontend code have been implemented yet. See [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) for the gated, phase-by-phase build roadmap.

## Planned Architecture

```mermaid
%%{init: {'theme': 'base', 'themeVariables': {'background': 'transparent', 'mainBkg': '#ffd6e7', 'primaryColor': '#ffd6e7', 'primaryBorderColor': '#f4a7c3', 'primaryTextColor': '#ffffff', 'lineColor': '#f4a7c3', 'edgeLabelBackground': 'transparent', 'clusterBkg': 'transparent'}}}%%
flowchart LR
  classDef default fill:#ffd6e7,fill-opacity:0.45,stroke:#f4a7c3,stroke-width:1.5px,color:#ffffff
  CLI["ErgoShell (CLI / TUI)"] --> SDK["ergo-sdk (ErgoDb)"]
  STUDIO["ErgoStudio (Next.js)"] -->|"REST + WebSocket"| SERVER["ergo-server (Axum)"]
  SERVER --> SDK
  SDK --> PARSER["ergo-parser"]
  SDK --> PLANNER["ergo-planner"]
  SDK --> EXEC["ergo-executor"]
  EXEC --> ALGOS["ergo-algorithms"]
  SDK --> TXN["ergo-transaction (WAL / SI)"]
  SDK --> INDEX["ergo-index (B+Tree / Hash / FTS / HNSW)"]
  SDK --> STORAGE["ergo-storage (Paged / In-Memory)"]
  STORAGE --> CORE["ergo-core"]
```

## Planned Capabilities

- **Native Labeled Property Graph:** Nodes with multiple labels, directed edges with optional weights, self-loops, parallel edges, doubly-linked outgoing/incoming adjacency lists, and typed native values (`NULL`, `BOOLEAN`, `INTEGER`, `FLOAT`, `STRING`, `BYTES`, `DATE`, `DATETIME`, `DURATION`, `LIST`, `MAP`, `VECTOR`).
- **Dual Storage Modes:** Shared logical backend supporting both in-memory testing and persistent page-based binary storage with CRC32 checksums, buffer pool eviction, overflow property chaining, and OS file locking.
- **Transactions & Crash Recovery:** `BEGIN`/`COMMIT`/`ROLLBACK`, snapshot isolation with first-committer-wins conflict detection, CRC32-framed segmented WAL with explicit durability policies, checkpointing, and crash recovery verified by real process termination.
- **ErgoQL Query Language:** Original declarative graph query language with full pipeline (lexer → parser → AST → semantic analyzer → logical plan → optimizer → physical plan → executor), `EXPLAIN`, and `PROFILE`.
- **Indexing & Constraints:** Primary ID, label, edge-type, hash equality, paged B+Tree range, composite, and vertex-centric adjacency indexes, plus uniqueness and required-property constraints.
- **Graph Analytics:** Snapshot-consistent native algorithms (BFS, DFS, BiBFS, Dijkstra, A*, WCC, SCC, cycle detection, topological sort, degree/betweenness/closeness centrality, PageRank, Louvain, triangle counting, Jaccard similarity).
- **Embedded, Server & Terminal Modes:** Unified `ErgoDb` Rust library, Axum REST/WebSocket/OpenAPI server, **ErgoShell** REPL with optional Ratatui dashboard, and **ErgoStudio** web UI (Next.js, Monaco, Sigma.js, Recharts).
- **Advanced Extensions (Phase 8):** BM25 full-text search, exact & HNSW vector search, hybrid search pipelines, transaction-time temporal graphs (`AS OF`), and commit-ordered change streams.

## Documentation

| Document | Purpose |
| --- | --- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Current state, crate boundaries, storage/execution architecture, and reference synthesis |
| [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) | Gated 9-phase engineering roadmap and verification criteria |
| [docs/storage-format.md](docs/storage-format.md) | On-disk directory layout, page headers, WAL frame format, and checksum specs |
| [docs/transactions.md](docs/transactions.md) | Snapshot isolation, durability policies, checkpointing, and recovery semantics |
| [docs/ergoql.md](docs/ergoql.md) | ErgoQL language specification, grammar overview, and planned syntax |
| [docs/api.md](docs/api.md) | Planned HTTP REST, WebSocket, and OpenAPI v1 contract |
| [docs/benchmarks.md](docs/benchmarks.md) | Reproducible benchmarking methodology (no results fabricated or published yet) |
| [docs/replication-design.md](docs/replication-design.md) | Phase 9 draft RFC for experimental replication and clustering |
| [SECURITY.md](SECURITY.md) | Security model, authentication/RBAC plan, and vulnerability reporting |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Development workflow, coding standards, and phase verification gates |
| [CHANGELOG.md](CHANGELOG.md) | Release and milestone history |

## Configuration

Copy [ergodb.example.toml](ergodb.example.toml) to `ergodb.toml` once the `ergodb` binary is built in Phase 5. The example file defaults to loopback binding (`127.0.0.1`), `durability = "sync"`, `page_size = 8192`, and contains no credentials or secrets.

## License

Pending project owner confirmation. No `LICENSE` file has been added yet.
