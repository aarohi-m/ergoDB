"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import Graph from "graphology";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import { EdgeArrowProgram } from "sigma/rendering";
import { useReducedMotion } from "motion/react";
import { Maximize2, ZoomIn, ZoomOut, GitBranch, AlertTriangle } from "lucide-react";
import type { GraphEdge, GraphNode, VisualNodeState } from "@/lib/types";
import { EmptyStateCard } from "@/components/ui/composites";
import { Button } from "@/components/ui/primitives";

const LABEL_PALETTE = [
  "#0a0a0b", // Obsidian
  "#6d28d9", // Violet
  "#0284c7", // Sky
  "#059669", // Emerald
  "#d97706", // Amber
  "#e11d48", // Rose
  "#4338ca", // Indigo
  "#0d9488", // Teal
];

const STATE_COLOR: Record<VisualNodeState, string> = {
  default: "#0a0a0b",
  selected: "#6d28d9",
  visited: "#0284c7",
  rejected: "#a1a1aa",
  added: "#059669",
  removed: "#e11d48",
  modified: "#d97706",
  violating: "#be123c",
  simulated: "#0891b2",
};

function colorForLabel(label: string): string {
  let hash = 0;
  for (let i = 0; i < label.length; i++) {
    hash = (hash * 31 + label.charCodeAt(i)) | 0;
  }
  return LABEL_PALETTE[Math.abs(hash) % LABEL_PALETTE.length];
}

function nodeCaption(node: GraphNode): string {
  const candidate =
    node.properties.name ?? node.properties.title ?? node.properties.id ?? node.properties.label;
  if (typeof candidate === "string" && candidate.trim()) return candidate;
  if (typeof candidate === "number") return String(candidate);
  const firstLabel = node.labels[0];
  return firstLabel ? `${firstLabel} #${node.id}` : `Node #${node.id}`;
}

