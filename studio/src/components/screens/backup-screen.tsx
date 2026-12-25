"use client";

import { useState } from "react";
import { HardDriveDownload, ShieldCheck } from "lucide-react";
import { PageHero } from "@/components/ui/composites";
import { Button, Card, Input } from "@/components/ui/primitives";
import type { ErgoClient } from "@/lib/ergo-client";

export function BackupScreen({ client }: { client: ErgoClient }) {
  const [backupDir, setBackupDir] = useState("./backups/manual");
  const [restorePath, setRestorePath] = useState("");
  const [status, setStatus] = useState<{ tone: "emerald" | "rose"; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const handleBackup = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const res = await client.triggerBackup(backupDir);
      setStatus({
        tone: "emerald",
        text: `Backup written to ${res.backup_path} (${res.bytes.toLocaleString()} bytes).`,
      });
    } catch (e) {
      setStatus({ tone: "rose", text: e instanceof Error ? e.message : "Backup failed." });
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async () => {
    if (!restorePath.trim()) return;
    setBusy(true);
    setStatus(null);
    try {
      const res = await client.triggerRestore(restorePath.trim());
      setStatus({ tone: res.ok ? "emerald" : "rose", text: res.message });
    } catch (e) {
      setStatus({ tone: "rose", text: e instanceof Error ? e.message : "Restore failed." });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Durability & Integrity"
        title="Backup & Recovery"
        description="Trigger consistent checksum-verified backups, restore archives, and verify WAL durability state."
      />

      {status && (
        <div
          className={`rounded-xl border px-3.5 py-2.5 text-xs ${
            status.tone === "emerald"
              ? "border-emerald-200 bg-emerald-50 text-emerald-900"
              : "border-rose-200 bg-rose-50 text-rose-900"
          }`}
        >
          {status.text}
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card className="space-y-4">
          <div className="flex items-center gap-2">
            <HardDriveDownload className="h-4 w-4 text-zinc-900" />
            <h2 className="text-sm font-semibold text-zinc-950">Create Consistent Backup</h2>
          </div>
          <p className="text-xs leading-relaxed text-zinc-600">
            Flushes committed dirty pages, syncs the manifest, and writes a checksummed backup
            snapshot on the ErgoDB host (Admin role required).
          </p>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">Target Output Directory</label>
            <Input value={backupDir} onChange={(e) => setBackupDir(e.target.value)} />
          </div>
          <Button disabled={busy} onClick={handleBackup}>
            Create Backup
          </Button>
        </Card>

        <Card className="space-y-4">
          <div className="flex items-center gap-2">
            <ShieldCheck className="h-4 w-4 text-violet-700" />
            <h2 className="text-sm font-semibold text-zinc-950">Restore & Verify</h2>
          </div>
          <p className="text-xs leading-relaxed text-zinc-600">
            Restores a verified backup bundle and executes checksum and adjacency integrity checks.
          </p>
          <div className="space-y-1">
            <label className="text-[11px] font-medium text-zinc-700">Backup Directory Path</label>
            <Input
              value={restorePath}
              onChange={(e) => setRestorePath(e.target.value)}
              placeholder="./backups/manual"
            />
          </div>
          <Button variant="outline" disabled={busy || !restorePath.trim()} onClick={handleRestore}>
            Restore Backup
          </Button>
        </Card>
      </div>
    </div>
  );
}
