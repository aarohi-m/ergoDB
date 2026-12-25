---
name: component-heavy-composition
description: Use when building React, Next.js, Tailwind, or shadcn/ui frontends that require dense, modular, interactive components such as IDE workbenches, bento dashboards, command palettes, resizable panes, virtualized tables, or inspector drawers.
---

# Component-Heavy Composition

Compose rich interfaces from small, focused, keyboard-first primitives so complex tools stay snappy, scannable, and maintainable.

## Core Principles

1. **Shell-First Architecture:** Structure developer apps as persistent workbench shells (slim icon rail / collapsible sidebar + central multi-tab stage + contextual right inspector + bottom drawer/status bar) with resizable split panes.
2. **Bento Information Hierarchy:** Vary card spans purposefully (hero live chart `col-span-2`, compact KPI tiles `col-span-1`, status list spanning vertically) rather than uniform 4x4 boxes.
3. **Interactive Controls Over Static Labels:** Turn labels into filter pills, IDs into clickable inspector triggers, headers into sort controls, and global search into a `Cmd+K` / `Ctrl+K` command palette.
4. **Every State Designed:** Every data-driven component implements four explicit states: `loading` (shimmer skeleton matching final geometry to prevent CLS), `empty` (actionable prompt), `disconnected/error` (honest diagnostic + retry), and `populated` (live data).
5. **Honest Data Contract:** Never hardcode fake metrics, mock graph nodes, or fabricated sparklines presented as real backend output. Use `data === null` / empty state honestly when disconnected.

## Primitive Selection Guide

| Need | Preferred Primitive |
| --- | --- |
| Split IDE panes | Resizable panel group with persisted layout |
| Quick navigation / actions | `Cmd+K` command dialog with keyboard hints (`kbd`) |
| Large result sets (>200 rows) | Virtualized sortable table with sticky header & pinned actions |
| Node / record editing | Slide-over or docked inspector drawer with inline validation |
| Secondary controls | Popovers, segmented pills, compact toolbars with tooltips |
| Destructive actions | Inline confirm dialog naming the exact entity & impact |

## Detailed Reference

Load [component-catalog.md](./references/component-catalog.md) for reusable React/TypeScript composition blueprints (`StatTile`, `StatusBeacon`, `SplitWorkbench`, `FilterPillBar`, `CommandPaletteShell`, `EmptyStateCard`, and `KbdHint`) and shadcn/ui integration guidelines.

## Common Mistakes

- **Monolithic 800-line page components:** Split data fetching, layout shells, interactive widgets, and empty states into focused sub-components.
- **Layout shift on async loads:** Always size skeletons to match the final card/row height.
- **Mouse-only workflows:** Wire `Cmd/Ctrl+K`, `Cmd/Ctrl+Enter` execute, `Escape` close, and `Arrow`/`Enter` list navigation from the start.
- **Placeholder numbers left in UI:** Replace any placeholder with explicit disconnected/empty UI until wired to real endpoints.
