"use client";

import { useState } from "react";
import Link from "next/link";
import { ArrowRight, Check, Copy } from "lucide-react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/primitives";

interface QueryExample {
  id: string;
  label: string;
  tag: string;
  query: string;
  activeStages: number[];
  note: string;
}

const PIPELINE = [
  "Lexer",
  "Parser",
  "AST",
  "Analyzer",
  "Logical Plan",
  "Optimizer",
  "Physical Plan",
  "Executor",
  "Result",
];

const EXAMPLES: QueryExample[] = [
  {
    id: "create",
    label: "Create Graph",
    tag: "CRUD",
    query: `CREATE (a:Person {name: "Alice", age: 24})\nCREATE (b:Person {name: "Bob", age: 29})\nCREATE (a)-[:KNOWS {since: 2024}]->(b);`,
    activeStages: [0, 1, 2, 3, 4, 6, 7, 8],
    note: "Atomic multi-entity write buffered in TxnWriteSet and synced to WAL before acknowledging commit.",
  },
  {
    id: "path",
    label: "Multi-Hop Path",
    tag: "Traversal",
    query: `MATCH (a:Person)-[:KNOWS*1..3]->(b:Person)\nWHERE a.name = "Alice"\nRETURN DISTINCT b.name\nLIMIT 25;`,
    activeStages: [0, 1, 2, 3, 4, 5, 6, 7, 8],
    note: "Traverses doubly-linked index-free adjacency chains with hop caps and cycle prevention.",
  },
  {
    id: "profile",
    label: "Profile Plan",
    tag: "Diagnostics",
    query: `PROFILE MATCH (p:Person)\nWHERE p.age > 20\nRETURN p.name, p.age\nORDER BY p.age DESC;`,
    activeStages: [0, 1, 2, 3, 4, 5, 6, 7, 8],
    note: "Reports real per-operator timings, actual row counts, storage page reads, and index usage.",
  },
  {
    id: "index",
    label: "Create Index",
    tag: "DDL",
    query: `CREATE UNIQUE INDEX person_email\nON :Person(email);`,
    activeStages: [0, 1, 2, 3, 7, 8],
    note: "Registers a unique constraint backed by a paged ordered B+Tree index verified on commit.",
  },
  {
    id: "algo",
    label: "PageRank",
    tag: "Analytics",
    query: `CALL ergo.pagerank({\n  iterations: 20,\n  damping: 0.85\n});`,
    activeStages: [0, 1, 2, 3, 6, 7, 8],
    note: "Executes snapshot-consistent native Rust graph analytics via GraphSnapshotView.",
  },
];

function highlightErgoQL(code: string) {
  const tokenRe =
    /(--[^\n]*|"[^"]*"|\b(?:MATCH|OPTIONAL|WHERE|RETURN|DISTINCT|CREATE|UNIQUE|INDEX|ON|ORDER|BY|DESC|LIMIT|PROFILE|CALL)\b|:[A-Za-z_]\w*|\b\d+(?:\.\d+)?\b)/g;
  const parts = code.split(tokenRe);
  return parts.map((part, i) => {
    if (part.startsWith("--")) {
      return <span key={i} className="italic text-zinc-500">{part}</span>;
    }
    if (part.startsWith('"')) {
      return <span key={i} className="text-emerald-400">{part}</span>;
    }
    if (/^(MATCH|OPTIONAL|WHERE|RETURN|DISTINCT|CREATE|UNIQUE|INDEX|ON|ORDER|BY|DESC|LIMIT|PROFILE|CALL)$/.test(part)) {
      return <span key={i} className="font-semibold text-violet-400">{part}</span>;
    }
    if (part.startsWith(":")) {
      return <span key={i} className="text-sky-400">{part}</span>;
    }
    if (/^\d/.test(part)) {
      return <span key={i} className="text-amber-300">{part}</span>;
    }
    return <span key={i} className="text-zinc-100">{part}</span>;
  });
}

