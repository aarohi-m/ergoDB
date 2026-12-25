"use client";

import { useEffect } from "react";
import { Command } from "cmdk";
import {
  Activity,
  ArrowLeftRight,
  Database,
  GitBranch,
  HardDriveDownload,
  Layers,
  LayoutDashboard,
  Play,
  RefreshCw,
  Settings,
  Sparkles,
  Terminal,
} from "lucide-react";
import type { StudioScreen } from "@/lib/types";
import { KbdHint } from "@/components/ui/primitives";

const NAV_COMMANDS: { id: StudioScreen; label: string; icon: React.ReactNode }[] = [
  { id: "dashboard", label: "Overview Dashboard", icon: <LayoutDashboard className="h-3.5 w-3.5" /> },
  { id: "query", label: "Query Workspace", icon: <Terminal className="h-3.5 w-3.5" /> },
  { id: "explorer", label: "Graph Explorer", icon: <GitBranch className="h-3.5 w-3.5" /> },
  { id: "schema", label: "Schema & Indexes", icon: <Layers className="h-3.5 w-3.5" /> },
  { id: "performance", label: "Performance Monitoring", icon: <Activity className="h-3.5 w-3.5" /> },
  { id: "io", label: "Import & Export", icon: <ArrowLeftRight className="h-3.5 w-3.5" /> },
  { id: "transactions", label: "Transaction Monitoring", icon: <Database className="h-3.5 w-3.5" /> },
  { id: "algorithms", label: "Algorithms Playground", icon: <Sparkles className="h-3.5 w-3.5" /> },
  { id: "backup", label: "Backup & Recovery", icon: <HardDriveDownload className="h-3.5 w-3.5" /> },
  { id: "settings", label: "Security & Settings", icon: <Settings className="h-3.5 w-3.5" /> },
];

export function CommandPalette({
  open,
  onOpenChange,
  onNavigate,
  onRunQuery,
  onReconnect,
}: {
  open: boolean;
  onOpenChange: (next: boolean) => void;
  onNavigate: (screen: StudioScreen) => void;
  onRunQuery: () => void;
  onReconnect: () => void;
}) {
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        onOpenChange(!open);
      } else if (e.key === "Escape" && open) {
        onOpenChange(false);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [open, onOpenChange]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-zinc-950/40 pt-[14vh] backdrop-blur-[2px]"
      onClick={() => onOpenChange(false)}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        className="w-[min(92vw,540px)] overflow-hidden rounded-2xl border border-zinc-200 bg-white shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <Command className="flex flex-col">
          <div className="border-b border-zinc-100 px-3 py-2.5">
            <Command.Input
              autoFocus
              placeholder="Jump to screen or run an action…"
              className="w-full bg-transparent text-sm text-zinc-950 placeholder:text-zinc-400 focus:outline-none"
            />
          </div>
          <Command.List className="max-h-80 overflow-auto p-2">
            <Command.Empty className="py-6 text-center text-xs text-zinc-500">
              No matching commands.
            </Command.Empty>

            <Command.Group
              heading="Navigation"
              className="px-1 pb-2 text-[10px] font-medium uppercase tracking-wider text-zinc-500"
            >
              {NAV_COMMANDS.map((item) => (
                <Command.Item
                  key={item.id}
                  onSelect={() => {
                    onNavigate(item.id);
                    onOpenChange(false);
                  }}
                  className="flex cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-2 text-xs font-medium text-zinc-800 aria-selected:bg-zinc-950 aria-selected:text-white"
                >
                  {item.icon}
                  <span>{item.label}</span>
                </Command.Item>
              ))}
            </Command.Group>

            <Command.Group
              heading="Actions"
              className="border-t border-zinc-100 px-1 pt-2 text-[10px] font-medium uppercase tracking-wider text-zinc-500"
            >
              <Command.Item
                onSelect={() => {
                  onNavigate("query");
                  onRunQuery();
                  onOpenChange(false);
                }}
                className="flex cursor-pointer items-center justify-between rounded-lg px-2.5 py-2 text-xs font-medium text-zinc-800 aria-selected:bg-zinc-950 aria-selected:text-white"
              >
                <span className="flex items-center gap-2.5">
                  <Play className="h-3.5 w-3.5" />
                  Execute active query tab
                </span>
                <KbdHint>Ctrl+Enter</KbdHint>
              </Command.Item>
              <Command.Item
                onSelect={() => {
                  onReconnect();
                  onOpenChange(false);
                }}
                className="flex cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-2 text-xs font-medium text-zinc-800 aria-selected:bg-zinc-950 aria-selected:text-white"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Reconnect to ErgoDB server
              </Command.Item>
            </Command.Group>
          </Command.List>
        </Command>
      </div>
    </div>
  );
}
