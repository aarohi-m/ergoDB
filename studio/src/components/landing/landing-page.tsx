"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { motion, useScroll, useSpring } from "motion/react";
import "./landing.css";
import {
  ArrowDown,
  ArrowRight,
  Box,
  CodeXml,
  Workflow,
  ArrowUpRight,
  Check,
  Copy,
  Database,
  GitBranch,
  HardDrive,
  Lock,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import {
  BentoReveal,
  BorderBeam,
  SpotlightTile,
} from "@/components/reactbits/primitives";
import { Badge, Button } from "@/components/ui/primitives";
import { InteractiveGraphStage } from "./interactive-graph-stage";
import { ByteLayoutInspector } from "./byte-layout-inspector";
import { ErgoQLShowcase } from "./ergoql-showcase";
import { EngineInAction } from "./engine-in-action";
import { ERGO_EASE } from "@/lib/motion";
import { DEFAULT_SERVER_URL, ErgoClient } from "@/lib/ergo-client";

const VALUE_TYPES = [
  { name: "NULL", note: "Tag 0 · Absence", tone: "neutral" },
  { name: "BOOLEAN", note: "Tags 1–2", tone: "emerald" },
  { name: "INTEGER", note: "i64 LE", tone: "sky" },
  { name: "FLOAT", note: "Canonical -0.0/NaN", tone: "amber" },
  { name: "STRING", note: "Arc<str> UTF-8", tone: "emerald" },
  { name: "BYTES", note: "Arc<[u8]> blob", tone: "neutral" },
  { name: "DATE", note: "CE days i32", tone: "sky" },
  { name: "DATETIME", note: "UTC secs+nanos", tone: "sky" },
  { name: "DURATION", note: "i64 nanos", tone: "amber" },
  { name: "LIST", note: "Depth-guarded", tone: "violet" },
  { name: "MAP", note: "Sorted BTreeMap", tone: "violet" },
  { name: "VECTOR", note: "Arc<[f32]> embed", tone: "rose" },
] as const;

const CRASH_STEPS = [
  { title: "Buffer", desc: "Mutations stay isolated in TxnWriteSet (no-steal)." },
  { title: "WAL Sync", desc: "ERGW frames written and fsynced before COMMIT returns." },
  { title: "OS Kill", desc: "Child::kill() drops unflushed dirty pages mid-flight." },
  { title: "Tail Cut", desc: "Torn/corrupt tail truncated to last valid CRC32 frame." },
  { title: "Redo", desc: "Committed txns replayed idempotently with page LSNs." },
  { title: "Verified", desc: "Integrity check passes and new writes resume cleanly." },
];

const REFERENCES = [
  { system: "Neo4j", concept: "Labeled property graphs & adjacency", ergo: "Doubly-linked out/in edge chains in edges.dat" },
  { system: "Memgraph", concept: "In-memory graph storage", ergo: "Shared StorageBackend trait for RAM & disk" },
  { system: "Kuzu", concept: "Embedded execution & planning", ergo: "Synchronous runtime-agnostic core + EXPLAIN/PROFILE" },
  { system: "JanusGraph", concept: "Modular adjacency indexing", ergo: "Optional vertex-centric B+Tree indexes" },
  { system: "SurrealDB", concept: "Embedded & server modes", ergo: "Single ErgoDb engine behind SDK, CLI, and Studio" },
  { system: "CozoDB", concept: "Temporal queries & algorithms", ergo: "AS OF snapshots + GraphSnapshotView analytics" },
  { system: "HelixDB", concept: "Hybrid graph & vector search", ergo: "Native VECTOR type + exact/HNSW + BM25 plan" },
  { system: "Dolt / TerminusDB", concept: "Versioned branching data", ergo: "Phase 11 ErgoVersion CoW commits & 3-way merge" },
];

const SECTIONS = [
  { id: "architecture", label: "Architecture", description: "Storage and recovery", icon: Box },
  { id: "ergoql", label: "ErgoQL", description: "Queries and plans", icon: CodeXml },
  { id: "engine-in-action", label: "Engine in action", description: "Follow the Rust crates", icon: Workflow },
] as const;

const CLI_SNIPPETS = [
  "ergodb init ./mydb",
  "ergodb start --data ./mydb --port 7474",
  "ergodb shell --embedded ./mydb",
  "ergodb studio --data ./mydb --port 7475",
];

export function LandingPage() {
  const { scrollYProgress } = useScroll();
  const scaleX = useSpring(scrollYProgress, { stiffness: 300, damping: 32, restDelta: 0.001 });
  const [serverLive, setServerLive] = useState(false);
  const [crashStep, setCrashStep] = useState(2);
  const [clipboard, setClipboard] = useState<{ index: number; copied: boolean } | null>(null);
  const [valueType, setValueType] = useState<(typeof VALUE_TYPES)[number]>(VALUE_TYPES[0]);

  useEffect(() => {
    const client = new ErgoClient(DEFAULT_SERVER_URL);
    client
      .health()
      .then(() => setServerLive(true))
      .catch(() => setServerLive(false));
  }, []);

  return (
    <div className="min-h-screen bg-canvas text-zinc-950">
      <a href="#landing-main" className="landing-skip">Skip to content</a>
      <motion.div
        aria-hidden="true"
        style={{ scaleX, transformOrigin: "0% 50%" }}
        className="pointer-events-none fixed inset-x-0 top-0 z-50 h-0.5 bg-violet-700 motion-reduce:hidden"
      />

      <header className="sticky top-0 z-40 border-b border-zinc-200/80 bg-white/85 backdrop-blur-md">
        <div className="landing-shell flex h-16 items-center justify-between gap-3">
          <Link href="/" className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-xl bg-zinc-950 font-mono text-xs font-bold text-white shadow-sm">
              E
            </div>
            <div className="leading-none">
              <span className="text-sm font-semibold tracking-tight text-zinc-950">ErgoDB</span>
              <span className="ml-2 hidden rounded-full border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[9px] uppercase tracking-wider text-zinc-600 sm:inline">
                pre-alpha
              </span>
            </div>
          </Link>

          <nav aria-label="Main navigation" className="hidden items-center gap-6 text-sm font-medium text-zinc-700 lg:flex">
            {SECTIONS.map(({ id, label }) => (
              <a key={id} href={"#" + id} className="rounded py-2 hover:text-violet-800">{label}</a>
            ))}
            <a href="#references" className="rounded py-2 hover:text-violet-800">Design</a>
          </nav>

          <div className="flex items-center gap-2">
            <span
              className={`hidden items-center gap-1.5 rounded-full border px-2.5 py-1 font-mono text-[10px] font-medium sm:inline-flex ${
                serverLive
                  ? "border-emerald-200 bg-emerald-50 text-emerald-800"
                  : "border-zinc-200 bg-zinc-50 text-zinc-600"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  serverLive ? "bg-emerald-500" : "bg-zinc-400"
                }`}
              />
              {serverLive ? "Local server online" : "Offline mode"}
            </span>
            <Button variant="outline" size="sm" asChild className="hidden sm:inline-flex">
              <a
                href="https://github.com/aarohi-m/ergoDB"
                target="_blank"
                rel="noreferrer"
              >
                GitHub <ArrowUpRight className="h-3 w-3" />
              </a>
            </Button>
            <Button variant="default" size="sm" asChild className="h-9 px-3">
              <Link href="/studio/">
                Launch Studio <ArrowRight className="h-3 w-3" />
              </Link>
            </Button>
          </div>
        </div>
        <nav aria-label="Main navigation" className="border-t border-zinc-100 lg:hidden">
          <div className="landing-shell flex flex-wrap items-center justify-between gap-x-2 text-xs font-medium text-zinc-700">
            {SECTIONS.map(({ id, label }) => <a key={id} href={"#" + id} className="rounded py-2.5 hover:text-violet-800">{label}</a>)}
            <a href="#references" className="rounded py-2.5 hover:text-violet-800">Design</a>
          </div>
        </nav>
      </header>

      <main id="landing-main" tabIndex={-1} className="landing-main">
        <section className="landing-hero relative overflow-hidden border-b border-zinc-200/80">
          <div className="landing-shell relative grid items-center gap-7 py-9 sm:gap-9 sm:py-16 lg:grid-cols-[0.9fr_1.1fr] lg:gap-12 lg:py-20">
            <div className="landing-enter min-w-0">
              <p className="mb-5 flex items-center gap-2 font-mono text-[11px] font-semibold uppercase tracking-[0.12em] text-violet-800">
                <span className="h-px w-6 bg-violet-600" aria-hidden="true" />
                Local-first graph database
              </p>
              <h1 className="text-[clamp(2.6rem,5.5vw,5.25rem)] font-semibold leading-[0.99] tracking-[-0.065em] text-zinc-950">
                The property graph <span className="block text-violet-800">built for clarity.</span>
              </h1>
              <p className="mt-5 max-w-[43ch] text-base leading-relaxed text-zinc-700 sm:text-lg">
                Write ErgoQL, explore relationships, and inspect query plans in ErgoStudio. A native Rust engine handles storage and crash recovery.
              </p>
              <div className="mt-6 flex flex-wrap gap-2 sm:mt-7 sm:gap-3">
                <Button variant="default" asChild className="group h-11 rounded-xl px-3 text-xs sm:h-12 sm:px-5 sm:text-sm">
                  <Link href="/studio/">Open ErgoStudio <ArrowRight className="size-4 transition-transform group-hover:translate-x-0.5" aria-hidden="true" /></Link>
                </Button>
                <Button variant="outline" asChild className="h-11 rounded-xl px-3 text-xs sm:h-12 sm:px-5 sm:text-sm">
                  <a href="#architecture">Explore architecture <ArrowDown className="size-3.5 text-violet-800" aria-hidden="true" /></a>
                </Button>
              </div>
            </div>
            <div className="landing-enter min-w-0">
              <InteractiveGraphStage />
            </div>
          </div>
        </section>

        <nav aria-label="Explore ErgoDB" className="border-b border-zinc-200 bg-canvas">
          <div className="landing-shell grid auto-rows-fr gap-3 py-4 sm:grid-cols-3 sm:py-5">
            {SECTIONS.map(({ id, label, description, icon: Icon }) => (
              <a key={id} href={"#" + id} className="group grid min-h-18 min-w-0 grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-3 rounded-xl border border-zinc-200 bg-white px-3 py-3 transition-colors hover:border-violet-300 hover:bg-violet-50/50 sm:gap-2 lg:gap-3 lg:px-4">
                <span className="grid size-9 place-items-center rounded-lg bg-violet-50 text-violet-800">
                  <Icon className="size-[18px]" aria-hidden="true" />
                </span>
                <span className="min-w-0">
                  <span className="block text-sm font-semibold">{label}</span>
                  <span className="mt-0.5 block text-xs leading-snug text-zinc-600">{description}</span>
                </span>
                <ArrowUpRight className="size-4 shrink-0 text-violet-800 transition-transform motion-safe:group-hover:-translate-y-0.5 motion-safe:group-hover:translate-x-0.5" aria-hidden="true" />
              </a>
            ))}
          </div>
        </nav>

        {/* BENTO ARCHITECTURE MOSAIC */}
        <section id="architecture" className="mx-auto max-w-[1320px] space-y-6 px-5 py-20 md:px-8">
          <div className="max-w-2xl space-y-2">
            <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-violet-700">
              Engine Internals
            </p>
            <h2 className="text-3xl font-semibold tracking-[-0.03em] text-zinc-950 md:text-4xl">
              Every byte accounted for.
            </h2>
            <p className="text-sm leading-relaxed text-zinc-600">
              Click through real binary page headers, WAL recovery stages, and native value types
              implemented directly in the repository.
            </p>
          </div>

          <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
            {/* Obsidian Hero Architecture Tile */}
            <BentoReveal index={0} className="lg:col-span-7">
              <SpotlightTile tone="ink" className="bg-ergo-grid-ink flex h-full flex-col justify-between p-6 md:p-7">
                <div>
                  <Badge tone="onInk" className="font-mono text-[10px] uppercase tracking-wider">
                    Storage & Durability Stack
                  </Badge>
                  <h3 className="mt-3 text-2xl font-semibold tracking-tight text-white">
                    One engine across embedded, server, terminal, and studio.
                  </h3>
                  <p className="mt-2 max-w-xl text-xs leading-relaxed text-zinc-300">
                    Core crates stay strictly synchronous and independent of Tokio, Axum, Ratatui,
                    and React — keeping logic clean, testable, and embeddable anywhere.
                  </p>
                </div>

                <div className="mt-6 grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                  {[
                    { icon: <Terminal className="h-4 w-4 text-violet-300" />, title: "Interfaces", files: "ErgoStudio · ErgoShell · Axum" },
                    { icon: <GitBranch className="h-4 w-4 text-sky-300" />, title: "Core Engine", files: "ergo-core · transaction · planner" },
                    { icon: <HardDrive className="h-4 w-4 text-emerald-300" />, title: "Paged Disk", files: "nodes.dat · edges.dat · wal/" },
                  ].map((layer) => (
                    <div
                      key={layer.title}
                      className="rounded-2xl border border-white/10 bg-white/[0.05] p-3.5 backdrop-blur-sm"
                    >
                      {layer.icon}
                      <div className="mt-2.5 text-xs font-semibold text-white">{layer.title}</div>
                      <div className="mt-0.5 font-mono text-[10px] text-zinc-400">{layer.files}</div>
                    </div>
                  ))}
                </div>
              </SpotlightTile>
            </BentoReveal>

            {/* Interactive Binary Header Inspector */}
            <BentoReveal index={1} className="lg:col-span-5">
              <ByteLayoutInspector />
            </BentoReveal>

            {/* Interactive Crash Recovery Stepper */}
            <BentoReveal index={2} className="lg:col-span-5">
              <div id="crash-recovery" className="surface-card flex h-full flex-col justify-between gap-4 rounded-2xl p-5">
                <div>
                  <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                    Verified with Child::kill()
                  </p>
                  <h3 className="text-base font-semibold tracking-tight text-zinc-950">
                    Crash Recovery Walkthrough
                  </h3>
                </div>

                <div className="grid grid-cols-3 gap-1.5">
                  {CRASH_STEPS.map((s, idx) => (
                    <button
                      key={s.title}
                      type="button"
                      onClick={() => setCrashStep(idx)}
                      aria-pressed={crashStep === idx}
                      className={`rounded-xl border px-2 py-2 text-left text-[11px] font-medium transition-all ${
                        crashStep === idx
                          ? "border-zinc-950 bg-zinc-950 text-white"
                          : idx < crashStep
                            ? "border-emerald-200 bg-emerald-50 text-emerald-900"
                            : "border-zinc-200 bg-zinc-50 text-zinc-600 hover:border-zinc-400"
                      }`}
                    >
                      <div className="font-mono text-[9px] opacity-70">0{idx + 1}</div>
                      <div className="truncate">{s.title}</div>
                    </button>
                  ))}
                </div>

                <div aria-live="polite" className="rounded-xl border border-zinc-200 bg-zinc-50 p-3.5 text-xs leading-relaxed text-zinc-700">
                  <strong className="text-zinc-950">{CRASH_STEPS[crashStep].title}:</strong>{" "}
                  {CRASH_STEPS[crashStep].desc}
                </div>
              </div>
            </BentoReveal>

            {/* 12 Native Value Types */}
            <BentoReveal index={3} className="lg:col-span-4">
              <div className="surface-card flex h-full flex-col justify-between gap-4 rounded-2xl p-5">
                <div>
                  <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                    ergo-core::Value
                  </p>
                  <h3 className="text-base font-semibold tracking-tight text-zinc-950">
                    12 Native Value Types
                  </h3>
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {VALUE_TYPES.map((vt) => (
                    <button
                      key={vt.name}
                      type="button"
                      aria-pressed={valueType.name === vt.name}
                      onClick={() => setValueType(vt)}
                      className="rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 py-1.5 font-mono text-[10px] font-semibold text-zinc-900 hover:border-violet-400 aria-pressed:border-violet-300 aria-pressed:bg-violet-50 aria-pressed:text-violet-900"
                    >
                      {vt.name}
                    </button>
                  ))}
                </div>
                <p aria-live="polite" aria-atomic="true" className="rounded-xl border border-violet-100 bg-violet-50/60 p-3 text-xs text-zinc-700">
                  <strong className="mr-2 font-mono text-violet-900">{valueType.name}</strong>{valueType.note}
                </p>
              </div>
            </BentoReveal>

            {/* Engine facts */}
            <BentoReveal index={4} className="lg:col-span-3">
              <SpotlightTile tone="ink" className="flex h-full flex-col justify-between p-5">
                <div className="flex items-center justify-between">
                  <span className="font-mono text-[10px] uppercase tracking-wider text-zinc-400">
                    Engine at a glance
                  </span>
                  <ShieldCheck className="h-4 w-4 text-emerald-400" />
                </div>
                <div className="space-y-3 py-4">
                  {[
                    ["CRC32", "Page checksums"],
                    ["WAL", "Crash recovery"],
                    ["12", "Native value types"],
                    ["Rust", "Core engine"],
                  ].map(([num, lbl]) => (
                    <div key={lbl} className="flex items-baseline justify-between border-b border-white/10 pb-2 last:border-b-0 last:pb-0">
                      <span className="text-[11px] text-zinc-400">{lbl}</span>
                      <span className="font-mono text-sm font-semibold tabular-nums text-white">{num}</span>
                    </div>
                  ))}
                </div>
              </SpotlightTile>
            </BentoReveal>
          </div>
        </section>

        {/* ERGOQL SHOWCASE */}
        <section id="ergoql" className="border-y border-zinc-200/80 bg-white py-20">
          <div className="mx-auto max-w-[1320px] space-y-6 px-5 md:px-8">
            <div className="flex flex-wrap items-end justify-between gap-4">
              <div className="max-w-2xl space-y-2">
                <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-violet-700">
                  ErgoQL Language
                </p>
                <h2 className="text-3xl font-semibold tracking-[-0.03em] text-zinc-950 md:text-4xl">
                  Expressive graph queries, transparent plans.
                </h2>
              </div>
              <Badge tone="neutral">Cypher-inspired · Original grammar</Badge>
            </div>
            <ErgoQLShowcase />
          </div>
        </section>

        <EngineInAction />

        {/* CLI & STUDIO PREVIEW */}
        <section className="border-y border-zinc-200/80 bg-white py-20">
          <div className="mx-auto grid max-w-[1320px] grid-cols-1 gap-5 px-5 md:px-8 lg:grid-cols-12">
            <div className="surface-ink flex flex-col justify-between gap-5 rounded-3xl p-6 lg:col-span-5">
              <div>
                <div className="inline-flex items-center gap-2 font-mono text-[10px] uppercase tracking-wider text-violet-300">
                  <Terminal className="h-3.5 w-3.5" /> ErgoShell (Phase 5)
                </div>
                <h3 className="mt-2 text-2xl font-semibold tracking-tight text-white">
                  Built for keyboard speed.
                </h3>
                <p className="mt-1.5 text-xs leading-relaxed text-zinc-400">
                  Planned interactive REPL with syntax highlighting, multiline input, ASCII graphs,
                  and Ratatui live monitoring.
                </p>
              </div>
              <div className="space-y-2">
                {CLI_SNIPPETS.map((cmd, idx) => (
                  <button
                    key={cmd}
                    type="button"
                    aria-label={"Copy command " + cmd}
                    onClick={async () => {
                      try {
                        await navigator.clipboard.writeText(cmd);
                        setClipboard({ index: idx, copied: true });
                      } catch {
                        setClipboard({ index: idx, copied: false });
                      }
                    }}
                    className="flex w-full items-center justify-between gap-2 rounded-xl border border-white/10 bg-white/[0.04] px-3.5 py-2.5 text-left font-mono text-[12px] text-zinc-200 transition-colors hover:border-white/25 hover:bg-white/[0.08]"
                  >
                    <span className="truncate">
                      <span className="mr-2 text-violet-400">$</span>
                      {cmd}
                    </span>
                    {clipboard?.index === idx && clipboard.copied ? (
                      <Check className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                    ) : (
                      <Copy className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                    )}
                  </button>
                ))}
                {clipboard && (
                  <p role="status" className="min-h-4 text-xs text-zinc-300">
                    {clipboard.copied ? "Command copied." : "Couldn’t access the clipboard."}
                  </p>
                )}
              </div>
            </div>

            <div className="surface-card bg-ergo-grid-light flex flex-col justify-between gap-5 overflow-hidden rounded-3xl p-6 lg:col-span-7">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <div className="inline-flex items-center gap-2 font-mono text-[10px] uppercase tracking-wider text-violet-700">
                    <Database className="h-3.5 w-3.5" /> ErgoStudio (Built Now)
                  </div>
                  <h3 className="mt-1 text-2xl font-semibold tracking-tight text-zinc-950">
                    Explore the Studio workbench.
                  </h3>
                </div>
                <Button variant="default" asChild>
                  <Link href="/studio/">
                    Enter Workbench <ArrowRight className="h-3.5 w-3.5" />
                  </Link>
                </Button>
              </div>

              <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-5">
                {[
                  ["dashboard", "Overview"], ["query", "Query IDE"], ["explorer", "Explorer"],
                  ["schema", "Schema"], ["performance", "Metrics"], ["io", "Import/Export"],
                  ["transactions", "Transactions"], ["algorithms", "Algorithms"], ["backup", "Backup"],
                  ["settings", "Settings"],
                ].map(([id, s]) => (
                  <Link
                    key={id}
                    href={"/studio/?view=" + id}
                    className="rounded-xl border border-zinc-200 bg-white px-3 py-3 text-center text-xs font-medium text-zinc-800 shadow-sm transition-all hover:-translate-y-0.5 hover:border-zinc-950 hover:bg-zinc-950 hover:text-white"
                  >
                    {s}
                  </Link>
                ))}
              </div>

              <div className="flex flex-wrap items-center gap-4 text-[11px] text-zinc-600">
                <span className="inline-flex items-center gap-1.5">
                  <Lock className="h-3.5 w-3.5 text-emerald-600" /> Loopback default
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <ShieldCheck className="h-3.5 w-3.5 text-violet-600" /> Offline self-hosted Monaco
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <GitBranch className="h-3.5 w-3.5 text-sky-600" /> Sigma.js v3 WebGL
                </span>
              </div>
            </div>
          </div>
        </section>

        {/* ARCHITECTURAL REFERENCES */}
        <section id="references" className="mx-auto max-w-[1320px] space-y-6 px-5 py-20 md:px-8">
          <div className="max-w-2xl space-y-2">
            <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              Design Synthesis
            </p>
            <h2 className="text-3xl font-semibold tracking-[-0.03em] text-zinc-950">
              Inspired by proven systems. Written from scratch.
            </h2>
          </div>

          <div className="surface-card overflow-x-auto rounded-2xl">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-zinc-200 bg-zinc-50 text-[10px] uppercase tracking-wider text-zinc-500">
                <tr>
                  <th className="px-4 py-3">Reference</th>
                  <th className="px-4 py-3">Concept Studied</th>
                  <th className="px-4 py-3">Original ErgoDB Design</th>
                </tr>
              </thead>
              <tbody>
                {REFERENCES.map((r) => (
                  <tr key={r.system} className="border-b border-zinc-100 last:border-b-0 hover:bg-zinc-50/70">
                    <td className="px-4 py-3 font-semibold text-zinc-950">{r.system}</td>
                    <td className="px-4 py-3 text-zinc-600">{r.concept}</td>
                    <td className="px-4 py-3 font-mono text-[11px] text-zinc-800">{r.ergo}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        {/* CLOSING MONUMENTAL CTA */}
        <section className="mx-auto max-w-[1320px] px-5 pb-20 md:px-8">
          <motion.div
            initial={{ opacity: 0, y: 12 }}
            whileInView={{ opacity: 1, y: 0 }}
            viewport={{ once: true, amount: 0.3 }}
            transition={{ duration: 0.4, ease: ERGO_EASE }}
            className="surface-ink bg-ergo-grid-ink relative overflow-hidden rounded-[28px] px-8 py-16 text-center md:py-20"
          >
            <BorderBeam />
            <div className="mx-auto max-w-2xl space-y-5">
              <Badge tone="onInk" className="font-mono text-[10px] uppercase tracking-wider">
                Open-source graph database
              </Badge>
              <h2 className="text-3xl font-semibold tracking-[-0.03em] text-white md:text-5xl">
                Ready to explore your graph?
              </h2>
              <p className="text-sm leading-relaxed text-zinc-300">
                Launch ErgoStudio right now in static offline mode — inspect the full workbench,
                author ErgoQL queries, and connect automatically when your ErgoDB server starts.
              </p>
              <div className="flex flex-wrap items-center justify-center gap-3 pt-2">
                <Button variant="onInk" size="lg" className="h-11 rounded-xl px-6" asChild>
                  <Link href="/studio/">
                    Launch ErgoStudio <ArrowRight className="h-4 w-4" />
                  </Link>
                </Button>
                <Button variant="onInkGhost" size="lg" className="h-11 rounded-xl px-6" asChild>
                  <a href="https://github.com/aarohi-m/ergoDB" target="_blank" rel="noreferrer">
                    View on GitHub <ArrowUpRight className="h-4 w-4" />
                  </a>
                </Button>
              </div>
            </div>
          </motion.div>
        </section>

      </main>

      {/* FOOTER */}
      <footer className="border-t border-zinc-200 bg-white">
        <div className="mx-auto flex max-w-[1320px] flex-col items-start justify-between gap-4 px-5 py-8 text-xs text-zinc-600 sm:flex-row sm:items-center md:px-8">
          <div className="flex items-center gap-2.5">
            <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-zinc-950 font-mono text-[10px] font-bold text-white">
              E
            </div>
            <span className="font-semibold text-zinc-950">ErgoDB</span>
            <span className="text-zinc-400">·</span>
            <span>Pre-alpha standalone Rust graph database</span>
          </div>
          <div className="flex flex-wrap items-center gap-4">
            <Link href="/studio/" className="hover:text-zinc-950">ErgoStudio</Link>
            <a href="#architecture" className="hover:text-zinc-950">Architecture</a>
            <a href="#engine-in-action" className="hover:text-zinc-950">Engine in action</a>
            <a
              href="https://github.com/aarohi-m/ergoDB"
              target="_blank"
              rel="noreferrer"
              className="hover:text-zinc-950"
            >
              GitHub
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
