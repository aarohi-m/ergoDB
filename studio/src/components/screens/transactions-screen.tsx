"use client";

import { useState } from "react";
import { AlertTriangle, CheckCircle2, Database, RotateCcw } from "lucide-react";
import type { ServerStats } from "@/lib/types";
import { PageHero, StatTile } from "@/components/ui/composites";
import { Badge, Button, Card } from "@/components/ui/primitives";
import { formatBytes, formatNumber } from "@/lib/utils";
import type { ErgoClient } from "@/lib/ergo-client";

export function TransactionsScreen({
  stats,
  client,
}: {
  stats: ServerStats | null;
  client: ErgoClient;
}) {
  const txn = stats?.transactions;
  const [activeTxnId, setActiveTxnId] = useState<string | null>(null);
  const [msg, setMsg] = useState<{ tone: "emerald" | "rose"; text: string } | null>(null);

  const runAction = async (fn: () => Promise<void>, okText: string) => {
    setMsg(null);
    try {
      await fn();
      setMsg({ tone: "emerald", text: okText });
    } catch (e) {
      setMsg({ tone: "rose", text: e instanceof Error ? e.message : "Operation failed." });
    }
  };

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Snapshot Isolation & WAL"
        title="Transaction Monitoring"
        description="Track committed, aborted, conflict, and timeout counters alongside live write-ahead log coordinates and checkpoint status."
        actions={
          <Button
            variant="default"
            onClick={() =>
              runAction(async () => {
                const res = await client.beginTransaction(false);
                setActiveTxnId(res.txn_id);
              }, "Opened interactive transaction.")
            }
          >
            Begin Transaction
          </Button>
        }
      />

      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <StatTile
          label="Active Txns"
          value={txn ? formatNumber(txn.active_txns) : null}
          icon={<Database className="h-4 w-4 text-violet-700" />}
        />
        <StatTile
          label="Committed"
          value={txn ? formatNumber(txn.committed_txns) : null}
          icon={<CheckCircle2 className="h-4 w-4 text-emerald-600" />}
        />
        <StatTile
          label="Conflict Aborts"
          value={txn ? formatNumber(txn.conflict_aborts) : null}
          icon={<AlertTriangle className="h-4 w-4 text-amber-600" />}
        />
        <StatTile
          label="WAL Since Checkpoint"
          value={txn ? formatBytes(txn.bytes_since_checkpoint) : null}
          icon={<RotateCcw className="h-4 w-4 text-sky-600" />}
        />
      </div>

      {activeTxnId && (
        <Card className="flex flex-wrap items-center justify-between gap-3 border-violet-200 bg-violet-50/70">
          <div className="flex items-center gap-2">
            <Badge tone="violet">Interactive Txn</Badge>
            <span className="font-mono text-xs font-semibold text-zinc-950">{activeTxnId}</span>
          </div>
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                runAction(async () => {
                  await client.rollbackTransaction(activeTxnId);
                  setActiveTxnId(null);
                }, `Rolled back ${activeTxnId}.`)
              }
            >
              Rollback
            </Button>
            <Button
              size="sm"
              variant="default"
              onClick={() =>
                runAction(async () => {
                  await client.commitTransaction(activeTxnId);
                  setActiveTxnId(null);
                }, `Committed ${activeTxnId}.`)
              }
            >
              Commit
            </Button>
          </div>
        </Card>
      )}

      {msg && (
        <div
          className={`rounded-xl border px-3.5 py-2.5 text-xs ${
            msg.tone === "emerald"
              ? "border-emerald-200 bg-emerald-50 text-emerald-900"
              : "border-rose-200 bg-rose-50 text-rose-900"
          }`}
        >
          {msg.text}
        </div>
      )}

      <Card className="space-y-3">
        <h2 className="text-sm font-semibold text-zinc-950">WAL & Checkpoint Coordinates</h2>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="rounded-xl border border-zinc-100 bg-zinc-50 p-3">
            <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              Latest LSN
            </div>
            <div className="mt-1 font-mono text-base font-semibold tabular-nums text-zinc-950">
              {txn ? formatNumber(txn.last_lsn) : "—"}
            </div>
          </div>
          <div className="rounded-xl border border-zinc-100 bg-zinc-50 p-3">
            <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              Last Checkpoint LSN
            </div>
            <div className="mt-1 font-mono text-base font-semibold tabular-nums text-zinc-950">
              {txn ? formatNumber(txn.last_checkpoint_lsn) : "—"}
            </div>
          </div>
          <div className="rounded-xl border border-zinc-100 bg-zinc-50 p-3">
            <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              WAL Segments
            </div>
            <div className="mt-1 font-mono text-base font-semibold tabular-nums text-zinc-950">
              {txn ? formatNumber(txn.wal_segments) : "—"}
            </div>
          </div>
        </div>
      </Card>
    </div>
  );
}
