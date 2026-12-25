# Visualization, Editor, and Telemetry Patterns

Implementation recipes for **Sigma.js + Graphology**, **Monaco Editor**, and **Recharts** in dark-first Next.js App Router applications (including static-export / offline builds).

## 1. Next.js SSR Guard (Client Component Wrapper)

Always put `"use client";` in the component calling `dynamic(..., { ssr: false })` — Next.js App Router rejects `ssr: false` inside Server Components:

```tsx
"use client";

import dynamic from "next/dynamic";

export const GraphExplorerCanvas = dynamic(
  () => import("@/components/graph/graph-explorer-canvas"),
  {
    ssr: false,
    loading: () => (
      <div className="surface-panel h-full animate-pulse rounded-xl motion-reduce:animate-none" />
    ),
  },
);
```

## 2. Sigma.js WebGL Lifecycle, Arrows & Semantic Reducers

Define explicit visual states so core exploration AND advanced views (ErgoTrace, ErgoVersion, ErgoSim, ErgoGuard) share the exact same canvas:

```ts
export type VisualNodeState =
  | "default"
  | "selected"
  | "visited"
  | "rejected"
  | "added"
  | "removed"
  | "modified"
  | "violating"
  | "simulated";

export const STATE_COLORS: Record<VisualNodeState, string> = {
  default: "#8b5cf6",
  selected: "#c084fc",
  visited: "#38bdf8",
  rejected: "#646470",
  added: "#10b981",
  removed: "#f43f5e",
  modified: "#f59e0b",
  violating: "#fb7185",
  simulated: "#22d3ee",
};
```

Critical Sigma.js rules:

- **Explicit container height & WebGL cleanup:** Give the mount container an explicit non-zero height (`h-full min-h-[360px]`) and **always call `sigma.kill()` in the `useEffect` cleanup**. Without cleanup, React Strict Mode's double-mount exhausts browser WebGL contexts.
- **Directed edge arrows (Sigma v3):** Register arrow edge program classes (e.g. `EdgeArrowProgram` from `sigma/rendering`) in `edgeProgramClasses` when rendering `type: "arrow"` edges.
- **Focus & dim reducers:** Keep hovered/selected node, direct neighbors, and active path edges bright; dim non-participating nodes to `#1f1f24` (labels hidden) and edges to `rgba(255,255,255,0.06)`.
- **Bounded layout & render cap:** Auto-stop `ForceAtlas2` after convergence / bounded iterations (e.g., 150 ticks or 2s) and expose Play/Pause in the floating `.surface-hud` bar. Enforce a render cap (e.g., `maxNodes = 1000`, `maxEdges = 3000`) and render an amber HUD banner showing the real rendered vs. total counts (e.g., `` `Showing ${rendered.toLocaleString()} of ${total.toLocaleString()} nodes` ``).

## 3. Monaco Editor: Offline Self-Hosting, Language, Theme & Byte-Span Markers

> **Offline / `output: 'export'` rule:** `@monaco-editor/react` loads assets from `cdn.jsdelivr.net` by default, which breaks offline `ergodb studio`. Copy `node_modules/monaco-editor/min/vs` into `public/monaco/vs` during build and call `loader.config({ paths: { vs: "/monaco/vs" } })` before mounting.

