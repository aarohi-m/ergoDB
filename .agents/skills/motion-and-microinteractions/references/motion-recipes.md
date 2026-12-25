# Motion Recipes (`motion/react` & CSS)

Copy-ready, GPU-composited motion patterns tuned for crisp developer tooling. Every file using `motion/react` or hooks in Next.js App Router **must** begin with `"use client";`.

## 1. Root `Providers`

```tsx
"use client";

import { MotionConfig } from "motion/react";

export function Providers({ children }: { children: React.ReactNode }) {
  return <MotionConfig reducedMotion="user">{children}</MotionConfig>;
}
```

## 2. Shared Constants (`src/lib/motion.ts`)

```ts
export const ERGO_SPRING = {
  type: "spring" as const,
  stiffness: 420,
  damping: 32,
  mass: 0.7,
};

export const ERGO_EASE = [0.22, 1, 0.36, 1] as const;
```

## 3. `SpotlightCard` (Zero Re-Renders via CSS Variables)

Updates `--spot-x` / `--spot-y` directly on the DOM node so pointer moves never re-render React children:

```tsx
"use client";

import { useRef } from "react";

export function SpotlightCard({
  children,
  className = "",
}: {
  children: React.ReactNode;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);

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
      className={`surface-panel relative overflow-hidden rounded-xl transition-colors hover:border-white/15 ${className}`}
    >
      <div
        aria-hidden
        className="pointer-events-none absolute -inset-px transition-opacity duration-200"
        style={{
          opacity: "var(--spot-o, 0)",
          background:
            "radial-gradient(280px circle at var(--spot-x, 50%) var(--spot-y, 50%), rgba(139, 92, 246, 0.14), transparent 70%)",
        }}
      />
      <div className="relative z-10">{children}</div>
    </div>
  );
}
```

## 4. `SlidingPillTabs` (Accessible `layoutId` Tabs)

Includes `role="tablist"`, `role="tab"`, `aria-selected`, and Left/Right arrow navigation. Avoid `overflow-hidden` on the wrapper so the active glow isn't clipped:

```tsx
"use client";

import { motion } from "motion/react";
import { ERGO_SPRING } from "@/lib/motion";

export function SlidingPillTabs<T extends string>({
  tabs,
  active,
  onChange,
  layoutGroup,
  label = "Tabs",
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
    const next = tabs[(idx + delta + tabs.length) % tabs.length];
    onChange(next.id);
  };

  return (
    <div
      role="tablist"
      aria-label={label}
      className="inline-flex items-center gap-0.5 rounded-lg border border-white/10 bg-zinc-950/70 p-0.5"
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
            className={`relative rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
              isActive ? "text-zinc-50" : "text-zinc-400 hover:text-zinc-200"
            }`}
          >
            {isActive && (
              <motion.span
                layoutId={layoutGroup}
                transition={ERGO_SPRING}
                className="absolute inset-0 rounded-md border border-violet-500/40 bg-violet-500/15 shadow-[0_0_20px_-6px_rgba(139,92,246,0.5)]"
              />
            )}
            <span className="relative z-10 inline-flex items-center gap-1.5">
              {tab.label}
              {tab.badge !== undefined && (
                <span className="font-mono text-[10px] tabular-nums text-zinc-400">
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
```

## 5. `BentoReveal` (Capped Stagger)

```tsx
"use client";

import { motion } from "motion/react";
import { ERGO_EASE } from "@/lib/motion";

export function BentoReveal({
  index,
  children,
  className = "",
}: {
  index: number;
  children: React.ReactNode;
  className?: string;
}) {
  const delay = Math.min(index, 8) * 0.035;
  return (
    <motion.div
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.24, delay, ease: ERGO_EASE }}
      className={className}
    >
      {children}
    </motion.div>
  );
}
```

## 6. `AnimatedCounter` (Real KPI Tween)

```tsx
"use client";

import { useEffect, useState } from "react";
import { animate, useReducedMotion } from "motion/react";

export function AnimatedCounter({
  value,
  decimals = 0,
}: {
  value: number;
  decimals?: number;
}) {
  const reduced = useReducedMotion();
  const [display, setDisplay] = useState(value);

  useEffect(() => {
    if (reduced) {
      setDisplay(value);
      return;
    }
    const controls = animate(display, value, {
      duration: 0.28,
      ease: [0.22, 1, 0.36, 1],
      onUpdate: (latest) => setDisplay(latest),
    });
    return () => controls.stop();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [value, reduced]);

  return (
    <span className="tabular-nums">
      {display.toLocaleString(undefined, {
        minimumFractionDigits: decimals,
        maximumFractionDigits: decimals,
      })}
    </span>
  );
}
```

## 7. `DrawerTransition` & `AnimatePresence` Panel Switch

```tsx
"use client";

import { AnimatePresence, motion } from "motion/react";
import { ERGO_SPRING } from "@/lib/motion";

export function DrawerTransition({
  open,
  children,
}: {
  open: boolean;
  children: React.ReactNode;
}) {
  return (
    <AnimatePresence>
      {open && (
        <motion.aside
          initial={{ opacity: 0, x: 24 }}
          animate={{ opacity: 1, x: 0 }}
          exit={{ opacity: 0, x: 20 }}
          transition={ERGO_SPRING}
          className="surface-hud h-full overflow-auto border-l"
        >
          {children}
        </motion.aside>
      )}
    </AnimatePresence>
  );
}
```

For tab body switches, use `<AnimatePresence mode="wait">` with `initial={{ opacity: 0, y: 6 }}`, `animate={{ opacity: 1, y: 0 }}`, `exit={{ opacity: 0, y: -4 }}`, `transition={{ duration: 0.16, ease: ERGO_EASE }}`, giving each child a stable `key`.

## 8. Performance Guardrails

- Animate `transform`, `opacity`, and `clip-path` only; avoid animating `width`/`height` or `box-shadow` directly on large grids.
- For high-frequency WebSocket telemetry (`> 2 Hz`), skip spring tweens per tick — use direct `tabular-nums` updates and `isAnimationActive={false}` on charts.
- Always pair CSS keyframe utilities (`animate-ping`, `animate-pulse`) with `motion-reduce:animate-none`.
