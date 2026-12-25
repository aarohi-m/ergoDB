"use client";

import type { PlanNode } from "@/lib/types";
import { Badge } from "@/components/ui/primitives";
import { formatMs, formatNumber } from "@/lib/utils";

function maxDuration(node: PlanNode): number {
  const self = node.duration_ms ?? 0;
  const childMax = (node.children ?? []).reduce((m, c) => Math.max(m, maxDuration(c)), 0);
  return Math.max(self, childMax);
}

function PlanBranch({
  node,
  totalRef,
  depth,
}: {
  node: PlanNode;
  totalRef: number;
  depth: number;
}) {
  const ratio =
    totalRef > 0 && node.duration_ms !== undefined
      ? Math.min(100, Math.max(2, (node.duration_ms / totalRef) * 100))
      : 0;

  return (
    <div className={depth > 0 ? "ml-5 border-l border-zinc-200 pl-3" : ""}>
      <div className="surface-card my-2 rounded-xl p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="rounded-md bg-zinc-950 px-2 py-0.5 font-mono text-[11px] font-semibold text-white">
              {node.operator}
            </span>
            {node.index_used && <Badge tone="violet">index: {node.index_used}</Badge>}
          </div>
          <div className="flex items-center gap-3 font-mono text-[11px] tabular-nums text-zinc-600">
            {node.estimated_rows !== undefined && (
              <span>est: {formatNumber(node.estimated_rows)}</span>
            )}
            {node.actual_rows !== undefined && (
              <span className="font-semibold text-zinc-950">
                act: {formatNumber(node.actual_rows)}
              </span>
            )}
            {node.duration_ms !== undefined && (
              <span className="text-violet-700">{formatMs(node.duration_ms)}</span>
            )}
            {node.storage_reads !== undefined && (
              <span>reads: {formatNumber(node.storage_reads)}</span>
            )}
          </div>
        </div>
        {node.detail && (
          <p className="mt-1.5 font-mono text-[11px] text-zinc-600">{node.detail}</p>
        )}
        {ratio > 0 && (
          <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-zinc-100">
            <div
              className="h-full rounded-full bg-violet-600"
              style={{ width: `${ratio}%` }}
            />
          </div>
        )}
      </div>
      {(node.children ?? []).map((child, idx) => (
        <PlanBranch key={`${child.operator}-${idx}`} node={child} totalRef={totalRef} depth={depth + 1} />
      ))}
    </div>
  );
}

export function PlanTree({ plan }: { plan: PlanNode }) {
  const totalRef = maxDuration(plan);
  return (
    <div className="p-3">
      <PlanBranch node={plan} totalRef={totalRef} depth={0} />
    </div>
  );
}
