# Tokens, Surfaces, and Atmospheric Layering

Production CSS custom properties, Tailwind v4 `@theme` tokens, and shadcn/ui semantic mappings for dark-first, high-contrast developer workspaces (default tuned to ErgoStudio's near-black `#09090B` + electric purple `#8B5CF6` identity).

## 1. Design Tokens & shadcn/ui Mapping (`globals.css`)

```css
@import "tailwindcss";

:root {
  --bg-canvas: #09090b;
  --bg-surface: #0f0f12;
  --bg-elevated: #18181b;
  --bg-overlay: rgba(15, 15, 18, 0.86);

  --border-subtle: rgba(255, 255, 255, 0.08);
  --border-default: rgba(255, 255, 255, 0.12);
  --border-strong: rgba(255, 255, 255, 0.2);

  --text-primary: #f4f4f5;   /* 18.1:1 on #09090b */
  --text-secondary: #a1a1aa; /* ~7.4:1 on #0f0f12 */
  --text-muted: #8b8b96;     /* >= 5.1:1 on #0f0f12 (passes WCAG AA) */

  --accent: #8b5cf6;         /* Decorative borders, chart strokes, graph focus */
  --accent-solid: #7c3aed;   /* Solid button fill: >= 5.3:1 with #ffffff text */
  --accent-bright: #a855f7;
  --accent-soft: rgba(139, 92, 246, 0.14);
  --accent-border: rgba(139, 92, 246, 0.42);
  --accent-glow: 0 0 28px -6px rgba(139, 92, 246, 0.45);

  --status-ok: #10b981;
  --status-warn: #f59e0b;
  --status-err: #f43f5e;
  --status-info: #06b6d4;

  /* shadcn/ui semantic tokens */
  --background: var(--bg-canvas);
  --foreground: var(--text-primary);
  --card: var(--bg-surface);
  --card-foreground: var(--text-primary);
  --popover: var(--bg-elevated);
  --popover-foreground: var(--text-primary);
  --primary: var(--accent-solid);
  --primary-foreground: #ffffff;
  --secondary: var(--bg-elevated);
  --secondary-foreground: var(--text-primary);
  --muted: var(--bg-elevated);
  --muted-foreground: var(--text-muted);
  --border: var(--border-subtle);
  --input: var(--border-default);
  --ring: var(--accent);
}

@theme inline {
  --color-canvas: var(--bg-canvas);
  --color-surface: var(--bg-surface);
  --color-elevated: var(--bg-elevated);
  --color-accent: var(--accent);
  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-border: var(--border);
  --font-sans: var(--font-geist-sans), ui-sans-serif, system-ui, sans-serif;
  --font-mono: var(--font-geist-mono), ui-monospace, SFMono-Regular, monospace;
}

body {
  background-color: var(--bg-canvas);
  color: var(--text-primary);
}

:focus-visible {
  outline: 2px solid rgba(139, 92, 246, 0.78);
  outline-offset: 2px;
}

@media (prefers-reduced-motion: reduce) {
  *,
  *::before,
  *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 0.01ms !important;
    scroll-behavior: auto !important;
  }
}
```

## 2. Subtle Atmospheric Grid Backdrop

Use behind hero headers, empty states, or the graph stage — masked radially so edges fade cleanly into `#09090B`:

```css
.bg-ergo-grid {
  background-image:
    radial-gradient(ellipse 65% 45% at 50% -10%, rgba(139, 92, 246, 0.16), transparent),
    linear-gradient(to right, rgba(255, 255, 255, 0.035) 1px, transparent 1px),
    linear-gradient(to bottom, rgba(255, 255, 255, 0.035) 1px, transparent 1px);
  background-size: 100% 100%, 32px 32px, 32px 32px;
}

.mask-fade-edges {
  mask-image: radial-gradient(ellipse 80% 70% at 50% 40%, #000 50%, transparent 100%);
}
```

## 3. Glass HUD & Hairline Surface Utilities

```css
.surface-panel {
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.04);
}

.surface-hud {
  background: var(--bg-overlay);
  backdrop-filter: blur(12px) saturate(140%);
  border: 1px solid var(--border-default);
  box-shadow: 0 12px 32px -12px rgba(0, 0, 0, 0.72), inset 0 1px 0 rgba(255, 255, 255, 0.06);
}

.accent-ring {
  border-color: var(--accent-border);
  box-shadow: var(--accent-glow);
}
```

## 4. Typography & Optical Density Scale

| Element | Classes |
| --- | --- |
| Page title | `text-xl font-semibold tracking-tight text-zinc-100` |
| Section label | `text-[11px] font-medium uppercase tracking-wider text-zinc-400` |
| Primary KPI | `font-mono text-2xl font-semibold tabular-nums tracking-tight text-zinc-50` |
| Table / query cell | `font-mono text-xs tabular-nums text-zinc-200` |
| Primary button | `bg-violet-600 text-white hover:bg-violet-500` (`>= 5.3:1` contrast) |
| Keyboard shortcut hint | `rounded border border-white/10 bg-white/5 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300` |

## 5. Verified Contrast Ratios (WCAG AA Normal Text = 4.5:1)

- `#F4F4F5` on `#09090B`: **18.1:1**
- `#A1A1AA` on `#0F0F12`: **~7.4:1**
- `#8B8B96` on `#0F0F12`: **>= 5.1:1** (safe for 11px labels and metadata)
- `#FFFFFF` on `#7C3AED` (`--accent-solid`): **~5.3:1** (avoid `#F4F4F5` on `#8B5CF6` at `3.85:1`)
- `#71717A` on `#09090B` / `#0F0F12` is **4.12:1 / 3.96:1** — reserve for decorative icons/borders/non-text only.
