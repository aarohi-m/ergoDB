# ErgoDB Benchmarking Methodology

> **Status:** No benchmark results have been recorded yet. ErgoDB engine crates have not been implemented. This document will be populated strictly with real, reproducible measurements starting in Phase 7.

## Target Hardware Baseline (Local Audit)

- **OS:** Windows 11 Home (x86_64)
- **CPU:** Intel Core i5-1235U (12 logical cores: 4P + 8E)
- **RAM:** 15.69 GiB
- **Storage:** NTFS (local SSD)
- **Rust:** `1.97.1` (`stable-x86_64-pc-windows-msvc`)

## Planned Datasets (Deterministic Generators)

| Scale | Nodes | Edges | Notes |
| --- | --- | --- | --- |
| Small | 1,000 | 10,000 | Always runs locally and in CI |
| Medium | 10,000 | 100,000 | Standard local benchmark suite |
| Large | 100,000 | 1,000,000 | Run locally when RAM/time permit |

## Planned Workloads

1. Node insertion (single & batched)
2. Edge insertion (single & batched)
3. Bulk ingestion (JSONL / CSV)
4. Indexed node lookup (hash & B+Tree)
5. One-hop traversal
6. Multi-hop traversal (`*1..3`)
7. Concurrent reads
8. Concurrent writes (conflict rate noted)
9. Query parsing
10. Query optimization
11. PageRank
12. Shortest path (BFS & Dijkstra)
13. Crash recovery duration (after controlled unclean exit)
14. Memory footprint & database file size

## Metrics To Report

- Throughput (operations/sec)
- Latency percentiles (`p50`, `p95`, `p99`)
- Peak RSS / memory usage
- Database file size (`nodes.dat`, `edges.dat`, `properties.dat`, `indexes/`, `wal/`)
- CPU utilization
- Buffer pool hit rate
- Startup and crash recovery duration

## Reproduction Commands (Available in Phase 7)

```powershell
cargo bench --workspace
```

Every published result must include the exact commit hash, durability policy (`sync` vs `batch_sync` vs `none`), page size, buffer pool size, dataset seed, and exact command executed. No synthetic or comparative claims against external databases will be published without reproducible evidence.
