---
name: motion-and-microinteractions
description: Use when adding animations, transitions, hover feedback, staggered reveals, animated tabs, drawers, counters, or tactile micro-interactions in React/Next.js using Motion (Framer Motion) or modern CSS.
---

# Motion and Micro-Interactions

Give the UI a crisp, engineered, responsive feel — fast entrances, tactile springs, zero floaty bloat, and locked 60fps.

## Core Principles

1. **GPU-Composited Only:** Animate strictly `transform`, `opacity`, and `clip-path`. Never animate `width`, `height`, `top`, `left`, or heavy `filter: blur()` across large lists.
2. **Tight Timing Budget:** Micro-interactions (`hover`, `press`, `toggle`): `120–180ms`. Panels/drawers/tabs: `200–280ms`. Bento entrance stagger: `30–45ms` per item, capped so the whole view settles within `450ms`.
3. **Spring Physics for State, Easing for Opacity:** Use damped springs (`stiffness: 420, damping: 32, mass: 0.7`) for `layoutId` active pills, drawers, and modals; use crisp cubic-bezier `[0.22, 1, 0.36, 1]` for fades and slides.
4. **Meaningful Motion:** Every animation clarifies spatial continuity (which tab is active, where the inspector slid from, which node just matched, whether live telemetry updated).
5. **Reduced Motion Always:** Wrap the app root in `<MotionConfig reducedMotion="user">` and guard CSS transitions with `@media (prefers-reduced-motion: reduce)`.

## Quick Reference

| Interaction | Pattern | Duration / Spring |
| --- | --- | --- |
| Active tab / pill | `motion.div layoutId="..."` | Spring `420 / 32` |
| Panel / tab swap | `AnimatePresence mode="wait"` | `160–220ms` y-shift `6px` + fade |
| Card hover | Pointer spotlight + `border-color` shift | `150ms` ease-out |
| Live button press | `whileTap={{ scale: 0.97 }}` | `100ms` |
| Live status dot | Subtle CSS `ping`/pulse ring | `2s` infinite ease-out |
| Streaming KPI update | `AnimatedCounter` tabular tween | `280ms` |

## Detailed Reference

Load [motion-recipes.md](./references/motion-recipes.md) for copy-ready Motion (`motion/react`) recipes: `SpotlightCard`, `SlidingPillTabs`, `BentoStagger`, `AnimatedCounter`, `DrawerTransition`, and performance guardrails.

## Common Mistakes

- **Bouncy cartoon springs:** High overshoot undermines precision tools. Keep `damping >= 28` for crisp stops.
- **Unbounded stagger:** 40 cards × 80ms = 3.2s delay. Cap stagger indices (`Math.min(i, 8)`).
- **Animating entire large tables/canvases:** Animate the container shell, not 500 individual rows.
- **Missing `reducedMotion`:** Always respect OS accessibility preferences.
