"use client";

import { motion } from "motion/react";
import { ERGO_SPRING } from "@/lib/motion";
import { cn } from "@/lib/utils";
import type { ConnectionState } from "@/lib/types";
import { SpotlightTile } from "@/components/reactbits/primitives";

export function StatusBeacon({
  state,
  onClick,
}: {
  state: ConnectionState;
  onClick?: () => void;
}) {
  const tone =
    state === "live"
      ? "bg-emerald-500"
      : state === "connecting"
        ? "bg-amber-500"
        : "bg-rose-500";
  const ring =
    state === "live"
      ? "border-emerald-200 bg-emerald-50 text-emerald-900"
      : state === "connecting"
        ? "border-amber-200 bg-amber-50 text-amber-900"
        : "border-rose-200 bg-rose-50 text-rose-900";
  const label =
    state === "live" ? "Connected" : state === "connecting" ? "Connecting" : "Offline";

  return (
    <button
      type="button"
      role="status"
      aria-live="polite"
      onClick={onClick}
      className={cn(
        "inline-flex items-center gap-2 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-opacity hover:opacity-85",
        ring,
      )}
    >
      <span className="relative flex h-2 w-2" aria-hidden>
        {state === "live" && (
          <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-500/50 motion-reduce:animate-none" />
        )}
        <span className={cn("relative inline-flex h-2 w-2 rounded-full", tone)} />
      </span>
      {label}
    </button>
  );
}

export function StatTile({
  label,
  value,
  unit,
  hint,
  icon,
  tone = "light",
  loading,
}: {
  label: string;
  value: string | number | null;
  unit?: string;
  hint?: string;
  icon?: React.ReactNode;
  tone?: "light" | "ink";
  loading?: boolean;
}) {
  const isInk = tone === "ink";
  return (
    <SpotlightTile tone={tone} className="p-4">
      <div className="flex h-full flex-col justify-between gap-3">
        <div className="flex items-center justify-between gap-2">
          <span
            className={cn(
              "text-[11px] font-medium uppercase tracking-wider",
              isInk ? "text-zinc-400" : "text-zinc-500",
            )}
          >
            {label}
          </span>
          {icon ? (
            <span className={cn("shrink-0", isInk ? "text-zinc-300" : "text-zinc-500")}>
              {icon}
            </span>
          ) : value === null && !loading ? (
            <span className="rounded-full border border-rose-200 bg-rose-50 px-1.5 py-0.5 text-[10px] font-medium text-rose-700">
              Offline
            </span>
          ) : null}
        </div>
        {loading ? (
          <div
            className={cn(
              "h-8 w-24 animate-pulse rounded-lg motion-reduce:animate-none",
              isInk ? "bg-white/10" : "bg-zinc-200/70",
            )}
          />
        ) : (
          <div className="flex items-baseline gap-1.5">
            <span
              className={cn(
                "font-mono text-2xl font-semibold tabular-nums tracking-tight",
                isInk ? "text-white" : "text-zinc-950",
              )}
            >
              {value ?? "—"}
            </span>
            {unit && value !== null && (
              <span
                className={cn(
                  "font-mono text-xs",
                  isInk ? "text-zinc-400" : "text-zinc-500",
                )}
              >
                {unit}
              </span>
            )}
          </div>
        )}
        {hint && (
          <p
            className={cn(
              "truncate text-[11px]",
              isInk ? "text-zinc-400" : "text-zinc-600",
            )}
          >
            {hint}
          </p>
        )}
      </div>
    </SpotlightTile>
  );
}

export function SlidingPillTabs<T extends string>({
  tabs,
  active,
  onChange,
  layoutGroup,
  label = "View switcher",
}: {
  tabs: { id: T; label: string; badge?: number }[];
  active: T;
  onChange: (id: T) => void;
  layoutGroup: string;
  label?: string;
}) {
  const onKeyDown = (e: React.KeyboardEvent, idx: number) => {
    if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
    e.preventDefault();
    const delta = e.key === "ArrowRight" ? 1 : -1;
    onChange(tabs[(idx + delta + tabs.length) % tabs.length].id);
  };

  return (
    <div
      role="tablist"
      aria-label={label}
      className="inline-flex items-center gap-0.5 rounded-xl border border-zinc-200 bg-zinc-100/90 p-0.5"
    >
      {tabs.map((tab, idx) => {
        const isActive = tab.id === active;
        return (
          <button
            key={tab.id}
            role="tab"
            type="button"
            aria-selected={isActive}
            tabIndex={isActive ? 0 : -1}
            onClick={() => onChange(tab.id)}
            onKeyDown={(e) => onKeyDown(e, idx)}
            className={cn(
              "relative rounded-[9px] px-3 py-1.5 text-xs font-medium transition-colors",
              isActive ? "text-white" : "text-zinc-600 hover:text-zinc-950",
            )}
          >
            {isActive && (
              <motion.span
                layoutId={layoutGroup}
                transition={ERGO_SPRING}
                className="absolute inset-0 rounded-[9px] bg-zinc-950 shadow-sm"
              />
            )}
            <span className="relative z-10 inline-flex items-center gap-1.5">
              {tab.label}
              {tab.badge !== undefined && (
                <span
                  className={cn(
                    "font-mono text-[10px] tabular-nums",
                    isActive ? "text-zinc-300" : "text-zinc-500",
                  )}
                >
                  {tab.badge}
                </span>
              )}
            </span>
          </button>
        );
      })}
    </div>
  );
}

export function EmptyStateCard({
  icon,
  title,
  description,
  action,
  className,
}: {
  icon: React.ReactNode;
  title: string;
  description: string;
  action?: React.ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "bg-ergo-grid-light surface-card flex min-h-56 flex-col items-center justify-center gap-3 rounded-2xl p-8 text-center",
        className,
      )}
    >
      <div className="flex h-11 w-11 items-center justify-center rounded-xl border border-zinc-200 bg-white text-zinc-900 shadow-sm">
        {icon}
      </div>
      <div className="space-y-1">
        <h3 className="text-sm font-semibold text-zinc-950">{title}</h3>
        <p className="max-w-md text-xs leading-relaxed text-zinc-600">{description}</p>
      </div>
      {action && <div className="flex flex-wrap items-center justify-center gap-2 pt-1">{action}</div>}
    </div>
  );
}

export function PageHero({
  eyebrow,
  title,
  description,
  actions,
  meta,
}: {
  eyebrow: string;
  title: string;
  description: string;
  actions?: React.ReactNode;
  meta?: React.ReactNode;
}) {
  return (
    <div className="surface-card bg-ergo-grid-light relative overflow-hidden rounded-2xl p-6">
      <div className="relative z-10 flex flex-col gap-4 md:flex-row md:items-end md:justify-between">
        <div className="min-w-0 max-w-2xl space-y-2">
          <div className="inline-flex items-center gap-2 rounded-full border border-zinc-200 bg-white/90 px-2.5 py-0.5 font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-700">
            <span className="h-1.5 w-1.5 rounded-full bg-violet-600" aria-hidden />
            {eyebrow}
          </div>
          <h1 className="text-2xl font-semibold tracking-tight text-zinc-950 md:text-[28px]">
            {title}
          </h1>
          <p className="text-sm leading-relaxed text-zinc-600">{description}</p>
        </div>
        {(actions || meta) && (
          <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}{meta}</div>
        )}
      </div>
    </div>
  );
}