export function ErgoQLShowcase() {
  const [selected, setSelected] = useState(EXAMPLES[1]);
  const [copyStatus, setCopyStatus] = useState<"idle" | "copied" | "failed">("idle");

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(selected.query);
      setCopyStatus("copied");
    } catch {
      setCopyStatus("failed");
    }
  };

  return (
    <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
      {/* Left: Dark IDE code showcase */}
      <div className="surface-ink flex flex-col overflow-hidden rounded-3xl lg:col-span-7">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/10 px-4 py-3">
          <div className="flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-full bg-rose-500/80" />
            <span className="h-2.5 w-2.5 rounded-full bg-amber-400/80" />
            <span className="h-2.5 w-2.5 rounded-full bg-emerald-400/80" />
            <span className="ml-2 font-mono text-[11px] text-zinc-400">query.ergo</span>
          </div>
          <div className="flex flex-wrap gap-1">
            {EXAMPLES.map((ex) => (
              <button
                key={ex.id}
                type="button"
                aria-pressed={selected.id === ex.id}
                onClick={() => { setSelected(ex); setCopyStatus("idle"); }}
                className={cn(
                  "rounded-lg px-2.5 py-2 text-xs font-medium transition-colors",
                  selected.id === ex.id
                    ? "bg-white text-zinc-950"
                    : "text-zinc-400 hover:bg-white/10 hover:text-white",
                )}
              >
                {ex.label}
              </button>
            ))}
          </div>
        </div>

        <pre className="flex-1 overflow-auto p-6 font-mono text-[13px] leading-7">
          <code>{highlightErgoQL(selected.query)}</code>
        </pre>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/10 bg-white/[0.03] px-5 py-3">
          <p className="max-w-md text-[11px] text-zinc-400">{selected.note}</p>
          <div className="flex items-center gap-2">
            <Button size="sm" variant="onInkGhost" onClick={() => void copy()}>
              {copyStatus === "copied" ? <Check className="size-3 text-emerald-400" /> : <Copy className="size-3" />}
              {copyStatus === "copied" ? "Copied" : copyStatus === "failed" ? "Retry copy" : "Copy"}
            </Button>
            <span role="status" className="sr-only">
              {copyStatus === "copied" ? "Query copied" : copyStatus === "failed" ? "Clipboard unavailable. Select and copy the query text." : ""}
            </span>
            <Button size="sm" variant="onInk" asChild>
              <Link href={`/studio/?q=${encodeURIComponent(selected.query)}`}>
                Open in Studio <ArrowRight className="h-3 w-3" />
              </Link>
            </Button>
          </div>
        </div>
      </div>

      {/* Right: 9-stage compilation pipeline */}
      <div className="surface-card flex flex-col justify-between gap-4 rounded-3xl p-6 lg:col-span-5">
        <div>
          <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
            Planned Query Pipeline (Phase 4)
          </p>
          <h3 className="mt-1 text-lg font-semibold tracking-tight text-zinc-950">
            From text to pull operators
          </h3>
          <p className="mt-1 text-xs text-zinc-600">
            Active compilation stages for <span className="font-semibold text-zinc-950">{selected.label}</span> ({selected.tag}).
          </p>
        </div>

        <div className="grid grid-cols-3 gap-2">
          {PIPELINE.map((stage, idx) => {
            const active = selected.activeStages.includes(idx);
            return (
              <div
                key={stage}
                className={cn(
                  "flex flex-col justify-between rounded-xl border p-2.5 transition-all",
                  active
                    ? "border-violet-200 bg-violet-50 text-violet-950 shadow-sm"
                    : "border-zinc-200 bg-zinc-50 text-zinc-600",
                )}
              >
                <span className="font-mono text-[9px] opacity-70">0{idx + 1}</span>
                <span className="mt-2 text-[11px] font-semibold leading-tight">{stage}</span>
              </div>
            );
          })}
        </div>

        <div className="rounded-xl border border-violet-200 bg-violet-50/70 px-3.5 py-2.5 text-[11px] text-violet-900">
          Every parse and semantic error returns exact UTF-8 byte spans, line, column, and expected tokens mapped to Monaco markers.
        </div>
      </div>
    </div>
  );
}
