# ErgoDB Storage Format Specification (Draft — Phase 2/3)

> **Status:** Design specification. Implementation starts in Phase 2 (`ergo-storage`) and Phase 3 (`ergo-transaction`).

## Directory Layout

```text
data/
  LOCK                    # Exclusive advisory lock via std::fs::File::try_lock()
  manifest                # Atomic metadata file (magic "ERGO", version, page size, counters, crc32)
  nodes.dat               # Paged node records
  edges.dat               # Paged edge records with doubly-linked out/in adjacency pointers
  properties.dat          # Slotted property pages + chained overflow pages (+ optional dedup)
  indexes/
    catalog.dat           # Interned label/type/property-key maps, index defs, constraints, stats
    idx_<id>.dat          # Paged B+Tree ordered range / composite / vertex-centric indexes
    fts_<id>.dat          # Phase 8 inverted index & BM25 document lengths
    vec_<id>.dat          # Phase 8 fixed-dimension vector slabs & HNSW graph layers
    users.dat             # Phase 7 Argon2id user credentials & RBAC role grants
  wal/
    wal_<seg:016x>.log    # Append-only segmented WAL files (default 64 MiB per segment)
    checkpoint.meta       # Latest committed checkpoint descriptor (atomic replace)
  snapshots/              # Consistent backup bundles and Phase 8 temporal archives
```

## Page Format

Default page size is `8192` bytes. Supported values fixed at `init`: `4096`, `8192`, `16384`, `32768` bytes. All integers are **little-endian**.

| Byte Offset | Size | Field | Description |
| --- | --- | --- | --- |
| `0..4` | 4 | `magic` | Fixed ASCII bytes `"ERGP"` |
| `4..6` | 2 | `format_version` | `u16`, initially `1` |
| `6..8` | 2 | `page_type` | `0=Free`, `1=Node`, `2=Edge`, `3=PropSlotted`, `4=Overflow`, `5=BTreeInternal`, `6=BTreeLeaf`, `7=Meta`, `8=Fsm` |
| `8..12` | 4 | `flags` | Bit flags reserved for page-level states |
| `12..20` | 8 | `page_id` | Logical page identifier within its file |
| `20..28` | 8 | `page_lsn` | WAL LSN of the last mutation applied to this page |
| `28..32` | 4 | `crc32` | CRC32 checksum computed over `[0..28]` concatenated with `[32..page_size]` |

Every page read verifies `magic`, `format_version`, `page_id`, and `crc32`. Mismatches return a structured corruption error rather than silently propagating invalid data.

## Manifest Format

Updated atomically via write to `manifest.tmp` → `sync_all()` → atomic rename to `manifest`:

- `magic`: `"ERGO"` (4 bytes)
- `format_version`: `u16`
- `page_size`: `u32`
- `schema_version`: `u64`
- `checkpoint_lsn`: `u64`
- `next_txn_id`: `u64`
- `next_node_id`: `u64`
- `next_edge_id`: `u64`
- `next_prop_id`: `u64`
- `free_list_heads`: per-file free-page list roots
- `crc32`: CRC32 over all preceding fields

## Node & Edge Adjacency Layout

- **Nodes (`nodes.dat`):** Fixed-size slots storing `NodeId`, label list inline/pointer, `prop_head`, `first_out_edge`, `first_in_edge`, `created_at`, `updated_at`, `created_txn`, `version`, and flags (tombstone/in-use).
- **Edges (`edges.dat`):** Fixed-size slots storing `EdgeId`, `src`, `dst`, `rel_type`, optional `weight` (`f64` + presence flag), `prop_head`, `out_prev`, `out_next` (source node's outgoing chain), `in_prev`, `in_next` (destination node's incoming chain), `created_at`, `updated_at`, `created_txn`, `version`, and flags.
- **Self-loops (`src == dst`):** Maintain independent outgoing and incoming chain pointers on the same edge slot. Deletion unlinks both chains independently.
- **Parallel edges:** Multiple distinct `EdgeId` slots may connect the same `(src, dst)` pair with the same or different `rel_type`.

## Property & Overflow Storage

- Small properties live inside slotted pages (`PropSlotted`).
- Large payloads (`STRING`, `BYTES`, `LIST`, `MAP`, `VECTOR`) that exceed the inline threshold spill into chained `Overflow` pages with explicit cycle detection during integrity checks.
- Large immutable payloads may optionally be deduplicated by content hash with reference counting so updates to unrelated properties do not duplicate multi-kilobyte blobs.

## WAL Frame Format

All integers are little-endian:

| Byte Offset | Size | Field | Description |
| --- | --- | --- | --- |
| `0..4` | 4 | `magic` | Fixed ASCII bytes `"ERGW"` |
| `4..6` | 2 | `version` | `u16`, initially `1` |
| `6..8` | 2 | `record_type` | `Begin`, `InsertNode`, `UpdateNode`, `DeleteNode`, `InsertEdge`, `UpdateEdge`, `DeleteEdge`, `PutProp`, `FreeProp`, `IndexPut`, `IndexDelete`, `CatalogUpdate`, `Commit`, `Abort`, `CheckpointBegin`, `CheckpointEnd` |
| `8..16` | 8 | `lsn` | Monotonic log sequence number |
| `16..24` | 8 | `txn_id` | Owning transaction ID |
| `24..32` | 8 | `prev_lsn` | Previous LSN for the same transaction (0 if first) |
| `32..36` | 4 | `payload_len` | Payload byte length (capped by `max_frame_payload_bytes`, default 64 MiB) |
| `36..N` | `payload_len` | `payload` | Record-specific encoded bytes |
| `N..N+4` | 4 | `crc32` | CRC32 over `[0..N]` |

## Integrity Verification & Compaction

- **Integrity check** validates: page magic/version/page_id/CRC32, free-list uniqueness (no double-free or cycles), edge endpoint existence, outgoing/incoming chain symmetry, overflow chain termination, and index ↔ entity consistency.
- **Compaction** rewrites dense live records into fresh files, rebuilds adjacency pointers and free lists, verifies checksums, and swaps safely once synced.
