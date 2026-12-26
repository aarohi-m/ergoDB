"use client";

import { Fragment, useRef } from "react";
import { motion } from "motion/react";
import { ERGO_EASE } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * React Bits–inspired pointer-tracked spotlight tile.
 * Updates CSS custom properties directly on the DOM node (zero React re-renders).
 */
export function SpotlightTile({
  children,
  className,
  tone = "light",
}: {
  children: React.ReactNode;
  className?: string;
  tone?: "light" | "ink";
}) {
  const ref = useRef<HTMLDivElement>(null);

  const glow =
    tone === "ink"
      ? "rgba(167, 139, 250, 0.22)"
      : "rgba(109, 40, 217, 0.08)";

  return (
    <div
      ref={ref}
      onPointerMove={(e) => {
        const el = ref.current;
        if (!el) return;
        const rect = el.getBoundingClientRect();
        el.style.setProperty("--spot-x", `${e.clientX - rect.left}px`);
        el.style.setProperty("--spot-y", `${e.clientY - rect.top}px`);
        el.style.setProperty("--spot-o", "1");
      }}
      onPointerLeave={() => {
        ref.current?.style.setProperty("--spot-o", "0");
      }}
      className={cn(
        "relative overflow-hidden rounded-2xl transition-colors duration-200",
        tone === "ink"
          ? "surface-ink hover:border-white/20"
          : "surface-card hover:border-zinc-300",
        className,
      )}
    >
      <div
        aria-hidden
        className="pointer-events-none absolute -inset-px transition-opacity duration-300"
        style={{
          opacity: "var(--spot-o, 0)",
          background: `radial-gradient(320px circle at var(--spot-x, 50%) var(--spot-y, 50%), ${glow}, transparent 70%)`,
        }}
      />
      <div className="relative z-10 h-full">{children}</div>
    </div>
  );
}

/**
 * React Bits–inspired editorial headline entrance.
 * GPU-composited opacity + translateY only (safe under prefers-reduced-motion).
 */
export function SplitHeadline({
  text,
  className,
}: {
  text: string;
  className?: string;
}) {
  const words = text.split(" ");
  return (
    <h1 className={className}>
      {words.map((word, idx) => (
        <Fragment key={`${word}-${idx}`}>
          {idx > 0 ? " " : null}
          <motion.span
            initial={{ opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{
              duration: 0.36,
              delay: Math.min(idx, 7) * 0.045,
              ease: ERGO_EASE,
            }}
            className="inline-block"
          >
            {word}
          </motion.span>
        </Fragment>
      ))}
    </h1>
  );
}

/**
 * React Bits–inspired subtle animated accent strip along the top edge of hero tiles.
 */
export function BorderBeam({ className }: { className?: string }) {
  return (
    <div
      aria-hidden
      className={cn(
        "animate-ergo-beam pointer-events-none absolute inset-x-0 top-0 h-[2px]",
        "bg-gradient-to-r from-transparent via-violet-500 to-transparent opacity-80",
        className,
      )}
    />
  );
}

/**
 * React Bits–inspired primary tactile button with soft sheen sweep on hover.
 */
export function ShinyButton({
  children,
  className,
  onClick,
  type = "button",
  disabled,
}: {
  children: React.ReactNode;
  className?: string;
  onClick?: () => void;
  type?: "button" | "submit" | "reset";
  disabled?: boolean;
}) {
  return (
    <motion.button
      type={type}
      disabled={disabled}
      whileTap={disabled ? undefined : { scale: 0.97 }}
      transition={{ duration: 0.1 }}
      onClick={onClick}
      className={cn(
        "group relative inline-flex items-center justify-center gap-2 overflow-hidden rounded-xl bg-zinc-950 px-4 py-2 text-xs font-medium text-white shadow-sm transition-colors hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-50",
        className,
      )}
    >
      <span
        aria-hidden
        className="pointer-events-none absolute inset-0 -translate-x-full bg-gradient-to-r from-transparent via-white/15 to-transparent transition-transform duration-700 group-hover:translate-x-full"
      />
      <span className="relative z-10 inline-flex items-center gap-2">{children}</span>
    </motion.button>
  );
}

/**
 * Capped staggered bento tile entrance wrapper.
 */
export function BentoReveal({
  index,
  children,
  className,
}: {
  index: number;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <motion.div
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{
        duration: 0.28,
        delay: Math.min(index, 8) * 0.035,
        ease: ERGO_EASE,
      }}
      className={cn("min-w-0", className)}
    >
      {children}
    </motion.div>
  );
}

/**
 * Subtle continuous marquee strip showcasing real engine capabilities or status hints.
 */
export function CapabilityTicker({ items }: { items: string[] }) {
  const repeated = [...items, ...items];
  return (
    <div className="overflow-hidden border-y border-zinc-950/[0.06] bg-white/70 py-2">
      <div className="animate-ergo-marquee flex w-max items-center gap-8 whitespace-nowrap">
        {repeated.map((item, i) => (
          <span
            key={`${item}-${i}`}
            className="inline-flex items-center gap-2 font-mono text-[11px] font-medium uppercase tracking-wider text-zinc-500"
          >
            <span className="h-1 w-1 rounded-full bg-violet-600" aria-hidden />
            {item}
          </span>
        ))}
      </div>
    </div>
  );
}
