"use client";

import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import type { IndexInfo, SchemaResponse } from "@/lib/types";
import { EmptyStateCard, PageHero } from "@/components/ui/composites";
import { Badge, Button, Card, Input } from "@/components/ui/primitives";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { formatNumber } from "@/lib/utils";

export function SchemaScreen({
  schema,
  indexes,
  onCreateIndex,
  onDropIndex,
  onRefresh,
}: {
  schema: SchemaResponse | null;
  indexes: IndexInfo[];
  onCreateIndex: (input: {
    name: string;
    label: string;
    properties: string[];
    kind: IndexInfo["kind"];
    unique: boolean;
  }) => Promise<void>;
  onDropIndex: (name: string) => Promise<void>;
  onRefresh: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [label, setLabel] = useState("");
  const [props, setProps] = useState("");
  const [kind, setKind] = useState<IndexInfo["kind"]>("btree");
  const [unique, setUnique] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const labelEntries = schema
    ? Array.isArray(schema.labels)
      ? schema.labels.map((l) => [l, null] as const)
      : Object.entries(schema.labels)
    : [];
  const relEntries = schema
    ? Array.isArray(schema.rel_types)
      ? schema.rel_types.map((r) => [r, null] as const)
      : Object.entries(schema.rel_types)
    : [];

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErr(null);
    const propList = props
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    if (!name.trim() || !label.trim() || propList.length === 0) {
      setErr("Provide index name, label, and at least one property.");
      return;
    }
    setBusy(true);
    try {
      await onCreateIndex({
        name: name.trim(),
        label: label.trim(),
        properties: propList,
        kind,
        unique,
      });
      setOpen(false);
      setName("");
      setLabel("");
      setProps("");
      setUnique(false);
    } catch (ex) {
      setErr(ex instanceof Error ? ex.message : "Failed to create index.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-5">
      <PageHero
        eyebrow="Catalog & Indexes"
        title="Schema Explorer"
        description="Inspect interned node labels, relationship types, property keys, constraints, and secondary indexes synchronized with the live engine."
        actions={
          <>
            <Button variant="outline" onClick={onRefresh}>
              Refresh
            </Button>
            <Button variant="default" onClick={() => setOpen(true)}>
              <Plus className="h-3.5 w-3.5" />
              Create Index
            </Button>
          </>
        }
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <Card className="space-y-3">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-500">
            Node Labels ({labelEntries.length})
          </h2>
          {labelEntries.length === 0 ? (
            <p className="text-xs text-zinc-500">No labels reported by server.</p>
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {labelEntries.map(([lbl, count]) => (
                <Badge key={lbl} tone="sky" className="font-mono">
                  :{lbl}
                  {count !== null && <span className="opacity-70">{formatNumber(count)}</span>}
                </Badge>
              ))}
            </div>
          )}
        </Card>

        <Card className="space-y-3">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-500">
            Relationship Types ({relEntries.length})
          </h2>
          {relEntries.length === 0 ? (
            <p className="text-xs text-zinc-500">No relationship types reported by server.</p>
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {relEntries.map(([rt, count]) => (
                <Badge key={rt} tone="violet" className="font-mono">
                  [:{rt}]
                  {count !== null && <span className="opacity-70">{formatNumber(count)}</span>}
                </Badge>
              ))}
            </div>
          )}
        </Card>

        <Card className="space-y-3">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-500">
            Property Keys ({schema?.prop_keys.length ?? 0})
          </h2>
          {!schema || schema.prop_keys.length === 0 ? (
            <p className="text-xs text-zinc-500">No property keys reported by server.</p>
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {schema.prop_keys.map((k) => (
                <Badge key={k} tone="neutral" className="font-mono">
                  {k}
                </Badge>
              ))}
            </div>
          )}
        </Card>
      </div>

      {/* Indexes table */}
      <Card className="overflow-hidden p-0">
        <div className="flex items-center justify-between border-b border-zinc-200 px-4 py-3">
          <h2 className="text-sm font-semibold text-zinc-950">Secondary Indexes</h2>
          <Badge tone="neutral">{indexes.length}</Badge>
        </div>
        {indexes.length === 0 ? (
          <div className="p-6">
            <EmptyStateCard
              icon={<Plus className="h-5 w-5" />}
              title="No indexes defined"
              description="Create a hash, B+Tree, or composite index to accelerate equality and range lookups."
              action={
                <Button variant="default" onClick={() => setOpen(true)}>
                  Create First Index
                </Button>
              }
            />
          </div>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-left text-xs">
              <thead className="bg-zinc-50 text-[10px] uppercase tracking-wider text-zinc-500">
                <tr>
                  <th className="border-b border-zinc-200 px-4 py-2.5">Name</th>
                  <th className="border-b border-zinc-200 px-4 py-2.5">Label</th>
                  <th className="border-b border-zinc-200 px-4 py-2.5">Properties</th>
                  <th className="border-b border-zinc-200 px-4 py-2.5">Kind</th>
                  <th className="border-b border-zinc-200 px-4 py-2.5">Constraint</th>
                  <th className="border-b border-zinc-200 px-4 py-2.5 text-right">Actions</th>
                </tr>
              </thead>
              <tbody>
                {indexes.map((idx) => (
                  <tr key={idx.name} className="border-b border-zinc-100 hover:bg-zinc-50">
                    <td className="px-4 py-2.5 font-mono font-semibold text-zinc-950">{idx.name}</td>
                    <td className="px-4 py-2.5">
                      <Badge tone="sky">:{idx.label}</Badge>
                    </td>
                    <td className="px-4 py-2.5 font-mono text-zinc-700">
                      ({idx.properties.join(", ")})
                    </td>
                    <td className="px-4 py-2.5">
                      <Badge tone="violet">{idx.kind}</Badge>
                    </td>
                    <td className="px-4 py-2.5">
                      {idx.unique ? (
                        <Badge tone="amber">UNIQUE</Badge>
                      ) : (
                        <Badge tone="neutral">Standard</Badge>
                      )}
                    </td>
                    <td className="px-4 py-2.5 text-right">
                      <Button
                        size="sm"
                        variant="ghost"
                        className="text-rose-700 hover:bg-rose-50"
                        onClick={() => onDropIndex(idx.name)}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                        Drop
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent
          title="Create Secondary Index"
          description="Dispatches POST /api/v1/indexes to the connected ErgoDB instance."
        >
          <form onSubmit={handleSubmit} className="space-y-3">
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-zinc-700">Index Name</label>
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="person_name" />
            </div>
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-zinc-700">Node Label</label>
              <Input value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Person" />
            </div>
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-zinc-700">
                Properties (comma-separated)
              </label>
              <Input value={props} onChange={(e) => setProps(e.target.value)} placeholder="name, age" />
            </div>
            <div className="flex flex-wrap items-center gap-4">
              <div className="space-y-1">
                <label className="text-[11px] font-medium text-zinc-700">Index Type</label>
                <select
                  value={kind}
                  onChange={(e) => setKind(e.target.value as IndexInfo["kind"])}
                  className="h-8 rounded-lg border border-zinc-200 bg-white px-2.5 text-xs text-zinc-900"
                >
                  <option value="btree">B+Tree (Range)</option>
                  <option value="hash">Hash (Equality)</option>
                  <option value="composite">Composite</option>
                  <option value="vertex_centric">Vertex-Centric</option>
                </select>
              </div>
              <label className="mt-4 flex items-center gap-2 text-xs text-zinc-800">
                <input
                  type="checkbox"
                  checked={unique}
                  onChange={(e) => setUnique(e.target.checked)}
                />
                Enforce uniqueness
              </label>
            </div>
            {err && (
              <div className="rounded-lg border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-800">
                {err}
              </div>
            )}
            <div className="flex justify-end gap-2 pt-2">
              <Button type="button" variant="outline" onClick={() => setOpen(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={busy}>
                {busy ? "Creating…" : "Create Index"}
              </Button>
            </div>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