export function GraphExplorerCanvas({
  nodes,
  edges,
  maxRenderNodes = 1000,
  selectedId,
  selectedEdgeId,
  onSelectNode,
  onSelectEdge,
  emptyAction,
  emptyTitle = "No graph entities loaded",
  emptyDescription = "Run an ErgoQL query that returns nodes or relationships to see them here.",
}: {
  nodes: GraphNode[];
  edges: GraphEdge[];
  maxRenderNodes?: number;
  selectedId?: string | null;
  selectedEdgeId?: string | null;
  onSelectNode?: (node: GraphNode) => void;
  onSelectEdge?: (edge: GraphEdge) => void;
  emptyAction?: React.ReactNode;
  emptyTitle?: string;
  emptyDescription?: string;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sigmaRef = useRef<Sigma | null>(null);
  const reducedMotion = useReducedMotion();
  const [layout, setLayout] = useState<"force" | "ring">("force");
  const [rendererUnavailable, setRendererUnavailable] = useState(false);
  const hoveredRef = useRef<string | null>(null);
  const selectionRef = useRef({ selectedId, selectedEdgeId, onSelectNode, onSelectEdge });

  useEffect(() => {
    selectionRef.current = { selectedId, selectedEdgeId, onSelectNode, onSelectEdge };
    sigmaRef.current?.refresh({ skipIndexation: true });
  }, [selectedId, selectedEdgeId, onSelectNode, onSelectEdge]);

  const { visibleNodes, visibleEdges, truncated, labelLegend } = useMemo(() => {
    const slicedNodes = nodes.slice(0, maxRenderNodes);
    const allowed = new Set(slicedNodes.map((n) => String(n.id)));
    const eligibleEdges = edges.filter(
      (e) => allowed.has(String(e.source)) && allowed.has(String(e.target)),
    );
    const slicedEdges = eligibleEdges.slice(0, 5000);
    const labels = new Map<string, string>();
    for (const n of slicedNodes) {
      const lbl = n.labels[0] ?? "Unlabeled";
      if (!labels.has(lbl)) labels.set(lbl, colorForLabel(lbl));
    }
    return {
      visibleNodes: slicedNodes,
      visibleEdges: slicedEdges,
      truncated: nodes.length > slicedNodes.length || eligibleEdges.length > slicedEdges.length,
      labelLegend: Array.from(labels.entries()).slice(0, 8),
    };
  }, [nodes, edges, maxRenderNodes]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el || visibleNodes.length === 0) return;

    hoveredRef.current = null;
    const graph = new Graph({ multi: true, allowSelfLoops: true });
    const count = visibleNodes.length;
    visibleNodes.forEach((n, idx) => {
      const id = String(n.id);
      const angle = (idx / Math.max(count, 1)) * Math.PI * 2;
      const radius = Math.max(4, Math.sqrt(count) * 2.5);
      const baseColor =
        n.state && n.state !== "default"
          ? STATE_COLOR[n.state]
          : colorForLabel(n.labels[0] ?? "Unlabeled");
      graph.addNode(id, {
        label: nodeCaption(n),
        x: Math.cos(angle) * radius,
        y: Math.sin(angle) * radius,
        size: 6,
        color: baseColor,
        raw: n,
        visualState: n.state ?? "default",
      });
    });

    visibleEdges.forEach((e) => {
      const eid = String(e.id);
      const src = String(e.source);
      const dst = String(e.target);
      if (graph.hasNode(src) && graph.hasNode(dst) && !graph.hasEdge(eid)) {
        graph.addEdgeWithKey(eid, src, dst, {
          label: e.type,
          type: "arrow",
          size: 1.6,
          color:
            e.state && e.state !== "default"
              ? STATE_COLOR[e.state]
              : "rgba(63,50,86,0.34)",
          raw: e,
        });
      }
    });

    graph.forEachNode((id) => {
      graph.setNodeAttribute(id, "size", 5 + Math.min(6, Math.sqrt(graph.degree(id))));
    });

    if (layout === "force" && count > 1 && visibleEdges.length > 0) {
      forceAtlas2.assign(graph, {
        iterations: Math.min(120, Math.max(40, Math.floor(6000 / count))),
        settings: { gravity: 1.2, scalingRatio: 4, barnesHutOptimize: count > 150 },
      });
    }

    let sigma: Sigma;
    try {
      sigma = new Sigma(graph, el, {
        allowInvalidContainer: false,
        enableEdgeEvents: Boolean(selectionRef.current.onSelectEdge),
        zIndex: true,
        stagePadding: 58,
        labelRenderedSizeThreshold: 7,
        renderEdgeLabels: visibleEdges.length <= 120,
        defaultEdgeType: "arrow",
        edgeProgramClasses: {
          arrow: EdgeArrowProgram,
        },
        labelFont: "Geist, ui-sans-serif, system-ui, sans-serif",
        labelColor: { color: "#0a0a0b" },
        labelSize: 12,
        nodeReducer: (node, data) => {
          const { selectedId, selectedEdgeId } = selectionRef.current;
          const active = hoveredRef.current ?? (selectedId && graph.hasNode(selectedId) ? selectedId : null);
          const activeEdge = selectedEdgeId && graph.hasEdge(selectedEdgeId) ? selectedEdgeId : null;
          if (!active && !activeEdge) return data;
          if (node === active || (!active && activeEdge && graph.extremities(activeEdge).includes(node))) {
            return { ...data, size: data.size + 2.5, color: "#6d28d9", forceLabel: true, zIndex: 2 };
          }
          if (active && graph.areNeighbors(node, active)) {
            return { ...data, zIndex: 1 };
          }
          return { ...data, color: "#d4d4d8", label: "", zIndex: 0 };
        },
        edgeReducer: (edge, data) => {
          const { selectedId, selectedEdgeId } = selectionRef.current;
          const active = hoveredRef.current ?? (selectedId && graph.hasNode(selectedId) ? selectedId : null);
          const activeEdge = selectedEdgeId && graph.hasEdge(selectedEdgeId) ? selectedEdgeId : null;
          if (!active && !activeEdge) return data;
          const [src, dst] = graph.extremities(edge);
          if (edge === activeEdge || src === active || dst === active) {
            return { ...data, color: "#6d28d9", size: 2.2 };
          }
          return { ...data, color: "rgba(10,10,11,0.06)", label: "" };
        },
      });
    } catch {
      el.replaceChildren();
      setRendererUnavailable(true);
      return;
    }
    setRendererUnavailable(false);

    sigma.on("enterNode", ({ node }) => {
      hoveredRef.current = node;
      sigma.refresh({ skipIndexation: true });
    });
    sigma.on("leaveNode", () => {
      hoveredRef.current = null;
      sigma.refresh({ skipIndexation: true });
    });
    sigma.on("clickNode", ({ node }) => {
      const raw = graph.getNodeAttribute(node, "raw") as GraphNode | undefined;
      if (raw) selectionRef.current.onSelectNode?.(raw);
    });
    sigma.on("clickEdge", ({ edge }) => {
      const raw = graph.getEdgeAttribute(edge, "raw") as GraphEdge | undefined;
      if (raw) selectionRef.current.onSelectEdge?.(raw);
    });

    sigmaRef.current = sigma;
    return () => {
      sigma.kill();
      sigmaRef.current = null;
    };
  }, [visibleNodes, visibleEdges, layout]);

  const cameraDuration = reducedMotion ? 0 : 180;

  if (visibleNodes.length === 0) {
    return (
      <EmptyStateCard
        icon={<GitBranch className="h-5 w-5" />}
        title={emptyTitle}
        description={emptyDescription}
        action={emptyAction}
        className="h-full min-h-[360px]"
      />
    );
  }

  return (
    <div className="flex h-full min-h-[360px] min-w-0 flex-col overflow-hidden rounded-2xl border border-zinc-200 bg-white">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-200 px-3 py-2">
        <div className="flex items-center gap-2 text-xs font-semibold text-zinc-800">
          <GitBranch className="size-4 text-violet-700" aria-hidden="true" />
          Graph view
          <span className="font-mono text-[10px] font-normal tabular-nums text-zinc-600">
            {visibleNodes.length.toLocaleString()} nodes · {visibleEdges.length.toLocaleString()} edges
          </span>
        </div>
        <div role="group" aria-label="Graph layout" className="flex rounded-lg bg-zinc-100 p-0.5">
          {(["force", "ring"] as const).map((option) => (
            <button
              key={option}
              type="button"
              aria-pressed={layout === option}
              disabled={rendererUnavailable}
              onClick={() => setLayout(option)}
              className="min-h-8 rounded-md px-2.5 text-xs font-medium text-zinc-700 aria-pressed:bg-white aria-pressed:text-violet-800 aria-pressed:shadow-sm disabled:opacity-60"
            >
              {option === "force" ? "Connected" : "Ring"}
            </button>
          ))}
        </div>
      </div>
      <div className="relative isolate min-h-64 flex-1 overflow-hidden bg-[#fbfaff]">
        <div aria-hidden="true" className="bg-ergo-dots pointer-events-none absolute inset-0 opacity-55" />
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 bg-[radial-gradient(ellipse_at_center,#e9ddff80,transparent_70%)]" />
        <div ref={containerRef} className="absolute inset-0" aria-hidden="true" />

        {truncated && (
          <p className="surface-hud absolute left-3 top-3 flex max-w-[85%] items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs text-amber-900">
            <AlertTriangle className="size-3.5 shrink-0" aria-hidden="true" />
            Display capped at {visibleNodes.length.toLocaleString()} nodes and {visibleEdges.length.toLocaleString()} edges.
          </p>
        )}

        {rendererUnavailable ? (
          <p role="status" className="absolute inset-0 grid place-items-center p-6 text-center text-sm text-zinc-700">
            WebGL graph unavailable. Use the entity selector to inspect results.
          </p>
        ) : (
          <div role="group" aria-label="Graph zoom controls" className="surface-hud absolute right-3 bottom-3 flex flex-col gap-0.5 rounded-xl p-1">
            <Button size="icon" variant="ghost" aria-label="Zoom in" title="Zoom in" onClick={() => sigmaRef.current?.getCamera().animatedZoom({ duration: cameraDuration })}>
              <ZoomIn className="size-4" />
            </Button>
            <Button size="icon" variant="ghost" aria-label="Zoom out" title="Zoom out" onClick={() => sigmaRef.current?.getCamera().animatedUnzoom({ duration: cameraDuration })}>
              <ZoomOut className="size-4" />
            </Button>
            <Button size="icon" variant="ghost" aria-label="Fit graph to view" title="Fit graph to view" onClick={() => sigmaRef.current?.getCamera().animatedReset({ duration: cameraDuration })}>
              <Maximize2 className="size-4" />
            </Button>
          </div>
        )}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-zinc-200 px-3 py-2">
        <ul aria-label="Node labels" className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
          {labelLegend.map(([label, color]) => (
            <li key={label} className="inline-flex min-w-0 items-center gap-1.5 text-xs text-zinc-700">
              <span aria-hidden="true" className="size-2 shrink-0 rounded-full" style={{ backgroundColor: color }} />
              <span className="break-all">{label}</span>
            </li>
          ))}
        </ul>
        {(onSelectNode || onSelectEdge) && (
          <select
            aria-label="Inspect graph entity"
            className="min-h-9 max-w-full rounded-lg border border-zinc-300 bg-white px-2 text-xs text-zinc-800"
            value={
              selectedId && visibleNodes.some((node) => String(node.id) === selectedId)
                ? "node:" + selectedId
                : selectedEdgeId && visibleEdges.some((edge) => String(edge.id) === selectedEdgeId)
                  ? "edge:" + selectedEdgeId
                  : ""
            }
            onChange={(event) => {
              const value = event.target.value;
              if (value.startsWith("node:")) {
                const node = visibleNodes.find(({ id }) => String(id) === value.slice(5));
                if (node) onSelectNode?.(node);
              } else {
                const edge = visibleEdges.find(({ id }) => String(id) === value.slice(5));
                if (edge) onSelectEdge?.(edge);
              }
            }}
          >
            <option value="" disabled>Inspect entity…</option>
            {onSelectNode && (
              <optgroup label="Nodes">
                {visibleNodes.map((node) => (
                  <option key={node.id} value={"node:" + node.id}>{nodeCaption(node)} · #{node.id}</option>
                ))}
              </optgroup>
            )}
            {onSelectEdge && visibleEdges.length > 0 && (
              <optgroup label="Relationships">
                {visibleEdges.map((edge) => (
                  <option key={edge.id} value={"edge:" + edge.id}>{edge.type} · #{edge.id}</option>
                ))}
              </optgroup>
            )}
          </select>
        )}
      </div>
    </div>
  );
}
