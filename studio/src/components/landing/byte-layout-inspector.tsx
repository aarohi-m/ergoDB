"use client";

import { useState } from "react";
import { cn } from "@/lib/utils";

interface ByteField {
  name: string;
  range: string;
  bytes: string;
  tone: string;
  note: string;
}

const PAGE_FIELDS: ByteField[] = [
  { name: "magic", range: "0..4", bytes: "4 B", tone: "bg-zinc-950 text-white", note: 'Fixed ASCII "ERGP" signature checked on every read.' },
  { name: "version", range: "4..6", bytes: "2 B", tone: "bg-violet-600 text-white", note: "Format version u16 (=1). Mismatch fails safely without silent truncation." },
  { name: "page_type", range: "6..8", bytes: "2 B", tone: "bg-sky-700 text-white", note: "Free, Node, Edge, PropSlotted, Overflow, BTreeInternal, BTreeLeaf, Meta, or Fsm." },
  { name: "flags", range: "8..12", bytes: "4 B", tone: "bg-zinc-200 text-zinc-900", note: "Reserved little-endian bitflags for page lifecycle states." },
  { name: "page_id", range: "12..20", bytes: "8 B", tone: "bg-emerald-700 text-white", note: "Logical zero-based page ID verified against requested file offset." },
  { name: "page_lsn", range: "20..28", bytes: "8 B", tone: "bg-amber-200 text-amber-950", note: "Real WAL LSN stamped on dirty write for idempotent redo recovery." },
  { name: "crc32", range: "28..32", bytes: "4 B", tone: "bg-rose-700 text-white", note: "Hardware-accelerated CRC32 over header [0..28] + entire payload [32..page_size]." },
];

const WAL_FIELDS: ByteField[] = [
  { name: "magic", range: "0..4", bytes: "4 B", tone: "bg-zinc-950 text-white", note: 'Fixed ASCII "ERGW" frame boundary sentinel.' },
  { name: "version", range: "4..6", bytes: "2 B", tone: "bg-violet-600 text-white", note: "WAL version u16 (=1). Newer versions raise FormatVersionMismatch." },
  { name: "type", range: "6..8", bytes: "2 B", tone: "bg-sky-700 text-white", note: "Begin, Insert/Update/Delete Node/Edge, IndexOp, Catalog, Commit, Abort, Checkpoint." },
  { name: "lsn", range: "8..16", bytes: "8 B", tone: "bg-emerald-700 text-white", note: "Strictly monotonic log sequence number checked during replay." },
  { name: "txn_id", range: "16..24", bytes: "8 B", tone: "bg-zinc-800 text-white", note: "Owning transaction ID (TxnId::NONE for checkpoint markers)." },
  { name: "prev_lsn", range: "24..32", bytes: "8 B", tone: "bg-zinc-200 text-zinc-900", note: "Links every mutation back through its transaction chain." },
  { name: "payload_len", range: "32..36", bytes: "4 B", tone: "bg-amber-200 text-amber-950", note: "Bounded by max_frame_payload_bytes (64 MiB default) to block forged OOM lengths." },
  { name: "crc32", range: "N..N+4", bytes: "4 B", tone: "bg-rose-700 text-white", note: "Trailing CRC32 detecting torn tails or bit flips before redo." },
];

export function ByteLayoutInspector() {
  const [mode, setMode] = useState<"page" | "wal">("page");
  const fields = mode === "page" ? PAGE_FIELDS : WAL_FIELDS;
  const [activeIdx, setActiveIdx] = useState(0);
  const selected = fields[activeIdx] ?? fields[0];

  return (
    <div className="surface-card flex h-full flex-col justify-between gap-4 rounded-2xl p-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
            Binary Format Inspector
          </p>
          <h3 className="text-base font-semibold tracking-tight text-zinc-950">
            {mode === "page" ? "32-Byte Page Header" : "36-Byte WAL Frame"}
          </h3>
        </div>
        <div className="inline-flex rounded-lg border border-zinc-200 bg-zinc-100 p-0.5 text-[11px] font-medium">
          <button
            type="button"
            aria-pressed={mode === "page"}
            onClick={() => {
              setMode("page");
              setActiveIdx(0);
            }}
            className={cn(
              "rounded-md px-2.5 py-1 transition-colors",
              mode === "page" ? "bg-zinc-950 text-white" : "text-zinc-600 hover:text-zinc-950",
            )}
          >
            ERGP
          </button>
          <button
            type="button"
            aria-pressed={mode === "wal"}
            onClick={() => {
              setMode("wal");
              setActiveIdx(0);
            }}
            className={cn(
              "rounded-md px-2.5 py-1 transition-colors",
              mode === "wal" ? "bg-zinc-950 text-white" : "text-zinc-600 hover:text-zinc-950",
            )}
          >
            ERGW
          </button>
        </div>
      </div>

      <div className="flex flex-wrap gap-1.5">
        {fields.map((f, idx) => (
          <button
            key={`${mode}-${f.name}`}
            type="button"
            onClick={() => setActiveIdx(idx)}
            aria-pressed={idx === activeIdx}
            className={cn(
              "flex flex-col items-start rounded-lg px-2.5 py-2 font-mono transition-all",
              f.tone,
              idx === activeIdx
                ? "ring-2 ring-violet-600 ring-offset-2 ring-offset-white scale-[1.03]"
                : "hover:-translate-y-0.5",
            )}
          >
            <span className="text-[10px] font-semibold">{f.name}</span>
            <span className="text-[10px]">[{f.range}]</span>
          </button>
        ))}
      </div>

      <div aria-live="polite" aria-atomic="true" className="rounded-xl border border-violet-100 bg-violet-50/60 p-3.5">
        <div className="flex items-center justify-between gap-2 font-mono text-[11px]">
          <span className="font-semibold text-zinc-950">
            {selected.name} · [{selected.range}]
          </span>
          <span className="rounded bg-white px-1.5 py-0.5 text-[10px] text-zinc-600 border border-zinc-200">
            {selected.bytes} · LE
          </span>
        </div>
        <p className="mt-1.5 text-xs leading-relaxed text-zinc-600">{selected.note}</p>
      </div>
    </div>
  );
}
