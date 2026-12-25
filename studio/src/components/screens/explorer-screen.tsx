"use client";

import { useMemo, useState } from "react";
import { RefreshCw, Search } from "lucide-react";
import type { GraphEdge, GraphNode } from "@/lib/types";
import { GraphExplorerCanvas } from "@/components/graph/graph-canvas-client";
import { PropertyInspector } from "@/components/graph/property-inspector";
import { Badge, Button, Input } from "@/components/ui/primitives";

export function ExplorerScreen({
  nodes,
  edges,
  maxRenderNodes,
  selectedNode,
  selectedEdge,
  onSelectNode,
  onSelectEdge,
  onCloseInspector,
  onSaveNode,
  onSaveEdge,
  onDeleteNode,
  onDeleteEdge,
  onLoadSample,
}: {
  nodes: GraphNode[];
  edges: GraphEdge[];
  maxRenderNodes: number;
  selectedNode: GraphNode | null;
  selectedEdge: GraphEdge | null;
  onSelectNode: (n: GraphNode) => void;
  onSelectEdge: (e: GraphEdge) => void;
  onCloseInspector: () => void;
  onSaveNode: (id: string | number, props: Record<string, unknown>) => Promise<void>;
  onSaveEdge: (id: string | number, props: Record<string, unknown>) => Promise<void>;
  onDeleteNode: (id: string | number, detach: boolean) => Promise<void>;
  onDeleteEdge: (id: string | number) => Promise<void>;
  onLoadSample: () => void;
}) {
  const [search, setSearch] = useState("");
  const [labelFilter, setLabelFilter] = useState<string | null>(null);

  const labels = useMemo(() => {
    const s = new Set<string>();
    nodes.forEach((n) => n.labels.forEach((l) => s.add(l)));
    return Array.from(s).sort();
  }, [nodes]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const fn = nodes.filter((n) => {
      if (labelFilter && !n.labels.includes(labelFilter)) return false;
      if (!q) return true;
      const inId = String(n.id).toLowerCase().includes(q);
      const inLabels = n.labels.some((l) => l.toLowerCase().includes(q));
      const inProps = JSON.stringify(n.properties).toLowerCase().includes(q);
      return inId || inLabels || inProps;
    });
    const allowed = new Set(fn.map((n) => String(n.id)));
    const fe = edges.filter(
      (e) => allowed.has(String(e.source)) && allowed.has(String(e.target)),
    );
    return { nodes: fn, edges: fe };
  }, [nodes, edges, search, labelFilter]);

  return (
    <div className="flex h-[calc(100vh-116px)] min-h-[560px] flex-col gap-3">
      {/* Filter HUD */}
      <div className="surface-card flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
          <div className="relative w-64 max-w-full">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-zinc-400" />
            <Input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search nodes, IDs, or properties…"
              className="pl-8"
            />
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {labels.slice(0, 8).map((lbl) => (
              <button
                key={lbl}
                type="button"
                onClick={() => setLabelFilter((cur) => (cur === lbl ? null : lbl))}
                className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                  labelFilter === lbl
                    ? "border-zinc-950 bg-zinc-950 text-white"
                    : "border-zinc-200 bg-white text-zinc-700 hover:border-zinc-400"
                }`}
              >
                :{lbl}
              </button>
            ))}
          </div>
        </div>
        <div className="flex items-center gap-2">
          <Badge tone="neutral" className="font-mono tabular-nums">
            {filtered.nodes.length} nodes · {filtered.edges.length} edges
          </Badge>
          <Button size="sm" variant="outline" onClick={onLoadSample}>
            <RefreshCw className="h-3 w-3" />
            Fetch Subgraph
          </Button>
        </div>
      </div>

      {/* Canvas + Inspector */}
      <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 lg:grid-cols-12">
        <div className="min-h-[360px] lg:col-span-9">
          <GraphExplorerCanvas
            nodes={filtered.nodes}
            edges={filtered.edges}
            maxRenderNodes={maxRenderNodes}
            selectedId={selectedNode ? String(selectedNode.id) : null}
            onSelectNode={onSelectNode}
            onSelectEdge={onSelectEdge}
            emptyAction={
              <Button variant="default" onClick={onLoadSample}>
                <RefreshCw className="h-3.5 w-3.5" />
                Query Subgraph from Server
              </Button>
            }
          />
        </div>
        <div className="surface-card min-h-0 overflow-hidden rounded-2xl lg:col-span-3">
          <PropertyInspector
            node={selectedNode}
            edge={selectedEdge}
            onClose={onCloseInspector}
            onSaveNode={onSaveNode}
            onSaveEdge={onSaveEdge}
            onDeleteNode={onDeleteNode}
            onDeleteEdge={onDeleteEdge}
          />
        </div>
      </div>
    </div>
  );
}
