"use client";

import { Activity, Cpu, Layers, Pause, Play } from "lucide-react";
import type { ConnectionState, MetricsTick, ServerStats } from "@/lib/types";
import { PageHero, StatTile, StatusBeacon } from "@/components/ui/composites";
import { TelemetryAreaChart } from "@/components/charts/telemetry-chart";
import { Button } from "@/components/ui/primitives";
import { formatBytes, formatMs, formatNumber } from "@/lib/utils";

export function PerformanceScreen({
  connection,
  stats,
  metrics,
  paused,
  onTogglePause,
}: {
  connection: ConnectionState;
  stats: ServerStats | null;
  metrics: MetricsTick[];
  paused: boolean;
  onTogglePause: () => void;
}) {
  const rows = metrics as unknown as { ts: string; [k: string]: string | number }[];
  const hitRate = stats?.buffer_pool
    ? stats.buffer_pool.hits + stats.buffer_pool.misses > 0
      ? `${((stats.buffer_pool.hits / (stats.buffer_pool.hits + stats.buffer_pool.misses)) * 100).toFixed(1)}%`
      : "0.0%"
    : null;

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Live Telemetry"
        title="Performance Monitoring"
        description="Real-time WebSocket stream of query throughput, latency percentiles, buffer pool efficiency, and memory footprint."
        actions={
          <>
            <StatusBeacon state={connection} />
            <Button variant="outline" onClick={onTogglePause}>
              {paused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
              {paused ? "Resume Stream" : "Pause Stream"}
            </Button>
          </>
        }
      />

      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <StatTile
          label="p50 Latency"
          value={stats?.latency_p50_ms !== undefined ? formatMs(stats.latency_p50_ms) : null}
          icon={<Activity className="h-4 w-4 text-emerald-600" />}
        />
        <StatTile
          label="p99 Latency"
          value={stats?.latency_p99_ms !== undefined ? formatMs(stats.latency_p99_ms) : null}
          icon={<Activity className="h-4 w-4 text-amber-600" />}
        />
        <StatTile
          label="Buffer Hit Rate"
          value={hitRate}
          icon={<Layers className="h-4 w-4 text-sky-600" />}
          hint={
            stats?.buffer_pool
              ? `${formatNumber(stats.buffer_pool.evictions)} evictions · ${formatNumber(stats.buffer_pool.flushes)} flushes`
              : undefined
          }
        />
        <StatTile
          label="Memory Usage"
          value={stats?.memory_bytes !== undefined ? formatBytes(stats.memory_bytes) : null}
          icon={<Cpu className="h-4 w-4 text-violet-700" />}
        />
      </div>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <TelemetryAreaChart title="Queries / sec" data={rows} dataKey="qps" stroke="#0a0a0b" unit="qps" />
        <TelemetryAreaChart
          title="Latency (p95)"
          data={rows}
          dataKey="latency_p95_ms"
          stroke="#6d28d9"
          unit="ms"
        />
        <TelemetryAreaChart
          title="Buffer Pool Hit Rate"
          data={rows}
          dataKey="buffer_hit_rate"
          stroke="#0284c7"
          unit="%"
        />
        <TelemetryAreaChart
          title="Engine Memory"
          data={rows}
          dataKey="memory_mb"
          stroke="#059669"
          unit="MB"
        />
      </div>
    </div>
  );
}
