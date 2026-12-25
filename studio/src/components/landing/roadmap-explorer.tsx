"use client";

import { useState } from "react";
import { motion } from "motion/react";
import { ERGO_SPRING } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/primitives";

type PhaseGroup = "all" | "built" | "core" | "diff";

interface PhaseCard {
  num: string;
  name: string;
  crate: string;
  status: "built" | "core" | "diff";
  summary: string;
}

const PHASES: PhaseCard[] = [
  { num: "01", name: "Foundation", crate: "config · docs", status: "built", summary: "Architecture specs, .gitignore, rustfmt, clippy, and reference configs." },
  { num: "02", name: "Storage Engine", crate: "ergo-core · ergo-storage", status: "built", summary: "12-type Value, CRC32 pages, Clock buffer pool, doubly-linked adjacency, compaction." },
  { num: "03", name: "WAL & Recovery", crate: "ergo-transaction", status: "built", summary: "Segmented ERGW WAL, Snapshot Isolation, FCW conflicts, subprocess kill recovery." },
  { num: "06", name: "ErgoStudio UI", crate: "studio/", status: "built", summary: "Next.js static export, offline Monaco, Sigma.js WebGL, Recharts, 10 screens." },
  { num: "04", name: "ErgoQL & Index", crate: "index · parser · planner · exec", status: "core", summary: "B+Tree/hash indexes, full query pipeline, cost-based optimizer, EXPLAIN/PROFILE." },
  { num: "05", name: "Server & CLI", crate: "sdk · server · cli", status: "core", summary: "Unified ErgoDb, Axum REST/WS/OpenAPI, ErgoShell REPL & Ratatui dashboard." },
  { num: "07", name: "Analytics & Sec", crate: "ergo-algorithms", status: "core", summary: "PageRank, Dijkstra, A*, Louvain, Argon2id, RBAC, TLS, backups, Criterion benches." },
  { num: "08", name: "Search & Time", crate: "fts · hnsw · temporal", status: "core", summary: "BM25 inverted index, exact + HNSW vectors, AS OF snapshots, change streams." },
  { num: "09", name: "Replication RFC", crate: "docs/replication-design.md", status: "core", summary: "WAL shipping, Raft consensus, and sharding design post single-node proof." },
  { num: "10", name: "ErgoTrace & Why", crate: "ergo-trace · provenance", status: "diff", summary: "Step-by-step query debugger, visited/rejected overlays, WHY & bounded WHY NOT." },
  { num: "11", name: "ErgoVersion", crate: "ergo-version", status: "diff", summary: "Immutable graph commits, named branches, CoW snapshots, diffs, 3-way merge." },
  { num: "12", name: "ErgoSim", crate: "ergo-simulation", status: "diff", summary: "Zero-mutation delta overlays, dependency failure simulations, impact diffs." },
  { num: "13", name: "ErgoLive", crate: "ergo-reactive", status: "diff", summary: "Commit-ordered mutation streams, bounded IVM, backpressure, live graphs." },
  { num: "14", name: "ErgoWasm & Guard", crate: "extension · constraints", status: "diff", summary: "Fuel-metered Wasmtime UDFs and atomic acyclicity/cardinality constraints." },
  { num: "15", name: "ErgoProof", crate: "ergo-proof", status: "diff", summary: "Canonical hashing, RFC 9162-style Merkle proofs, Ed25519 signed snapshots." },
];

const FILTERS: { id: PhaseGroup; label: string }[] = [
  { id: "all", label: "All 15 Phases" },
  { id: "built", label: "Built Now (4)" },
  { id: "core", label: "Core Engine (5)" },
  { id: "diff", label: "Differentiated (6)" },
];

export function RoadmapExplorer() {
  const [filter, setFilter] = useState<PhaseGroup>("all");
  const visible =
    filter === "all" ? PHASES : PHASES.filter((p) => p.status === filter);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
            Gated Engineering Roadmap
          </p>
          <h2 className="mt-1 text-2xl font-semibold tracking-tight text-zinc-950 md:text-3xl">
            15 phases. Zero shortcuts.
          </h2>
        </div>

        <div className="inline-flex flex-wrap gap-1 rounded-xl border border-zinc-200 bg-zinc-100 p-1">
          {FILTERS.map((f) => {
            const active = filter === f.id;
            return (
              <button
                key={f.id}
                type="button"
                onClick={() => setFilter(f.id)}
                className={cn(
                  "relative rounded-lg px-3 py-1.5 text-xs font-medium transition-colors",
                  active ? "text-white" : "text-zinc-600 hover:text-zinc-950",
                )}
              >
                {active && (
                  <motion.span
                    layoutId="roadmap-filter-pill"
                    transition={ERGO_SPRING}
                    className="absolute inset-0 rounded-lg bg-zinc-950"
                  />
                )}
                <span className="relative z-10">{f.label}</span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {visible.map((p) => (
          <div
            key={p.num}
            className={cn(
              "flex flex-col justify-between gap-3 rounded-2xl border p-4 transition-all hover:-translate-y-0.5",
              p.status === "built"
                ? "surface-card border-emerald-200/80 hover:border-emerald-300"
                : p.status === "diff"
                  ? "surface-card hover:border-violet-300"
                  : "surface-card hover:border-zinc-300",
            )}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="font-mono text-xs font-bold text-zinc-400">P{p.num}</span>
              <Badge
                tone={
                  p.status === "built"
                    ? "emerald"
                    : p.status === "diff"
                      ? "violet"
                      : "neutral"
                }
              >
                {p.status === "built" ? "Built" : p.status === "diff" ? "Signature" : "Planned"}
              </Badge>
            </div>
            <div>
              <h3 className="text-sm font-semibold text-zinc-950">{p.name}</h3>
              <p className="mt-1 text-xs leading-relaxed text-zinc-600">{p.summary}</p>
            </div>
            <div className="font-mono text-[10px] text-zinc-500">{p.crate}</div>
          </div>
        ))}
      </div>
    </div>
  );
}
