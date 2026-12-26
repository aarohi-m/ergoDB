"use client";

import { useState } from "react";
import Link from "next/link";
import { ArrowDown, ArrowRight, ArrowUpRight, Database, GitBranch, ListTree, Terminal } from "lucide-react";
import { motion } from "motion/react";
import { ERGO_EASE, ERGO_SPRING } from "@/lib/motion";

const CRATES = {
  parser: { name: "Parser", crate: "ergo-parser" },
  planner: { name: "Planner", crate: "ergo-planner" },
  executor: { name: "Executor", crate: "ergo-executor" },
  storage: { name: "Storage", crate: "ergo-storage" },
  index: { name: "Index", crate: "ergo-index" },
  transaction: { name: "Transactions", crate: "ergo-transaction" },
} as const;

const PATHS = [
  {
    id: "query",
    label: "Query execution",
    description: "From query text to results",
    icon: Terminal,
    path: ["parser", "planner", "executor"],
    detail: "The parser turns ErgoQL into a syntax tree. The planner chooses operators, and the executor runs them against the graph. You can inspect those choices with EXPLAIN before running a query.",
    href: "#ergoql",
    action: "Explore query plans",
  },
  {
    id: "index",
    label: "Indexed lookups",
    description: "From storage to faster lookups",
    icon: ListTree,
    path: ["storage", "index", "planner", "executor"],
    detail: "The storage layer backs the indexes. The planner can choose an index seek for matching predicates, and the executor uses it to find candidates without scanning every node.",
    href: "/studio/?view=schema",
    action: "Open Schema in Studio",
  },
  {
    id: "recovery",
    label: "Crash recovery",
    description: "From commit to restart",
    icon: Database,
    path: ["storage", "transaction"],
    detail: "The transaction layer syncs committed changes to the write-ahead log. After a crash, it can replay committed writes, while page sequence numbers help it skip changes already on disk.",
    href: "#crash-recovery",
    action: "Walk through recovery",
  },
] as const;

export function EngineInAction() {
  const [selected, setSelected] = useState<(typeof PATHS)[number]>(PATHS[0]);

  return (
    <section id="engine-in-action" aria-labelledby="engine-in-action-title" className="landing-shell space-y-6 py-16 md:py-20">
      <div className="max-w-2xl space-y-2">
        <h2 id="engine-in-action-title" className="text-3xl font-semibold tracking-[-0.03em] text-zinc-950 md:text-4xl">
          Follow the work through ErgoDB.
        </h2>
        <p className="text-sm leading-relaxed text-zinc-600">
          See how the Rust crates work together to execute queries, use indexes, and recover committed data.
        </p>
      </div>

      <div className="grid gap-4 lg:grid-cols-[minmax(240px,0.85fr)_minmax(0,2fr)]">
        <div role="group" aria-label="Engine workflows" className="grid auto-rows-fr gap-2 sm:grid-cols-3 lg:grid-cols-1">
          {PATHS.map((workflow) => {
            const Icon = workflow.icon;
            const active = selected.id === workflow.id;
            return (
              <button
                key={workflow.id}
                type="button"
                aria-controls="engine-workflow"
                aria-pressed={active}
                onClick={() => setSelected(workflow)}
                className="relative grid min-w-0 cursor-pointer grid-cols-[auto_minmax(0,1fr)] items-center gap-3 rounded-xl border border-zinc-200 bg-white p-3 text-left transition-colors hover:border-violet-300 aria-pressed:border-violet-300 lg:p-4"
              >
                {active && (
                  <motion.span
                    layoutId="engine-workflow-selection"
                    transition={ERGO_SPRING}
                    aria-hidden="true"
                    className="pointer-events-none absolute inset-0 rounded-[inherit] bg-violet-50 ring-1 ring-inset ring-violet-200"
                  />
                )}
                <span className="relative grid size-9 place-items-center rounded-lg bg-violet-100 text-violet-800">
                  <Icon className="size-4" aria-hidden="true" />
                </span>
                <span className="relative min-w-0">
                  <span className="block text-sm font-semibold text-zinc-950">{workflow.label}</span>
                  <span className="mt-0.5 block text-xs leading-relaxed text-zinc-600">{workflow.description}</span>
                </span>
              </button>
            );
          })}
        </div>

        <div id="engine-workflow" className="surface-ink min-w-0 overflow-hidden rounded-2xl">
          <div className="bg-ergo-grid-ink px-4 py-5 sm:p-6">
            <p className="flex items-center gap-2 text-sm font-semibold text-white">
              <GitBranch className="size-4 text-violet-300" aria-hidden="true" />
              Selected crate dependencies
            </p>
            <ol
              key={selected.id}
              aria-label={selected.label + " dependency chain"}
              className="mt-4 flex flex-col gap-7 min-[700px]:flex-row min-[700px]:gap-6"
            >
              {selected.path.map((key, index) => {
                const { name, crate } = CRATES[key];
                return (
                  <motion.li
                    key={key}
                    initial={{ opacity: 0, y: 4 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.2, delay: index * 0.045, ease: ERGO_EASE }}
                    className="relative flex min-w-0 flex-1"
                  >
                    {index > 0 && (
                      <span className="absolute inset-x-0 -top-7 grid h-7 place-items-center text-violet-300 min-[700px]:inset-y-0 min-[700px]:-left-6 min-[700px]:right-auto min-[700px]:h-auto min-[700px]:w-6" aria-hidden="true">
                        <ArrowRight className="hidden size-3.5 min-[700px]:block" />
                        <ArrowDown className="size-3.5 min-[700px]:hidden" />
                      </span>
                    )}
                    <span className="flex min-w-0 flex-1 flex-col justify-center gap-0.5 rounded-xl border border-violet-200/20 bg-zinc-950/85 px-3 py-2.5">
                      <span className="text-sm font-semibold text-white">{name}</span>
                      <code className="break-words text-[11px] text-violet-200">{crate}</code>
                    </span>
                  </motion.li>
                );
              })}
            </ol>
            <p className="mt-3 text-xs text-zinc-300">
              Each arrow points to a crate that depends on the previous one.
            </p>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-3 border-t border-white/10 px-4 py-4 sm:px-6">
            <p aria-live="polite" aria-atomic="true" className="min-w-0 basis-full text-sm leading-relaxed text-zinc-200">
              {selected.detail}
            </p>
            {selected.href.startsWith("#") ? (
              <a href={selected.href} className="inline-flex min-h-9 items-center gap-2 rounded-md text-sm font-medium text-violet-200 hover:text-white">
                {selected.action} <ArrowRight className="size-4" aria-hidden="true" />
              </a>
            ) : (
              <Link href={selected.href} className="inline-flex min-h-9 items-center gap-2 rounded-md text-sm font-medium text-violet-200 hover:text-white">
                {selected.action} <ArrowUpRight className="size-4" aria-hidden="true" />
              </Link>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
