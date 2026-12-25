# Component Catalog & Composition Blueprints

Modular React + TypeScript + Tailwind v4 + shadcn/ui patterns for dense, responsive, component-heavy developer studios.

## 1. Workbench Shell Anatomy (`SplitWorkbench`)

```text
+-------------------------------------------------------------------+
| TopBar: Brand | DB/Branch Badge | Cmd+K Search | StatusBeacon     |
+---+---------------+-------------------------------+---------------+
| R | Collapsible   | Resizable Central Stage       | Contextual    |
| A | Left Sidebar  |  - Multi-tab Monaco Editor    | Inspector     |
| I | (Schema/Tree/ |  - Toolbar (Run/Explain/Prof) | (Node / Edge  |
| L |  Saved/Hist)  |  - Results (Graph/Table/JSON) |  Props/Edit)  |
+---+---------------+-------------------------------+---------------+
| StatusBar: Engine State | Latency | Active Txns | WAL | Shortcuts |
+-------------------------------------------------------------------+
```

```tsx
"use client";

import { Group, Panel, Separator } from "react-resizable-panels";

export function SplitWorkbench({
  sidebar,
  main,
  inspector,
}: {
  sidebar: React.ReactNode;
  main: React.ReactNode;
  inspector?: React.ReactNode;
}) {
  return (
    <Group orientation="horizontal" className="h-full min-h-0 min-w-0">
      <Panel defaultSize="20%" minSize="14%" maxSize="32%" className="min-w-0 overflow-auto">
        {sidebar}
      </Panel>
      <Separator className="w-px bg-white/8 transition-colors hover:bg-violet-500/60" />
      <Panel defaultSize={inspector ? "56%" : "80%"} minSize="35%" className="min-w-0 overflow-hidden">
        {main}
      </Panel>
      {inspector && (
        <>
          <Separator className="w-px bg-white/8 transition-colors hover:bg-violet-500/60" />
          <Panel defaultSize="24%" minSize="18%" maxSize="38%" className="min-w-0 overflow-auto">
            {inspector}
          </Panel>
        </>
      )}
    </Group>
  );
}
```

> **Note (`react-resizable-panels`):** Pin your major version in `package.json`. v4 uses `Group` / `Panel` / `Separator` / `orientation` (whereas v2/v3 used `PanelGroup` / `PanelResizeHandle` / `direction` / `autoSaveId`).

## 2. Reusable Component Blueprints

### `KbdHint`

```tsx
export function KbdHint({ children }: { children: React.ReactNode }) {
  return (
    <kbd className="rounded border border-white/10 bg-white/5 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
      {children}
    </kbd>
  );
}
```

### `StatTile` (Real-Data-Only KPI)

```tsx
export function StatTile({
  label,
  value,
  unit,
  hint,
  loading,
  sparkline,
}: {
  label: string;
  value: string | number | null; // null renders honest disconnected state
  unit?: string;
  hint?: string;
  loading?: boolean;
  sparkline?: React.ReactNode;
}) {
  return (
    <div className="surface-panel flex min-w-0 flex-col justify-between gap-3 rounded-xl p-4">
      <div className="flex items-center justify-between gap-2">
        <span className="text-[11px] font-medium uppercase tracking-wider text-zinc-400">
          {label}
        </span>
        {value === null && !loading && (
          <span className="rounded border border-rose-500/30 bg-rose-500/10 px-1.5 py-0.5 text-[10px] font-medium text-rose-300">
            Offline
          </span>
        )}
      </div>
      {loading ? (
        <div className="h-8 w-24 animate-pulse rounded bg-white/[0.06] motion-reduce:animate-none" />
      ) : (
        <div className="flex items-baseline gap-1.5">
          <span className="font-mono text-2xl font-semibold tabular-nums tracking-tight text-zinc-50">
            {value ?? "—"}
          </span>
          {unit && value !== null && <span className="font-mono text-xs text-zinc-400">{unit}</span>}
        </div>
      )}
      {sparkline}
      {hint && <p className="truncate text-xs text-zinc-400">{hint}</p>}
    </div>
  );
}
```

### `StatusBeacon` (Live Connection Indicator)

