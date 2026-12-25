---
name: ui-visual-craft
description: Use when building or styling web pages, dashboards, landing views, or developer tools that need a modern, high-contrast, dark-first visual aesthetic with layered depth, crisp typography, and restrained neon accents.
---

# UI Visual Craft

Create interfaces that feel intentionally engineered — crisp, atmospheric, and high-contrast — rather than generic rounded-card templates.

## Core Principles

1. **Layered Surface Elevation:** Build depth with subtle luminance steps and `1px` translucent borders (`rgba(255,255,255,0.06)`–`0.12`), never heavy drop shadows on dark backgrounds.
2. **One Sharp Accent:** Commit to a primary accent (e.g. electric purple `#8B5CF6` / `#A855F7` for ErgoStudio) for active states, focus rings, key data series, and primary CTAs. Reserve semantic colors (`emerald`, `amber`, `rose`, `cyan`) strictly for real statuses.
3. **Typography Contrast:** Pair a geometric sans (`Geist` / `Inter`) with a crisp monospace (`Geist Mono` / `JetBrains Mono`) using `tabular-nums` for every metric, timestamp, ID, and latency column. Keep display headlines tight (`-0.025em`) and metadata micro-labels tracked uppercase (`11px`, `tracking-wider`).
4. **Atmospheric Texture, Zero Clutter:** Use subtle radial spotlight glows, fine hairline dot/line grids masked at the edges, and frosted floating HUDs (`backdrop-blur-md`) to create visual punch without lowering text contrast.
5. **Contrast Floor:** Keep body text and primary button labels `>= 4.5:1` (`#A1A1AA` on `#09090B`/`#0F0F12` passes AA; `#71717A` is `4.1:1` and fails AA for normal/11px text). On purple primary CTAs, use `#6D28D9`–`#7C3AED` fill with `#FFFFFF` text (or soft `#8B5CF6/15` fill with `#DDD6FE` text) instead of `#F4F4F5` on `#8B5CF6` (`3.85:1`).

## Quick Reference

| Layer | Role | Target Spec |
| --- | --- | --- |
| Canvas | App shell / backdrop | `#09090B` + subtle top radial glow |
| Surface | Panels, sidebars, cards | `#0F0F12` with `1px` `rgba(255,255,255,0.08)` border |
| Elevated | Active tabs, popovers, inputs | `#18181B` with `#3F3F46` hover border |
| Accent Glow | Primary actions & active nodes | `#8B5CF6` + soft `0 0 24px -6px` ring |
| Typography | UI + Data | `Geist` + `Geist Mono` (`tabular-nums`) |

## Detailed Reference

Load [tokens-and-surfaces.md](./references/tokens-and-surfaces.md) when setting up CSS custom properties, Tailwind v4 `@theme` tokens, radial grid backdrops, spotlight hover cards, or glassmorphic floating overlays.

## Common Mistakes

- **Rainbow gradients everywhere:** Dilutes hierarchy and looks dated. Keep glow tied to the active focus, primary CTA, or live telemetry pulse.
- **Thick opaque borders + flat black:** Looks like a wireframe. Use alpha hairlines (`border-white/8`) plus 2–3 surface steps.
- **Proportional fonts in tables/KPIs:** Causes jitter on live updates. Always apply `font-mono tabular-nums`.
- **Unreadable muted text:** Verify contrast on every status badge, table header, and timestamp.
