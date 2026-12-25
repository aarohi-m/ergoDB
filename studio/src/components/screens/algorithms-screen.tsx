"use client";

import { useState } from "react";
import { Play, Sparkles } from "lucide-react";
import { ALGORITHM_CATALOG, formatCallQuery, type AlgorithmSpec } from "@/lib/algorithms";
import { PageHero } from "@/components/ui/composites";
import { Badge, Button, Card, Textarea } from "@/components/ui/primitives";

const CATEGORY_TONE = {
  Pathfinding: "sky",
  Centrality: "violet",
  Community: "emerald",
  Structure: "amber",
  Similarity: "rose",
} as const;

export function AlgorithmsScreen({
  onRunInStudio,
}: {
  onRunInStudio: (title: string, query: string) => void;
}) {
  const [selected, setSelected] = useState<AlgorithmSpec>(ALGORITHM_CATALOG[0]);
  const [paramsText, setParamsText] = useState(
    JSON.stringify(ALGORITHM_CATALOG[0].defaultParams, null, 2),
  );
  const [err, setErr] = useState<string | null>(null);

  const pick = (spec: AlgorithmSpec) => {
    setSelected(spec);
    setParamsText(JSON.stringify(spec.defaultParams, null, 2));
    setErr(null);
  };

  let preview = "";
  try {
    preview = formatCallQuery(selected.procedure, JSON.parse(paramsText || "{}"));
  } catch {
    preview = `CALL ${selected.procedure}(/* fix JSON parameters */);`;
  }

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Native Rust Graph Analytics"
        title="Algorithms Playground"
        description="Configure snapshot-consistent graph procedures and launch them directly in the Query Studio."
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:col-span-7">
          {ALGORITHM_CATALOG.map((alg) => {
            const active = alg.id === selected.id;
            return (
              <button
                key={alg.id}
                type="button"
                onClick={() => pick(alg)}
                className={`rounded-2xl border p-4 text-left transition-all ${
                  active
                    ? "surface-ink border-zinc-950"
                    : "surface-card hover:border-zinc-300"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <Badge tone={active ? "onInk" : CATEGORY_TONE[alg.category]}>
                    {alg.category}
                  </Badge>
                  <Sparkles className={`h-3.5 w-3.5 ${active ? "text-violet-400" : "text-zinc-400"}`} />
                </div>
                <div className={`mt-2.5 text-sm font-semibold ${active ? "text-white" : "text-zinc-950"}`}>
                  {alg.label}
                </div>
                <p className={`mt-1 text-[11px] leading-relaxed ${active ? "text-zinc-300" : "text-zinc-600"}`}>
                  {alg.description}
                </p>
              </button>
            );
          })}
        </div>

        <Card className="flex flex-col justify-between gap-4 lg:sticky lg:top-4 lg:col-span-5 lg:self-start">
          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-zinc-950">{selected.label}</h2>
              <Badge tone={CATEGORY_TONE[selected.category]}>{selected.category}</Badge>
            </div>
            <p className="text-xs text-zinc-600">{selected.description}</p>

            <div className="space-y-1">
              <label className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                Parameters (JSON)
              </label>
              <Textarea rows={6} value={paramsText} onChange={(e) => setParamsText(e.target.value)} />
            </div>

            <div className="space-y-1">
              <div className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                Generated ErgoQL
              </div>
              <pre className="overflow-auto rounded-xl border border-zinc-200 bg-zinc-50 p-3 font-mono text-[11px] text-zinc-800">
                <code>{preview}</code>
              </pre>
            </div>

            {err && (
              <div className="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-800">
                {err}
              </div>
            )}
          </div>

          <Button
            size="lg"
            onClick={() => {
              try {
                const parsed = JSON.parse(paramsText || "{}");
                setErr(null);
                onRunInStudio(selected.label, formatCallQuery(selected.procedure, parsed));
              } catch {
                setErr("Fix invalid JSON parameters before running.");
              }
            }}
          >
            <Play className="h-3.5 w-3.5" />
            Run in Query Studio
          </Button>
        </Card>
      </div>
    </div>
  );
}
