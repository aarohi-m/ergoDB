"use client";

import {
  Activity,
  ArrowUpRight,
  Database,
  GitBranch,
  HardDrive,
  Layers,
  Play,
  RefreshCw,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import type { ConnectionState, MetricsTick, SavedQuery, ServerStats, StudioScreen } from "@/lib/types";
import {
  BentoReveal,
  ShinyButton,
  SplitHeadline,
  SpotlightTile,
} from "@/components/reactbits/primitives";
import { Badge, Button, KbdHint } from "@/components/ui/primitives";
import { StatTile, StatusBeacon } from "@/components/ui/composites";
import { TelemetryAreaChart } from "@/components/charts/telemetry-chart";
import { formatBytes, formatMs, formatNumber } from "@/lib/utils";

export function DashboardScreen({
  connection,
  serverUrl,
  stats,
  metrics,
  templates,
  onNavigate,
  onLoadTemplate,
  onReconnect,
}: {
  connection: ConnectionState;
  serverUrl: string;
  stats: ServerStats | null;
  metrics: MetricsTick[];
  templates: SavedQuery[];
  onNavigate: (s: StudioScreen) => void;
  onLoadTemplate: (q: SavedQuery) => void;
  onReconnect: () => void;
}) {
  const hitRate = stats?.buffer_pool
    ? stats.buffer_pool.hits + stats.buffer_pool.misses > 0
      ? `${((stats.buffer_pool.hits / (stats.buffer_pool.hits + stats.buffer_pool.misses)) * 100).toFixed(1)}%`
      : "0.0%"
    : null;

  return (
    <div className="space-y-5">
      {/* Editorial Bento Hero Grid */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <BentoReveal index={0} className="lg:col-span-8">
          <SpotlightTile tone="ink" className="bg-ergo-grid-ink flex h-full min-h-[260px] flex-col justify-between p-7">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <Badge tone="onInk" className="font-mono text-[10px] uppercase tracking-wider">
                  <span className="h-1.5 w-1.5 rounded-full bg-violet-400" aria-hidden />
                  ErgoStudio v0.1
                </Badge>
                <span className="font-mono text-[11px] text-zinc-400">{serverUrl}</span>
              </div>
              <StatusBeacon state={connection} onClick={onReconnect} />
            </div>

            <div className="my-6 max-w-xl space-y-3">
              <SplitHeadline
                text="Graph intelligence, engineered cleanly."
                className="text-3xl font-semibold tracking-[-0.03em] text-white md:text-[38px] md:leading-[1.08]"
              />
              <p className="text-sm leading-relaxed text-zinc-300">
                Inspect live storage telemetry, author ErgoQL queries with instant span diagnostics,
                and traverse native property graphs on a high-contrast workbench.
              </p>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-2">
                <Button variant="onInk" size="lg" onClick={() => onNavigate("query")}>
                  <Terminal className="h-3.5 w-3.5" />
                  Open Query Studio
                </Button>
                <Button variant="onInkGhost" size="lg" onClick={() => onNavigate("explorer")}>
                  <GitBranch className="h-3.5 w-3.5" />
                  Graph Explorer
                </Button>
                <Button variant="onInkGhost" size="lg" onClick={onReconnect}>
                  <RefreshCw className="h-3.5 w-3.5" />
                  Probe Server
                </Button>
              </div>
              <div className="hidden items-center gap-1.5 text-[11px] text-zinc-400 sm:flex">
                Command Palette <KbdHint>Ctrl+K</KbdHint>
              </div>
            </div>
          </SpotlightTile>
        </BentoReveal>

        {/* Right stacked quick KPIs */}
        <div className="grid grid-cols-2 gap-4 lg:col-span-4 lg:grid-cols-1">
          <BentoReveal index={1}>
            <StatTile
              label="Total Nodes"
              value={stats ? formatNumber(stats.node_count) : null}
              icon={<Database className="h-4 w-4" />}
              hint={stats ? `${formatNumber(stats.label_count ?? 0)} interned labels` : "Connect server for live count"}
            />
          </BentoReveal>
          <BentoReveal index={2}>
            <StatTile
              label="Total Relationships"
              value={stats ? formatNumber(stats.edge_count) : null}
              icon={<GitBranch className="h-4 w-4 text-violet-700" />}
              hint={stats ? `${formatNumber(stats.rel_type_count ?? 0)} relationship types` : "Index-free doubly-linked chains"}
            />
          </BentoReveal>
        </div>
      </div>

      {/* Secondary Bento KPI Row */}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <BentoReveal index={3}>
          <StatTile
            label="Buffer Hit Rate"
            value={hitRate}
            icon={<Layers className="h-4 w-4 text-sky-600" />}
            hint={
              stats?.buffer_pool
                ? `${formatNumber(stats.buffer_pool.resident_pages)} / ${formatNumber(stats.buffer_pool.capacity_pages)} pages`
                : "Clock eviction pool"
            }
          />
        </BentoReveal>
        <BentoReveal index={4}>
          <StatTile
            label="Median Latency"
            value={stats?.latency_p50_ms !== undefined ? formatMs(stats.latency_p50_ms) : null}
            icon={<Activity className="h-4 w-4 text-emerald-600" />}
            hint={stats?.latency_p95_ms !== undefined ? `p95: ${formatMs(stats.latency_p95_ms)}` : "Measured server-side only"}
          />
        </BentoReveal>
        <BentoReveal index={5}>
          <StatTile
            label="Storage Footprint"
            value={stats?.disk_bytes !== undefined ? formatBytes(stats.disk_bytes) : null}
            icon={<HardDrive className="h-4 w-4 text-amber-600" />}
            hint="nodes + edges + properties + WAL"
          />
        </BentoReveal>
        <BentoReveal index={6}>
          <StatTile
            label="Active Transactions"
            value={stats?.transactions ? formatNumber(stats.transactions.active_txns) : null}
            icon={<ShieldCheck className="h-4 w-4 text-violet-700" />}
            hint={
              stats?.transactions
                ? `LSN ${formatNumber(stats.transactions.last_lsn)} · ${stats.transactions.wal_segments} segments`
                : "Snapshot Isolation + FCW"
            }
          />
        </BentoReveal>
      </div>

      {/* Live Telemetry Charts */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <BentoReveal index={7}>
          <TelemetryAreaChart
            title="Query Throughput"
            subtitle="Live queries per second from `/api/v1/ws/metrics`"
            data={metrics as unknown as { ts: string; [k: string]: string | number }[]}
            dataKey="qps"
            stroke="#0a0a0b"
            unit="qps"
          />
        </BentoReveal>
        <BentoReveal index={8}>
          <TelemetryAreaChart
            title="Tail Latency (p95)"
            subtitle="Server-measured execution latency in milliseconds"
            data={metrics as unknown as { ts: string; [k: string]: string | number }[]}
            dataKey="latency_p95_ms"
            stroke="#6d28d9"
            unit="ms"
          />
        </BentoReveal>
      </div>

      {/* Starter ErgoQL Templates (Pinterest-style crisp modular tiling) */}
      <div className="space-y-3">
        <div className="flex flex-wrap items-end justify-between gap-2">
          <div>
            <p className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              Quick Launch
            </p>
            <h2 className="text-base font-semibold tracking-tight text-zinc-950">
              Starter ErgoQL Queries
            </h2>
          </div>
          <ShinyButton onClick={() => onNavigate("query")}>
            New Query Tab <ArrowUpRight className="h-3.5 w-3.5" />
          </ShinyButton>
        </div>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
          {templates.slice(0, 6).map((tpl) => (
            <button
              key={tpl.id}
              type="button"
              onClick={() => onLoadTemplate(tpl)}
              className="surface-card group flex min-w-0 flex-col gap-3 rounded-2xl p-4 text-left transition-all hover:-translate-y-0.5 hover:border-zinc-300"
            >
              <div className="flex items-center justify-between gap-2">
                <Badge tone="neutral">{tpl.category}</Badge>
                <span className="inline-flex h-6 w-6 items-center justify-center rounded-full bg-zinc-100 text-zinc-600 transition-colors group-hover:bg-zinc-950 group-hover:text-white">
                  <Play className="h-3 w-3" />
                </span>
              </div>
              <div className="text-sm font-semibold text-zinc-950">{tpl.title}</div>
              <pre className="w-full overflow-hidden rounded-xl border border-zinc-100 bg-zinc-50 p-2.5 font-mono text-[11px] leading-relaxed text-zinc-700">
                <code className="line-clamp-3 whitespace-pre-wrap">{tpl.query}</code>
              </pre>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