```tsx
export function StatusBeacon({ state }: { state: "live" | "connecting" | "offline" }) {
  const tone =
    state === "live"
      ? "bg-emerald-400"
      : state === "connecting"
        ? "bg-amber-400"
        : "bg-rose-400";
  const label = state === "live" ? "Connected" : state === "connecting" ? "Connecting" : "Offline";
  return (
    <span
      role="status"
      aria-live="polite"
      className="inline-flex items-center gap-2 rounded-full border border-white/10 bg-white/[0.03] px-2.5 py-1 text-xs font-medium text-zinc-200"
    >
      <span className="relative flex h-2 w-2" aria-hidden>
        {state === "live" && (
          <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400/60 motion-reduce:animate-none" />
        )}
        <span className={`relative inline-flex h-2 w-2 rounded-full ${tone}`} />
      </span>
      {label}
    </span>
  );
}
```

### `FilterPillBar`

```tsx
export function FilterPillBar({
  items,
  selected,
  onToggle,
  onClear,
}: {
  items: { key: string; label: string; count: number }[];
  selected: Set<string>;
  onToggle: (key: string) => void;
  onClear: () => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filters">
      {items.map((item) => {
        const active = selected.has(item.key);
        return (
          <button
            key={item.key}
            type="button"
            aria-pressed={active}
            onClick={() => onToggle(item.key)}
            className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs transition-colors ${
              active
                ? "border-violet-500/45 bg-violet-500/15 text-violet-100"
                : "border-white/10 bg-white/[0.02] text-zinc-300 hover:border-white/20"
            }`}
          >
            <span>{item.label}</span>
            <span className="font-mono text-[10px] tabular-nums text-zinc-400">{item.count}</span>
          </button>
        );
      })}
      {selected.size > 0 && (
        <button
          type="button"
          onClick={onClear}
          className="px-2 py-1 text-xs text-zinc-400 hover:text-zinc-100"
        >
          Clear
        </button>
      )}
    </div>
  );
}
```

### `EmptyStateCard`

```tsx
export function EmptyStateCard({
  icon,
  title,
  description,
  action,
}: {
  icon: React.ReactNode;
  title: string;
  description: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="bg-ergo-grid surface-panel flex min-h-48 flex-col items-center justify-center gap-3 rounded-xl p-8 text-center">
      <div className="flex h-10 w-10 items-center justify-center rounded-lg border border-white/10 bg-white/[0.04] text-zinc-300">
        {icon}
      </div>
      <h3 className="text-sm font-semibold text-zinc-100">{title}</h3>
      <p className="max-w-sm text-xs text-zinc-400">{description}</p>
      {action && <div className="pt-1">{action}</div>}
    </div>
  );
}
```

### `CommandPaletteShell` (`Cmd+K` / `Ctrl+K`)

Use shadcn/ui `CommandDialog` (`cmdk`): group items under **Navigation**, **Query Actions**, **Schema**, and **Connection**, with `<KbdHint>` aligned right. Bind `Cmd/Ctrl+K` inside a client `useEffect` cleaning up the listener on unmount.

## 3. Virtualized Data Table Standards

- Virtualize rows (`@tanstack/react-virtual`) when `rows.length > 200`.
- **Sticky & virtualized layout rule:** Never place `position: sticky` inside an ancestor with `overflow: hidden` — scroll on the direct parent container. Avoid CSS `<table>` with `position: absolute` virtualized rows; use CSS grid/flex rows with `role="table"`/`role="row"`/`role="cell"` (or top/bottom spacer `<tr>` rows).
- Render `NULL` distinctly in italic muted mono, booleans as subtle semantic pills, and long `VECTOR`/`BYTES` values as truncated previews with an expandable popover.
- Always apply `min-w-0` on parent flex/grid containers and `overflow-x-auto` on the scroll wrapper.

## 4. Next.js Static Export (`output: 'export'`) Compatibility

When packaging as static assets embedded into a binary (e.g., `ergodb studio`):
- Prefer **query-string parameters** (`/explorer?node=42`) or client state instead of unbounded dynamic path segments (`/nodes/[id]`) that 404 on hard refresh without server rewrites.
- Set `images: { unoptimized: true }` in `next.config.ts`.
- Guard `window`, `localStorage`, and `WebSocket` inside `useEffect` or client event handlers so build-time static prerendering never throws `ReferenceError`.

## 5. Required Screen State Matrix

| State | Visual Contract |
| --- | --- |
| `loading` | Dimension-matched shimmer skeleton (`animate-pulse motion-reduce:animate-none`) |
| `empty` | `EmptyStateCard` explaining why it is empty + real next action |
| `offline` / `error` | Clear error code, message, `request_id` (when present), and Retry action |
| `populated` | Real API/WebSocket payload with timestamp of last update |