```ts
import type * as Monaco from "monaco-editor";

export function registerErgoQL(monaco: typeof Monaco) {
  if (!monaco.languages.getLanguages().some((l) => l.id === "ergoql")) {
    monaco.languages.register({ id: "ergoql" });
    monaco.languages.setMonarchTokensProvider("ergoql", {
      ignoreCase: true,
      keywords: [
        "MATCH", "OPTIONAL", "WHERE", "RETURN", "DISTINCT", "CREATE", "MERGE",
        "SET", "REMOVE", "DELETE", "DETACH", "WITH", "UNWIND", "UNION", "ALL",
        "ORDER", "BY", "ASC", "DESC", "SKIP", "LIMIT", "AND", "OR", "NOT", "XOR",
        "IS", "NULL", "IN", "STARTS", "ENDS", "CONTAINS", "AS", "OF", "BEGIN",
        "COMMIT", "ROLLBACK", "EXPLAIN", "PROFILE", "CALL", "YIELD", "INDEX",
        "ON", "DROP", "SHOW", "UNIQUE", "TRUE", "FALSE",
      ],
      tokenizer: {
        root: [
          [/--.*$/, "comment"],
          [/"([^"\\]|\\.)*"/, "string"],
          [/'([^'\\]|\\.)*'/, "string"],
          [/\$[a-zA-Z_]\w*/, "variable"],
          [/:\s*[a-zA-Z_]\w*/, "type"],
          [/\d+(\.\d+)?/, "number"],
          [/[a-zA-Z_]\w*/, { cases: { "@keywords": "keyword", "@default": "identifier" } }],
        ],
      },
    });
  }

  monaco.editor.defineTheme("ergo-dark", {
    base: "vs-dark",
    inherit: true,
    rules: [
      { token: "keyword", foreground: "c084fc", fontStyle: "bold" },
      { token: "type", foreground: "22d3ee" },
      { token: "string", foreground: "34d399" },
      { token: "number", foreground: "fbbf24" },
      { token: "variable", foreground: "e4e4e7" },
      { token: "comment", foreground: "8b8b96", fontStyle: "italic" },
    ],
    colors: {
      "editor.background": "#09090b",
      "editor.lineHighlightBackground": "#131317",
      "editor.selectionBackground": "#8b5cf638",
      "editorLineNumber.foreground": "#7d7d8a",
      "editorLineNumber.activeForeground": "#d4d4d8",
      "editorCursor.foreground": "#a855f7",
      "editorGutter.background": "#09090b",
    },
  });
  monaco.editor.setTheme("ergo-dark");
}

/** Converts UTF-8 byte offsets from ErgoDB spans into Monaco UTF-16 code-unit offsets. */
function utf8ByteOffsetToUtf16(text: string, targetByte: number): number {
  const encoder = new TextEncoder();
  let bytes = 0;
  let utf16 = 0;
  for (const ch of text) {
    if (bytes >= targetByte) break;
    bytes += encoder.encode(ch).length;
    utf16 += ch.length; // 1 for BMP, 2 for surrogate pairs (emoji)
  }
  return utf16;
}

export function applyErrorMarker(
  monaco: typeof Monaco,
  model: Monaco.editor.ITextModel,
  message: string,
  span?: { start: number; end: number },
) {
  if (!span) {
    monaco.editor.setModelMarkers(model, "ergoql", []);
    return;
  }
  const source = model.getValue();
  const startOffset = utf8ByteOffsetToUtf16(source, span.start);
  const endOffset = Math.max(startOffset + 1, utf8ByteOffsetToUtf16(source, span.end));
  const startPos = model.getPositionAt(startOffset);
  const endPos = model.getPositionAt(endOffset);
  monaco.editor.setModelMarkers(model, "ergoql", [
    {
      severity: monaco.MarkerSeverity.Error,
      message,
      startLineNumber: startPos.lineNumber,
      startColumn: startPos.column,
      endLineNumber: endPos.lineNumber,
      endColumn: endPos.column,
    },
  ]);
}
```

## 4. Recharts Gradient Area Chart (Unique IDs & Zero Jitter)

```tsx
"use client";

import { useId } from "react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";

const fmtCompact = (v: number) =>
  v >= 1000 ? `${(v / 1000).toFixed(1)}k` : `${v}`;

export function TelemetryAreaChart({
  data,
  dataKey,
  unit = "",
}: {
  data: { ts: string; [k: string]: string | number }[];
  dataKey: string;
  unit?: string;
}) {
  const gradId = useId().replace(/:/g, "");
  return (
    <div className="min-w-0 w-full">
      <ResponsiveContainer width="100%" height={220} minWidth={0}>
        <AreaChart data={data} margin={{ top: 8, right: 8, bottom: 0, left: 0 }}>
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="rgba(139, 92, 246, 0.30)" />
              <stop offset="100%" stopColor="rgba(139, 92, 246, 0.0)" />
            </linearGradient>
          </defs>
          <CartesianGrid vertical={false} stroke="rgba(255,255,255,0.06)" strokeDasharray="3 3" />
          <XAxis dataKey="ts" tick={{ fill: "#8b8b96", fontSize: 11 }} axisLine={false} tickLine={false} />
          <YAxis
            width={48}
            tickFormatter={fmtCompact}
            tick={{ fill: "#8b8b96", fontSize: 11 }}
            axisLine={false}
            tickLine={false}
          />
          <Tooltip
            content={({ active, payload, label }) =>
              active && payload?.length ? (
                <div className="surface-hud rounded-lg px-3 py-2 font-mono text-xs tabular-nums">
                  <div className="text-zinc-400">{label}</div>
                  <div className="text-zinc-100">
                    {payload[0].value}
                    {unit ? ` ${unit}` : ""}
                  </div>
                </div>
              ) : null
            }
          />
          <Area
            type="monotone"
            dataKey={dataKey}
            stroke="#8b5cf6"
            strokeWidth={1.75}
            fill={`url(#${gradId})`}
            isAnimationActive={false}
          />
        </AreaChart>
      </ResponsiveContainer>
    </div>
  );
}
```

## 5. Execution Plan & `PROFILE` Tree Cards

- Render each operator node as a compact `.surface-panel` card with indentation guide lines connecting parent → child.
- Display **real** metrics only: operator name, estimated rows (`est`), actual rows (`act`), elapsed time (`ms`), index badge when used, and a proportional horizontal violet bar scaled against total query time.
