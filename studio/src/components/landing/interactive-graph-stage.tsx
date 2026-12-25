"use client";

import { useEffect, useRef, useState } from "react";
import { Sparkles } from "lucide-react";

interface SimNode {
  x: number;
  y: number;
  vx: number;
  vy: number;
  r: number;
  label: string;
  color: string;
  wave: number; // BFS pulse intensity 0..1
}

interface SimEdge {
  a: number;
  b: number;
  progress: number;
  speed: number;
}

const NODE_DEFS: { label: string; color: string; x: number; y: number; r: number }[] = [
  { label: "Node", color: "#0a0a0b", x: 0.5, y: 0.48, r: 9 },
  { label: "Index", color: "#6d28d9", x: 0.24, y: 0.26, r: 7 },
  { label: "WAL", color: "#059669", x: 0.77, y: 0.25, r: 7.5 },
  { label: "B+Tree", color: "#0284c7", x: 0.16, y: 0.62, r: 6.5 },
  { label: "Snapshot", color: "#d97706", x: 0.84, y: 0.6, r: 6.5 },
  { label: "Query", color: "#6d28d9", x: 0.36, y: 0.17, r: 5.5 },
  { label: "Planner", color: "#0a0a0b", x: 0.63, y: 0.16, r: 5.5 },
  { label: "Buffer", color: "#0284c7", x: 0.32, y: 0.77, r: 6 },
  { label: "Page", color: "#0a0a0b", x: 0.66, y: 0.78, r: 6 },
  { label: "Vector", color: "#e11d48", x: 0.11, y: 0.42, r: 5 },
  { label: "Proof", color: "#059669", x: 0.89, y: 0.41, r: 5 },
  { label: "Edge", color: "#4338ca", x: 0.49, y: 0.84, r: 5.5 },
];

const EDGE_PAIRS: [number, number][] = [
  [0, 1], [0, 2], [0, 3], [0, 4], [0, 7], [0, 8], [0, 11],
  [1, 5], [5, 6], [6, 2], [1, 3], [3, 9], [9, 1],
  [2, 4], [4, 10], [10, 2], [3, 7], [7, 11], [11, 8], [8, 4],
  [5, 0], [6, 0], [7, 8], [1, 6],
];

/**
 * Ambient interactive topology canvas strictly for architectural hero illustration
 * (not presented as live database records). Click any node to trigger a BFS ripple.
 */
