"use client";

import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Braces, CircuitBoard, Database, GitFork, HardDrive, Layers3, Play, RotateCcw, Workflow } from "lucide-react";

const MODULES = [
  { name: "Core engine", x: 50, y: 48, icon: Database, detail: "Shared property graph engine for embedded and server modes." },
  { name: "ErgoQL", x: 20, y: 26, icon: Braces, detail: "Parses graph patterns and expressions into a query tree." },
  { name: "Planner", x: 53, y: 17, icon: Workflow, detail: "Turns the query tree into operators you can inspect with EXPLAIN." },
  { name: "Index", x: 81, y: 32, icon: GitFork, detail: "Helps find matching graph records without scanning them all." },
  { name: "Snapshot", x: 20, y: 67, icon: Layers3, detail: "Gives a transaction a consistent view of the graph." },
  { name: "Pages", x: 54, y: 79, icon: HardDrive, detail: "Stores graph records in checksummed pages on disk." },
  { name: "WAL", x: 80, y: 70, icon: CircuitBoard, detail: "Records writes for recovery before a commit returns." },
] as const;

const LINKS = [[1, 2], [2, 0], [2, 3], [3, 0], [0, 4], [0, 5], [0, 6], [4, 6], [6, 5], [3, 5]] as const;

function traverse(start: number) {
  const hops = new Map([[start, 0]]);
  const queue = [start];
  for (const node of queue) {
    for (const [a, b] of LINKS) {
      const next = a === node ? b : b === node ? a : -1;
      if (next < 0 || hops.has(next)) continue;
      hops.set(next, hops.get(node)! + 1);
      queue.push(next);
    }
  }
  return hops;
}

function TopologyConnections({ selected, hops }: { selected: number; hops: Map<number, number> | null }) {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;

    const draw = () => {
      const { width, height } = canvas.getBoundingClientRect();
      const scale = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
      ctx.setTransform(scale, 0, 0, scale, 0, 0);

      for (const [a, b] of LINKS) {
        const start = MODULES[a];
        const end = MODULES[b];
        const x1 = start.x * width / 100;
        const y1 = start.y * height / 100;
        const x2 = end.x * width / 100;
        const y2 = end.y * height / 100;
        const active = a === selected || b === selected;
        const visited = hops && hops.get(a) !== hops.get(b);
        ctx.beginPath();
        ctx.moveTo(x1, y1);
        ctx.bezierCurveTo((x1 + x2) / 2, y1, (x1 + x2) / 2, y2, x2, y2);
        ctx.strokeStyle = active ? "#ad8cff" : visited ? "#8055c4" : "#454054";
        ctx.lineWidth = active ? 1.5 : 1;
        ctx.setLineDash(active || visited ? [] : [4, 5]);
        ctx.stroke();
      }
    };
    draw();
    const observer = new ResizeObserver(draw);
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [selected, hops]);

  return <canvas ref={ref} className="pointer-events-none absolute inset-0 size-full" aria-hidden="true" />;
}

export function InteractiveGraphStage() {
  const [selected, setSelected] = useState(0);
  const [hops, setHops] = useState<Map<number, number> | null>(null);
  const activeModule = MODULES[selected];

  return (
    <section className="topology-console" aria-labelledby="topology-title">
      <header className="flex items-center justify-between gap-2 border-b border-white/10 px-3 py-3 sm:px-5">
        <h2 id="topology-title" className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
          <Workflow className="hidden size-4 text-violet-300 min-[375px]:block" aria-hidden="true" />
          Architecture graph
        </h2>
        <span className="rounded-md border border-white/15 bg-white/5 px-2 py-1 font-mono text-[10px] text-zinc-300">
          Interactive demo
        </span>
      </header>
      <div className="topology-stage">
        <div className="topology-orbits" aria-hidden="true" />
        <TopologyConnections selected={selected} hops={hops} />
        <span className="pointer-events-none absolute left-3 top-3 font-mono text-[10px] tracking-wider text-zinc-400 sm:left-5">
          {MODULES.length} modules / {LINKS.length} links
        </span>
        {MODULES.map(({ name, x, y, icon: Icon }, index) => {
          const hop = hops?.get(index);
          return (
            <button
              key={name}
              type="button"
              className="topology-node"
              style={{ left: `${x}%`, top: `${y}%`, "--hop-delay": `${(hop ?? 0) * 120}ms` } as CSSProperties}
              aria-pressed={selected === index}
              onClick={() => { setSelected(index); setHops(null); }}
            >
              <span className="topology-node-icon">
                {hop !== undefined && <span className="topology-pulse" aria-hidden="true" />}
                <Icon className="size-4" aria-hidden="true" />
              </span>
              <span className="topology-node-label">{name}</span>
            </button>
          );
        })}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/10 bg-white/[0.035] px-3 py-3.5 sm:px-5">
        <div className="min-w-0 flex-1 basis-36" aria-live="polite" aria-atomic="true">
          <p className="flex items-center gap-2 text-sm font-semibold text-white">
            <span className="size-1.5 rounded-full bg-violet-400" aria-hidden="true" />
            {activeModule.name}
          </p>
          <p className="mt-1 max-w-[38ch] text-xs leading-relaxed text-zinc-300">
            {hops ? `Breadth-first traversal reached ${hops.size} modules in ${Math.max(...hops.values())} hops.` : activeModule.detail}
          </p>
        </div>
        <button type="button" className="topology-action" onClick={() => setHops(hops ? null : traverse(selected))}>
          {hops ? <RotateCcw className="size-3.5" aria-hidden="true" /> : <Play className="size-3.5" aria-hidden="true" />}
          {hops ? "Reset traversal" : "Run traversal"}
        </button>
      </div>
    </section>
  );
}
