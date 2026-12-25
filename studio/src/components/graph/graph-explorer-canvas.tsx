"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import Graph from "graphology";
import forceAtlas2 from "graphology-layout-forceatlas2";
import Sigma from "sigma";
import { EdgeArrowProgram } from "sigma/rendering";
import { Maximize2, Pause, Play, ZoomIn, ZoomOut, GitBranch, AlertTriangle } from "lucide-react";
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
  onSelectNode,
  onSelectEdge,
  emptyAction,
}: {
  nodes: GraphNode[];
  edges: GraphEdge[];
  maxRenderNodes?: number;
  selectedId?: string | null;
  onSelectNode?: (node: GraphNode) => void;
  onSelectEdge?: (edge: GraphEdge) => void;
  emptyAction?: React.ReactNode;
}) {
  const containerRef = useRef<HTMLDivElement>(null);
  const sigmaRef = useRef<Sigma | null>(null);
  const [layoutRunning, setLayoutRunning] = useState(false);
  const [hoveredNode, setHoveredNode] = useState<string | null>(null);
  const hoveredRef = useRef<string | null>(null);
  const selectedRef = useRef<string | null>(selectedId ?? null);
  hoveredRef.current = hoveredNode;
  selectedRef.current = selectedId ?? null;

  const { visibleNodes, visibleEdges, truncated, labelLegend } = useMemo(() => {
    const slicedNodes = nodes.slice(0, maxRenderNodes);
    const allowed = new Set(slicedNodes.map((n) => String(n.id)));
    const slicedEdges = edges.filter(
      (e) => allowed.has(String(e.source)) && allowed.has(String(e.target)),
    );
    const labels = new Map<string, string>();
    for (const n of slicedNodes) {
      const lbl = n.labels[0] ?? "Unlabeled";
      if (!labels.has(lbl)) labels.set(lbl, colorForLabel(lbl));
    }
    return {
      visibleNodes: slicedNodes,
      visibleEdges: slicedEdges,
      truncated: nodes.length > maxRenderNodes,
      labelLegend: Array.from(labels.entries()).slice(0, 8),
    };
  }, [nodes, edges, maxRenderNodes]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el || visibleNodes.length === 0) return;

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
        size: n.state === "selected" ? 11 : 8,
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
              : "rgba(10,10,11,0.28)",
          raw: e,
        });
      }
    });

    if (count > 1 && visibleEdges.length > 0) {
      forceAtlas2.assign(graph, {
        iterations: Math.min(120, Math.max(40, Math.floor(6000 / count))),
        settings: { gravity: 1.2, scalingRatio: 4, barnesHutOptimize: count > 150 },
      });
    }

    const sigma = new Sigma(graph, el, {
      allowInvalidContainer: false,
      renderEdgeLabels: visibleEdges.length <= 120,
      defaultEdgeType: "arrow",
      edgeProgramClasses: {
        arrow: EdgeArrowProgram,
      },
      labelFont: "Geist, ui-sans-serif, system-ui, sans-serif",
      labelColor: { color: "#0a0a0b" },
      labelSize: 12,
      nodeReducer: (node, data) => {
        const active = hoveredRef.current ?? selectedRef.current;
        if (!active) return data;
        if (node === active) {
          return { ...data, size: (data.size as number) + 3, color: "#6d28d9", highlighted: true, zIndex: 2 };
        }
        if (graph.hasNode(active) && graph.areNeighbors(node, active)) {
          return { ...data, zIndex: 1 };
        }
        return { ...data, color: "#d4d4d8", label: "", zIndex: 0 };
      },
      edgeReducer: (edge, data) => {
        const active = hoveredRef.current ?? selectedRef.current;
        if (!active) return data;
        const [src, dst] = graph.extremities(edge);
        if (src === active || dst === active) {
          return { ...data, color: "#6d28d9", size: 2.2 };
        }
        return { ...data, color: "rgba(10,10,11,0.06)", label: "" };
      },
    });

    sigma.on("enterNode", ({ node }) => {
      hoveredRef.current = node;
      setHoveredNode(node);
      sigma.refresh({ skipIndexation: true });
    });
    sigma.on("leaveNode", () => {
      hoveredRef.current = null;
      setHoveredNode(null);
      sigma.refresh({ skipIndexation: true });
    });
    sigma.on("clickNode", ({ node }) => {
      const raw = graph.getNodeAttribute(node, "raw") as GraphNode | undefined;
      if (raw && onSelectNode) onSelectNode(raw);
    });
    sigma.on("clickEdge", ({ edge }) => {
      const raw = graph.getEdgeAttribute(edge, "raw") as GraphEdge | undefined;
      if (raw && onSelectEdge) onSelectEdge(raw);
    });

    sigmaRef.current = sigma;
    return () => {
      sigma.kill();
      sigmaRef.current = null;
      setLayoutRunning(false);
    };
  }, [visibleNodes, visibleEdges, onSelectNode, onSelectEdge]);

  useEffect(() => {
    sigmaRef.current?.refresh({ skipIndexation: true });
  }, [selectedId]);

  const toggleLayout = () => {
    const sigma = sigmaRef.current;
    if (!sigma) return;
    const graph = sigma.getGraph();
    if (layoutRunning) {
      setLayoutRunning(false);
      return;
    }
    setLayoutRunning(true);
    forceAtlas2.assign(graph, {
      iterations: 60,
      settings: { gravity: 1.0, scalingRatio: 5 },
    });
    sigma.refresh();
    setTimeout(() => setLayoutRunning(false), 300);
  };

  if (visibleNodes.length === 0) {
    return (
      <EmptyStateCard
        icon={<GitBranch className="h-5 w-5" />}
        title="No graph entities loaded"
        description="Execute a Cypher-inspired ErgoQL query returning nodes or relationships to inspect them interactively on the WebGL canvas."
        action={emptyAction}
        className="h-full min-h-[360px]"
      />
    );
  }

  return (
    <div className="bg-ergo-dots relative h-full min-h-[360px] w-full overflow-hidden rounded-2xl border border-zinc-200 bg-white">
      <div ref={containerRef} className="h-full w-full" />

      {truncated && (
        <div className="surface-hud absolute left-3 top-3 flex items-center gap-2 rounded-xl border-amber-200 bg-amber-50/95 px-3 py-1.5 text-[11px] font-medium text-amber-900">
          <AlertTriangle className="h-3.5 w-3.5 text-amber-600" />
          Showing {visibleNodes.length.toLocaleString()} of {nodes.length.toLocaleString()} nodes
        </div>
      )}

      {/* Floating frosted glass toolbar */}
      <div className="surface-hud absolute right-3 top-3 flex items-center gap-1 rounded-xl p-1">
        <Button
          size="icon"
          variant="ghost"
          aria-label="Zoom in"
          onClick={() => sigmaRef.current?.getCamera().animatedZoom({ duration: 180 })}
        >
          <ZoomIn className="h-3.5 w-3.5" />
        </Button>
        <Button
          size="icon"
          variant="ghost"
          aria-label="Zoom out"
          onClick={() => sigmaRef.current?.getCamera().animatedUnzoom({ duration: 180 })}
        >
          <ZoomOut className="h-3.5 w-3.5" />
        </Button>
        <Button
          size="icon"
          variant="ghost"
          aria-label="Fit graph to view"
          onClick={() => sigmaRef.current?.getCamera().animatedReset({ duration: 220 })}
        >
          <Maximize2 className="h-3.5 w-3.5" />
        </Button>
        <Button
          size="icon"
          variant="ghost"
          aria-label="Re-run ForceAtlas2 layout"
          onClick={toggleLayout}
        >
          {layoutRunning ? <Pause className="h-3.5 w-3.5" /> : <Play className="h-3.5 w-3.5" />}
        </Button>
      </div>

      {/* Label color legend */}
      {labelLegend.length > 0 && (
        <div className="surface-hud absolute bottom-3 left-3 flex max-w-[85%] flex-wrap items-center gap-2 rounded-xl px-3 py-1.5">
          {labelLegend.map(([lbl, color]) => (
            <span key={lbl} className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-700">
              <span className="h-2.5 w-2.5 rounded-full" style={{ backgroundColor: color }} />
              {lbl}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
