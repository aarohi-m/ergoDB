"use client";

import { useState } from "react";
import { RefreshCw, Shield } from "lucide-react";
import type { ConnectionState } from "@/lib/types";
import { PageHero, StatusBeacon } from "@/components/ui/composites";
import { Badge, Button, Card, Input, KbdHint } from "@/components/ui/primitives";

export function SettingsScreen({
  serverUrl,
  connection,
  queryTimeoutMs,
  maxRenderNodes,
  onSaveConnection,
  onSaveLimits,
  onReconnect,
}: {
  serverUrl: string;
  connection: ConnectionState;
  queryTimeoutMs: number;
  maxRenderNodes: number;
  onSaveConnection: (url: string, token: string | null) => void;
  onSaveLimits: (timeoutMs: number, maxNodes: number) => void;
  onReconnect: () => void;
}) {
  const [urlInput, setUrlInput] = useState(serverUrl);
  const [tokenInput, setTokenInput] = useState("");
  const [timeoutInput, setTimeoutInput] = useState(String(queryTimeoutMs));
  const [maxNodesInput, setMaxNodesInput] = useState(String(maxRenderNodes));
  const [savedNotice, setSavedNotice] = useState<string | null>(null);

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Access & Preferences"
        title="Security & Settings"
        description="Configure server endpoint, optional bearer session token, client query timeouts, and WebGL graph rendering guardrails."
        actions={<StatusBeacon state={connection} onClick={onReconnect} />}
      />

      {savedNotice && (
        <div className="rounded-xl border border-emerald-200 bg-emerald-50 px-3.5 py-2 text-xs text-emerald-900">
          {savedNotice}
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card className="space-y-4">
          <div className="flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-950">Server Connection</h2>
            <Badge tone="neutral">Loopback default</Badge>
          </div>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">ErgoDB Base URL</label>
            <Input
              value={urlInput}
              onChange={(e) => setUrlInput(e.target.value)}
              placeholder="http://127.0.0.1:7474"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">
              Session Bearer Token (in-memory only, never persisted)
            </label>
            <Input
              type="password"
              value={tokenInput}
              onChange={(e) => setTokenInput(e.target.value)}
              placeholder="Optional for remote authenticated servers"
            />
          </div>
          <div className="flex items-center gap-2">
            <Button
              onClick={() => {
                onSaveConnection(urlInput, tokenInput.trim() || null);
                setSavedNotice("Updated connection target and probing health endpoint.");
              }}
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Save & Reconnect
            </Button>
          </div>
        </Card>

        <Card className="space-y-4">
          <h2 className="text-sm font-semibold text-zinc-950">Client Guardrails</h2>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">Query Timeout (ms)</label>
            <Input
              type="number"
              min={1000}
              value={timeoutInput}
              onChange={(e) => setTimeoutInput(e.target.value)}
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">
              Max Rendered Graph Nodes (WebGL cap)
            </label>
            <Input
              type="number"
              min={50}
              max={10000}
              value={maxNodesInput}
              onChange={(e) => setMaxNodesInput(e.target.value)}
            />
          </div>
          <Button
            variant="outline"
            onClick={() => {
              const t = Math.max(1000, Number(timeoutInput) || 30_000);
              const m = Math.max(50, Math.min(10_000, Number(maxNodesInput) || 1000));
              onSaveLimits(t, m);
              setSavedNotice("Saved client timeout and render cap preferences.");
            }}
          >
            Save Preferences
          </Button>
        </Card>

        <Card className="space-y-3">
          <div className="flex items-center gap-2">
            <Shield className="h-4 w-4 text-violet-700" />
            <h2 className="text-sm font-semibold text-zinc-950">RBAC Role Matrix (Server-Enforced)</h2>
          </div>
          <div className="space-y-2 text-xs text-zinc-700">
            <div className="flex items-center justify-between rounded-lg bg-zinc-50 px-3 py-2">
              <Badge tone="sky">ReadOnly</Badge>
              <span>Read queries, EXPLAIN/PROFILE, schema & stats</span>
            </div>
            <div className="flex items-center justify-between rounded-lg bg-zinc-50 px-3 py-2">
              <Badge tone="emerald">Writer</Badge>
              <span>ReadOnly + mutations, transactions & imports</span>
            </div>
            <div className="flex items-center justify-between rounded-lg bg-zinc-50 px-3 py-2">
              <Badge tone="ink">Admin</Badge>
              <span>Writer + DDL, indexes, backup/restore & users</span>
            </div>
          </div>
        </Card>

        <Card className="space-y-3">
          <h2 className="text-sm font-semibold text-zinc-950">Keyboard Shortcuts</h2>
          <div className="space-y-2 text-xs text-zinc-700">
            <div className="flex items-center justify-between">
              <span>Command Palette</span>
              <KbdHint>Ctrl+K</KbdHint>
            </div>
            <div className="flex items-center justify-between">
              <span>Execute Active Query</span>
              <KbdHint>Ctrl+Enter</KbdHint>
            </div>
            <div className="flex items-center justify-between">
              <span>Close Modal / Palette</span>
              <KbdHint>Esc</KbdHint>
            </div>
          </div>
        </Card>
      </div>
    </div>
  );
}
