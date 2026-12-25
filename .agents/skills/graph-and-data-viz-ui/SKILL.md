---
name: graph-and-data-viz-ui
description: Use when building interactive graph explorers (Sigma.js, Graphology), code/query editors (Monaco Editor), or live telemetry charts (Recharts) inside dark-themed developer tools and database studios.
---

# Graph and Data Visualization UI

Make dense technical visualizations — node-link graphs, query editors, execution plans, and live metrics — look flagship-grade while remaining fast on large datasets.

## Core Principles

1. **WebGL-First for Graphs:** Render graphs with **Sigma.js + Graphology** (never large SVG node arrays). Enforce a configurable render cap with an explicit truncation banner so 50k-node results never freeze the tab.
2. **Focus & Dim Reducers:** On hover, selection, or path highlight, keep matched nodes/edges crisp and glowing while dimming unrelated elements to ~12–18% alpha via Sigma `nodeReducer` / `edgeReducer` — zero full graph rebuilds.
3. **Overlay-Ready Visual States:** Support semantic visual states directly in reducers so debugging, diffing, simulation, and constraint UIs plug into the same canvas (`default`, `selected`, `visited`, `rejected`, `added`, `removed`, `modified`, `violating`, `simulated`).
4. **Floating HUD Controls:** Float minimal frosted glass toolbars (`zoom`, `fit`, `layout play/pause`, `node cap`, `legend`) inside the canvas corners instead of eating vertical viewport height.
5. **Editor Parity:** Register custom Monarch syntax tokenization and a matching `#09090B` / `#8B5CF6` Monaco theme, plus real `setModelMarkers` diagnostics mapped from backend `{line, column, start, end}` spans.
6. **Live Telemetry Charts:** Use **Recharts** with subtle vertical linear-gradient area fills, horizontal-only dashed gridlines (`stroke="rgba(255,255,255,0.06)"`), `tabular-nums` tooltips, and fixed `YAxis` width so streaming updates never shift horizontally.

## Quick Reference

| Surface | Library | Key Visual Signature |
| --- | --- | --- |
| Graph canvas | Sigma.js + Graphology + ForceAtlas2 | Dark stage, halo on selection, semantic state reducers, edge arrows |
| Query editor | Monaco Editor | Custom Monarch tokenizer, purple keywords, inline error squiggles |
| Metrics / Sparklines | Recharts | Soft gradient area fill, hairline dashed grid, dark frosted tooltip |
| Plan / Profile tree | Custom React tree cards | Proportional horizontal latency/row bar per operator node |

## Detailed Reference

Load [viz-and-editor-patterns.md](./references/viz-and-editor-patterns.md) for concrete TypeScript patterns covering Sigma.js reducers, semantic state palette, Monaco dark theme + diagnostics, and Recharts gradient area charts.

## Common Mistakes

- **Running ForceAtlas2 forever:** Auto-stop layout after convergence / timeout so CPU drops to 0% and nodes don't jitter while inspecting.
- **Re-creating the `Graph` instance per filter change:** Mutate reducer state or attributes in place for instant hover/filter response.
- **Chart axis jitter on WebSocket ticks:** Pin `YAxis` width and disable Recharts enter animation (`isAnimationActive={false}`) on high-frequency streams.
- **SSR crashes:** Dynamically import Sigma.js, Graphology layouts, and Monaco with `ssr: false` inside a `"use client"` wrapper in Next.js App Router.