export function InteractiveGraphStage() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const pointerRef = useRef<{ x: number; y: number; active: boolean }>({
    x: 0,
    y: 0,
    active: false,
  });
  const nodesRef = useRef<SimNode[]>([]);
  const edgesRef = useRef<SimEdge[]>([]);
  const [pulseCount, setPulseCount] = useState(0);
  const [activeLabel, setActiveLabel] = useState<string>("Click any node");

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const prefersReduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let width = 0;
    let height = 0;
    let raf = 0;

    const init = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      width = Math.max(320, rect.width);
      height = Math.max(280, rect.height);
      canvas.width = width * dpr;
      canvas.height = height * dpr;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

      if (nodesRef.current.length === 0) {
        nodesRef.current = NODE_DEFS.map((d) => ({
          x: d.x * width,
          y: d.y * height,
          vx: (Math.random() - 0.5) * 0.16,
          vy: (Math.random() - 0.5) * 0.16,
          r: d.r,
          label: d.label,
          color: d.color,
          wave: 0,
        }));
        edgesRef.current = EDGE_PAIRS.map(([a, b], i) => ({
          a,
          b,
          progress: (i * 0.19) % 1,
          speed: 0.004 + (i % 4) * 0.0012,
        }));
      } else {
        nodesRef.current.forEach((n, i) => {
          n.x = NODE_DEFS[i].x * width;
          n.y = NODE_DEFS[i].y * height;
        });
      }
    };

    init();
    const ro = new ResizeObserver(init);
    ro.observe(canvas);

    const draw = (t: number) => {
      ctx.clearRect(0, 0, width, height);

      const nodes = nodesRef.current;
      const edges = edgesRef.current;
      const ptr = pointerRef.current;

      // Subtle breathing motion & gentle pointer attraction
      for (let i = 0; i < nodes.length; i++) {
        const n = nodes[i];
        const homeX = NODE_DEFS[i].x * width;
        const homeY = NODE_DEFS[i].y * height;
        const floatX = prefersReduced ? 0 : Math.sin(t * 0.0008 + i * 1.4) * 5;
        const floatY = prefersReduced ? 0 : Math.cos(t * 0.0009 + i * 1.1) * 4;
        let tx = homeX + floatX;
        let ty = homeY + floatY;

        if (ptr.active) {
          const dx = ptr.x - n.x;
          const dy = ptr.y - n.y;
          const dist = Math.hypot(dx, dy);
          if (dist < 160 && dist > 1) {
            tx += (dx / dist) * 14 * (1 - dist / 160);
            ty += (dy / dist) * 14 * (1 - dist / 160);
          }
        }
        n.x += (tx - n.x) * 0.08;
        n.y += (ty - n.y) * 0.08;
        n.wave = Math.max(0, n.wave - 0.018);
      }

      // Edges + travelling traversal pulse dots
      for (const e of edges) {
        const na = nodes[e.a];
        const nb = nodes[e.b];
        const boost = Math.max(na.wave, nb.wave);

        ctx.beginPath();
        ctx.moveTo(na.x, na.y);
        ctx.lineTo(nb.x, nb.y);
        ctx.strokeStyle =
          boost > 0.05
            ? `rgba(109, 40, 217, ${0.22 + boost * 0.65})`
            : "rgba(10, 10, 11, 0.12)";
        ctx.lineWidth = boost > 0.05 ? 1.8 : 1.1;
        ctx.stroke();

        // Directed pulse particle
        if (!prefersReduced) {
          e.progress = (e.progress + e.speed) % 1;
          const px = na.x + (nb.x - na.x) * e.progress;
          const py = na.y + (nb.y - na.y) * e.progress;
          ctx.beginPath();
          ctx.arc(px, py, boost > 0.1 ? 3 : 2, 0, Math.PI * 2);
          ctx.fillStyle = boost > 0.1 ? "#7c3aed" : "rgba(10, 10, 11, 0.35)";
          ctx.fill();
        }
      }

      // Nodes + wave halos + crisp pill labels
      ctx.font = '600 10px var(--font-geist-mono), ui-monospace, monospace';
      ctx.textAlign = "center";
      for (const n of nodes) {
        if (n.wave > 0.02) {
          ctx.beginPath();
          ctx.arc(n.x, n.y, n.r + (1 - n.wave) * 28, 0, Math.PI * 2);
          ctx.strokeStyle = `rgba(109, 40, 217, ${n.wave * 0.55})`;
          ctx.lineWidth = 1.5;
          ctx.stroke();
        }

        // Soft outer ring
        ctx.beginPath();
        ctx.arc(n.x, n.y, n.r + 5, 0, Math.PI * 2);
        ctx.fillStyle = "rgba(255, 255, 255, 0.92)";
        ctx.fill();
        ctx.strokeStyle = n.wave > 0.1 ? "rgba(109, 40, 217, 0.45)" : "rgba(10, 10, 11, 0.12)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Core dot
        ctx.beginPath();
        ctx.arc(n.x, n.y, n.r, 0, Math.PI * 2);
        ctx.fillStyle = n.color;
        ctx.fill();

        // Label badge below node
        const lw = ctx.measureText(n.label).width + 12;
        const lx = n.x - lw / 2;
        const ly = n.y + n.r + 10;
        ctx.fillStyle = "rgba(255, 255, 255, 0.92)";
        ctx.strokeStyle = "rgba(10, 10, 11, 0.09)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(lx, ly, lw, 16, 6);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = "#0a0a0b";
        ctx.fillText(n.label, n.x, ly + 11.5);
      }

      raf = requestAnimationFrame(draw);
    };

    raf = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, []);

  const triggerRipple = (clientX: number, clientY: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const x = clientX - rect.left;
    const y = clientY - rect.top;
    const nodes = nodesRef.current;
    let best = 0;
    let bestDist = Infinity;
    nodes.forEach((n, i) => {
      const d = Math.hypot(n.x - x, n.y - y);
      if (d < bestDist) {
        bestDist = d;
        best = i;
      }
    });

    // BFS wave across connected neighbors
    const distMap = new Map<number, number>([[best, 0]]);
    const queue = [best];
    while (queue.length > 0) {
      const cur = queue.shift()!;
      const curD = distMap.get(cur)!;
      if (curD >= 3) continue;
      for (const [a, b] of EDGE_PAIRS) {
        const nxt = a === cur ? b : b === cur ? a : -1;
        if (nxt !== -1 && !distMap.has(nxt)) {
          distMap.set(nxt, curD + 1);
          queue.push(nxt);
        }
      }
    }
    distMap.forEach((hop, idx) => {
      window.setTimeout(() => {
        if (nodesRef.current[idx]) {
          nodesRef.current[idx].wave = Math.max(0.35, 1 - hop * 0.22);
        }
      }, hop * 110);
    });
    setActiveLabel(`BFS from ${nodes[best]?.label ?? "Node"}`);
    setPulseCount((c) => c + 1);
  };

  return (
    <div className="bg-ergo-dots relative h-[360px] w-full overflow-hidden rounded-3xl border border-zinc-200/90 bg-white shadow-[0_24px_64px_-32px_rgba(10,10,11,0.22)] md:h-[420px]">
      <canvas
        ref={canvasRef}
        onPointerMove={(e) => {
          const rect = e.currentTarget.getBoundingClientRect();
          pointerRef.current = { x: e.clientX - rect.left, y: e.clientY - rect.top, active: true };
        }}
        onPointerLeave={() => {
          pointerRef.current.active = false;
        }}
        onClick={(e) => triggerRipple(e.clientX, e.clientY)}
        className="h-full w-full cursor-pointer"
        aria-label="Interactive conceptual ErgoDB architecture topology — click any node to trigger a BFS ripple"
      />

      <div className="surface-hud pointer-events-none absolute left-4 top-4 inline-flex items-center gap-2 rounded-full px-3 py-1 font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-700">
        <span className="h-1.5 w-1.5 rounded-full bg-violet-600" aria-hidden />
        Interactive Architecture Topology
      </div>

      <div className="surface-hud pointer-events-none absolute bottom-4 right-4 flex items-center gap-2 rounded-xl px-3 py-1.5 font-mono text-[11px] text-zinc-700">
        <Sparkles className="h-3.5 w-3.5 text-violet-600" />
        <span>{activeLabel}</span>
        {pulseCount > 0 && (
          <span className="rounded bg-zinc-950 px-1.5 py-0.5 text-[10px] text-white tabular-nums">
            {pulseCount}
          </span>
        )}
      </div>
    </div>
  );
}
