# ErgoDB Replication & Clustering Design (Draft RFC — Phase 9)

> **Status:** Early draft outline only. **Do not implement** distributed storage, replication, or Raft consensus until the single-node engine (Phases 2–8) has verified durability, snapshot isolation, checkpointing, and crash-recovery guarantees.

## Entry Gate Checklist (Must Pass Before Phase 9 Implementation)

- [ ] Phase 2 storage integrity and corruption tests pass.
- [ ] Phase 3 real subprocess crash-recovery tests pass under `durability = "sync"`.
- [ ] Phase 4 index consistency holds across commit, rollback, deletion, and recovery.
- [ ] Phase 7 backup/restore integrity checks and sustained concurrency benchmarks pass.

## Planned Architecture Topics (To Be Expanded in Phase 9)

1. **Primary-Replica WAL Shipping:** Asynchronous and semi-synchronous streaming of CRC32-framed WAL segments using monotonic `Lsn` positions for read scaling and warm standbys.
2. **Consensus Group Design:** Raft-based leader election, log matching, snapshot installation, term fencing against split-brain writes, and membership changes.
3. **Graph Partitioning Trade-offs:** Comparing edge-cut vs vertex-cut partitioning, cross-shard adjacency routing, supernode skew mitigation, and distributed transaction protocols (2PC vs deterministic ordering).
4. **Failure Matrix:** Network partitions, slow/stale followers, leader crashes during commit, corrupt snapshot transfer, clock skew, and quorum loss behavior.
5. **Wire Protocol & Versioning:** Versioned binary replication envelopes with explicit downgrade/compatibility rules.
