"use client";

import { useState } from "react";
import { Download, FileUp, Upload } from "lucide-react";
import { PageHero } from "@/components/ui/composites";
import { Badge, Button, Card, Input } from "@/components/ui/primitives";
import type { ErgoClient } from "@/lib/ergo-client";

const FORMATS = [
  { id: "json", label: "JSON" },
  { id: "jsonl", label: "JSON Lines" },
  { id: "csv", label: "CSV" },
  { id: "graphml", label: "GraphML" },
  { id: "edgelist", label: "Edge List" },
];

export function IoScreen({ client }: { client: ErgoClient }) {
  const [format, setFormat] = useState("jsonl");
  const [file, setFile] = useState<File | null>(null);
  const [batchSize, setBatchSize] = useState(1000);
  const [skipDupes, setSkipDupes] = useState(true);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: "emerald" | "rose"; text: string } | null>(null);

  const handleImport = async () => {
    if (!file) return;
    setBusy(true);
    setMessage(null);
    try {
      const res = await client.importData(format, file, batchSize, skipDupes);
      setMessage({
        tone: "emerald",
        text: `Imported ${res.imported_nodes} nodes and ${res.imported_edges} edges (${res.errors.length} errors).`,
      });
    } catch (e) {
      setMessage({
        tone: "rose",
        text: e instanceof Error ? e.message : "Import failed.",
      });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Bulk Data Pipelines"
        title="Import & Export"
        description="Stream large property graph datasets via transactional batch ingestion or export snapshots in portable formats."
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card className="space-y-4">
          <div className="flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-950">Bulk Import</h2>
            <Badge tone="violet">Transactional</Badge>
          </div>

          <label className="bg-ergo-grid-light flex cursor-pointer flex-col items-center justify-center gap-2 rounded-2xl border border-dashed border-zinc-300 p-8 text-center transition-colors hover:border-zinc-500">
            <FileUp className="h-6 w-6 text-zinc-600" />
            <div className="text-xs font-semibold text-zinc-900">
              {file ? file.name : "Choose a dataset file"}
            </div>
            <p className="text-[11px] text-zinc-500">
              {file ? `${(file.size / 1024).toFixed(1)} KB` : "JSON, JSONL, CSV, GraphML, or edge-list"}
            </p>
            <input
              type="file"
              className="hidden"
              onChange={(e) => setFile(e.target.files?.[0] ?? null)}
            />
          </label>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-zinc-700">Format</label>
              <select
                value={format}
                onChange={(e) => setFormat(e.target.value)}
                className="h-8 w-full rounded-lg border border-zinc-200 bg-white px-2.5 text-xs text-zinc-900"
              >
                {FORMATS.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-zinc-700">Batch Size</label>
              <Input
                type="number"
                min={1}
                value={batchSize}
                onChange={(e) => setBatchSize(Math.max(1, Number(e.target.value) || 1000))}
              />
            </div>
          </div>

          <label className="flex items-center gap-2 text-xs text-zinc-700">
            <input
              type="checkbox"
              checked={skipDupes}
              onChange={(e) => setSkipDupes(e.target.checked)}
            />
            Skip duplicate IDs during batch ingestion
          </label>

          {message && (
            <div
              className={`rounded-xl border px-3 py-2 text-xs ${
                message.tone === "emerald"
                  ? "border-emerald-200 bg-emerald-50 text-emerald-900"
                  : "border-rose-200 bg-rose-50 text-rose-900"
              }`}
            >
              {message.text}
            </div>
          )}

          <Button disabled={!file || busy} onClick={handleImport}>
            <Upload className="h-3.5 w-3.5" />
            {busy ? "Uploading…" : "Start Import"}
          </Button>
        </Card>

        <Card className="space-y-4">
          <div className="flex items-center justify-between">
            <h2 className="text-sm font-semibold text-zinc-950">Streaming Export</h2>
            <Badge tone="neutral">GET /api/v1/export</Badge>
          </div>
          <p className="text-xs leading-relaxed text-zinc-600">
            Download the live database snapshot directly from your ErgoDB server. Authentication
            and RBAC permissions are enforced server-side.
          </p>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            {FORMATS.map((f) => (
              <a
                key={f.id}
                href={client.exportUrl(f.id)}
                target="_blank"
                rel="noreferrer"
                className="flex items-center justify-between rounded-xl border border-zinc-200 bg-zinc-50 px-3.5 py-2.5 text-xs font-medium text-zinc-900 transition-colors hover:border-zinc-400 hover:bg-white"
              >
                <span>Export {f.label}</span>
                <Download className="h-3.5 w-3.5 text-zinc-500" />
              </a>
            ))}
          </div>
        </Card>
      </div>
    </div>
  );
}
