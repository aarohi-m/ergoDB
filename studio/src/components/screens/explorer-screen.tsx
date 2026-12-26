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
  onLoadSample: () => Promise<void>;
}) {
  const [search, setSearch] = useState("");
  const [labelFilter, setLabelFilter] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState(false);

  async function fetchSubgraph() {
    setLoading(true);
    setLoadError(false);
    try {
      await onLoadSample();
    } catch {
      setLoadError(true);
    } finally {
      setLoading(false);
    }
  }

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
    <div className="flex min-h-full flex-col gap-3 lg:h-full">
      <header className="surface-card rounded-2xl p-4 sm:p-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <h1 className="text-2xl font-semibold tracking-tight">Graph explorer</h1>
            <p className="mt-1 text-sm text-zinc-600">Filter relationships and inspect node or edge properties.</p>
          </div>
          <Button size="default" variant="accent" className="min-h-9" disabled={loading} onClick={() => void fetchSubgraph()}>
            <RefreshCw className={loading ? "size-3.5 motion-safe:animate-spin" : "size-3.5"} aria-hidden="true" />
            {loading ? "Fetching subgraph…" : "Fetch subgraph"}
          </Button>
        </div>
        {loadError && <p role="alert" className="mt-3 text-sm text-rose-700">Could not fetch the subgraph. Check your server connection and retry.</p>}
        <div className="mt-4 flex flex-wrap items-center gap-2 border-t border-zinc-100 pt-3">
          <div className="relative w-64 max-w-full">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-zinc-500" aria-hidden="true" />
            <Input
              type="search"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              aria-label="Search nodes by ID, label, or property"
              placeholder="Search nodes, IDs, or properties…"
              className="h-9 pl-8"
            />
          </div>
          <select
            aria-label="Filter by node label"
            value={labelFilter ?? ""}
            onChange={(e) => setLabelFilter(e.target.value || null)}
            className="h-9 max-w-full rounded-lg border border-zinc-300 bg-white px-2 text-xs text-zinc-800"
          >
            <option value="">All labels</option>
            {labels.map((label) => <option key={label} value={label}>{label}</option>)}
          </select>
          <Badge tone="neutral" className="font-mono tabular-nums" role="status">
            {filtered.nodes.length} nodes · {filtered.edges.length} edges
          </Badge>
        </div>
      </header>

      {/* Canvas + Inspector */}
      <div className="grid min-h-[420px] flex-1 grid-cols-1 gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(235px,0.32fr)]">
        <div className="min-h-[360px] min-w-0">
          <GraphExplorerCanvas
            nodes={filtered.nodes}
            edges={filtered.edges}
            maxRenderNodes={maxRenderNodes}
            selectedId={selectedNode ? String(selectedNode.id) : null}
            selectedEdgeId={selectedEdge ? String(selectedEdge.id) : null}
            emptyTitle={nodes.length > 0 ? "No matching nodes" : undefined}
            emptyDescription={nodes.length > 0 ? "Change your search or label filter to see more results." : undefined}
            onSelectNode={onSelectNode}
            onSelectEdge={onSelectEdge}
            emptyAction={
              nodes.length > 0 ? (
                <Button variant="outline" onClick={() => { setSearch(""); setLabelFilter(null); }}>Clear filters</Button>
              ) : (
                <Button variant="outline" disabled={loading} onClick={() => void fetchSubgraph()}>
                  <RefreshCw className="size-3.5" aria-hidden="true" />
                  {loading ? "Fetching subgraph…" : "Query subgraph from server"}
                </Button>
              )
            }
          />
        </div>
        <div className="surface-card min-h-0 min-w-0 overflow-hidden rounded-2xl">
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
