# ErgoDB Transaction & Durability Semantics

> **Status:** Core transaction manager, WAL, checkpointing, Snapshot Isolation (`VersionStore` + First-Committer-Wins), and crash recovery are implemented and verified in `ergo-transaction` (Phase 3). Integration with secondary indexes (`ergo-index`), ErgoQL execution (`ergo-executor`), and unified `ErgoDb` (`ergo-sdk`) is scheduled for Phases 4–5. Full ACID compliance is **not** claimed until integrated index + query + crash tests pass.

## Execution Model

ErgoDB targets **no-steal write-set buffering + force-WAL commit**:

1. **Begin:** A transaction receives a `TxnId` and captures a `read_ts` equal to the latest committed transaction timestamp.
2. **Read:** Queries observe committed versions visible at `read_ts` plus the transaction's own uncommitted write-set (for `ReadWrite` transactions). Concurrent readers never block each other or writers.
3. **Write:** Mutations accumulate in a transaction-local write-set. Uncommitted writes never modify on-disk data pages. `ReadOnly` transactions reject mutation attempts immediately.
4. **Commit Validation:** Under a brief commit gate, ErgoDB validates:
   - Transaction has not exceeded its timeout.
   - No entity ID or constrained unique index key in the write-set was committed by another writer with `commit_ts > read_ts` (First-Committer-Wins).
   - Required properties, property types, and uniqueness constraints hold.
5. **WAL Force & Acknowledge:** All mutation records plus a `Commit` record are appended to the WAL with CRC32 frames. Under the default `durability = "sync"` policy, `sync_all()` (`FlushFileBuffers` on Windows, `fsync` on Unix) must succeed **before** `COMMIT` returns `Ok`.
6. **Apply & Publish:** Mutations apply to storage pages/buffer pool and secondary indexes, and `commit_ts` advances atomically so new snapshots observe all changes together.
7. **Rollback:** Discards the local write-set and releases reservations without mutating disk pages.

## Durability Policies

| Policy | Behavior | Intended Use |
| --- | --- | --- |
| `sync` (default) | Calls `sync_all()` on WAL before acknowledging `COMMIT` | Normal persistent production/local operation |
| `batch_sync` | Explicit opt-in group-commit window (`batch_sync_ms`) | High-throughput ingestion when bounded loss window is acceptable |
| `none` | Explicit opt-in; no `sync_all()` barrier on commit | Volatile tests and microbenchmarks only (not crash-durable) |

## Checkpointing

1. Flush all committed dirty buffer-pool pages to their data files.
2. Call `sync_all()` on every modified data/index file.
3. Write `CheckpointEnd` containing the checkpoint LSN to the WAL and `sync_all()`.
4. Atomically write and rename `manifest` and `checkpoint.meta`.

## Crash Recovery

On database open:

1. Acquire exclusive OS lock on `data/LOCK` (`std::fs::File::try_lock()`).
2. Read and checksum-verify `manifest`.
3. Scan WAL segments beginning at `manifest.checkpoint_lsn`, checking frame magic, version, `payload_len` guard, and CRC32.
4. Stop at an incomplete, truncated, or corrupt WAL tail; record truncation diagnostics and truncate the tail to the last valid frame offset before accepting new writes.
5. Partition scanned transactions into **committed** (possessing a valid `Commit` record) and **uncommitted** (missing `Commit` or marked `Abort`).
6. Idempotently redo committed mutations (guarded by `page_lsn` / record state), restore ID/TXN counters, and verify/update indexes.

## Planned Isolation & Limits

- **Target guarantee (once verified in Phase 3):** Atomic multi-entity/index commits, **Snapshot Isolation** (no dirty reads, non-repeatable reads, or lost updates), and durable commits under `durability = "sync"`.
- **Known limitation of Snapshot Isolation:** Write skew anomalies across disjoint write sets are possible unless serializable predicate locking is explicitly added and verified.
- ErgoDB will **not** claim full ACID compliance or serializability until test suites verify each claim.
