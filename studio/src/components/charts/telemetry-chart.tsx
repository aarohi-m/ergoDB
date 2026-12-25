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
import { Activity } from "lucide-react";
import { formatCompact } from "@/lib/utils";

export function TelemetryAreaChart({
  title,
  subtitle,
  data,
  dataKey,
  stroke = "#6d28d9",
  unit = "",
  height = 210,
}: {
  title: string;
  subtitle?: string;
  data: { ts: string; [k: string]: string | number }[];
  dataKey: string;
  stroke?: string;
  unit?: string;
  height?: number;
}) {
  const gradId = useId().replace(/:/g, "");

  return (
    <div className="surface-card flex min-w-0 flex-col gap-3 rounded-2xl p-4">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="text-xs font-semibold text-zinc-950">{title}</h3>
          {subtitle && <p className="text-[11px] text-zinc-500">{subtitle}</p>}
        </div>
        <span className="font-mono text-[11px] tabular-nums text-zinc-500">
          {data.length > 0 ? `${data[data.length - 1][dataKey]}${unit ? ` ${unit}` : ""}` : "—"}
        </span>
      </div>

      {data.length === 0 ? (
        <div
          style={{ height }}
          className="bg-ergo-grid-light flex flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-zinc-200 text-center"
        >
          <Activity className="h-4 w-4 text-zinc-400" />
          <p className="text-xs font-medium text-zinc-700">Awaiting live telemetry stream</p>
          <p className="max-w-xs text-[11px] text-zinc-500">
            Connect to a running ErgoDB server to stream real metrics from `/api/v1/ws/metrics`.
          </p>
        </div>
      ) : (
        <div className="min-w-0 w-full" style={{ height }}>
          <ResponsiveContainer width="100%" height="100%" minWidth={0}>
            <AreaChart data={data} margin={{ top: 6, right: 8, bottom: 0, left: 0 }}>
              <defs>
                <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stopColor={stroke} stopOpacity={0.22} />
                  <stop offset="100%" stopColor={stroke} stopOpacity={0.0} />
                </linearGradient>
              </defs>
              <CartesianGrid vertical={false} stroke="rgba(10,10,11,0.06)" strokeDasharray="3 3" />
              <XAxis
                dataKey="ts"
                tick={{ fill: "#52525b", fontSize: 10 }}
                axisLine={false}
                tickLine={false}
              />
              <YAxis
                width={46}
                tickFormatter={formatCompact}
                tick={{ fill: "#52525b", fontSize: 10 }}
                axisLine={false}
                tickLine={false}
              />
              <Tooltip
                content={({ active, payload, label }) =>
                  active && payload?.length ? (
                    <div className="surface-hud rounded-lg px-3 py-2 font-mono text-[11px] tabular-nums">
                      <div className="text-zinc-500">{label}</div>
                      <div className="font-semibold text-zinc-950">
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
                stroke={stroke}
                strokeWidth={2}
                fill={`url(#${gradId})`}
                isAnimationActive={false}
              />
            </AreaChart>
          </ResponsiveContainer>
        </div>
      )}
    </div>
  );
}
