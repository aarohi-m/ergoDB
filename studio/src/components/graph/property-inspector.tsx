"use client";

import { useEffect, useState } from "react";
import { Copy, Save, Trash2, X } from "lucide-react";
import type { GraphEdge, GraphNode } from "@/lib/types";
import { Badge, Button, Textarea } from "@/components/ui/primitives";
import { Dialog, DialogContent } from "@/components/ui/dialog";

export function PropertyInspector({
  node,
  edge,
  onClose,
  onSaveNode,
  onSaveEdge,
  onDeleteNode,
  onDeleteEdge,
}: {
  node: GraphNode | null;
  edge: GraphEdge | null;
  onClose: () => void;
  onSaveNode: (id: string | number, props: Record<string, unknown>) => Promise<void>;
  onSaveEdge: (id: string | number, props: Record<string, unknown>) => Promise<void>;
  onDeleteNode: (id: string | number, detach: boolean) => Promise<void>;
  onDeleteEdge: (id: string | number) => Promise<void>;
}) {
  const entity = node ?? edge;
  const [jsonText, setJsonText] = useState("{}");
  const [err, setErr] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [detach, setDetach] = useState(true);

  useEffect(() => {
    setJsonText(JSON.stringify(entity?.properties ?? {}, null, 2));
    setErr(null);
  }, [entity]);

  if (!entity) {
    return (
      <div className="flex h-full flex-col items-center justify-center p-6 text-center">
        <p className="text-xs font-semibold text-zinc-900">Property Inspector</p>
        <p className="mt-1 text-[11px] text-zinc-500">
          Select any node or relationship on the canvas to view, edit, or safely delete its properties.
        </p>
      </div>
    );
  }

  const handleSave = async () => {
    setErr(null);
    let parsed: Record<string, unknown>;
    try {
      const candidate = JSON.parse(jsonText);
      if (typeof candidate !== "object" || candidate === null || Array.isArray(candidate)) {
        setErr("Properties must be a JSON object.");
        return;
      }
      parsed = candidate;
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Invalid JSON.");
      return;
    }
    setSaving(true);
    try {
      if (node) {
        await onSaveNode(node.id, parsed);
      } else if (edge) {
        await onSaveEdge(edge.id, parsed);
      }
    } catch (e) {
      setErr(e instanceof Error ? e.message : "Update failed.");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="flex h-full flex-col bg-white">
      <div className="flex items-center justify-between border-b border-zinc-200 px-3 py-2.5">
        <div className="flex items-center gap-2">
          <Badge tone={node ? "ink" : "violet"}>{node ? "Node" : "Edge"}</Badge>
          <span className="font-mono text-xs font-semibold text-zinc-950">#{entity.id}</span>
          <button
            type="button"
            aria-label="Copy ID"
            onClick={() => navigator.clipboard?.writeText(String(entity.id))}
            className="rounded p-0.5 text-zinc-400 hover:text-zinc-900"
          >
            <Copy className="h-3 w-3" />
          </button>
        </div>
        <button
          type="button"
          aria-label="Close inspector"
          onClick={onClose}
          className="rounded p-1 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-950"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      <div className="flex-1 space-y-4 overflow-auto p-3">
        <div>
          <div className="mb-1.5 text-[10px] font-medium uppercase tracking-wider text-zinc-500">
            {node ? "Labels" : "Relationship Type"}
          </div>
          <div className="flex flex-wrap gap-1.5">
            {node ? (
              node.labels.map((lbl) => (
                <Badge key={lbl} tone="sky">
                  :{lbl}
                </Badge>
              ))
            ) : edge ? (
              <>
                <Badge tone="violet">[:{edge.type}]</Badge>
                <Badge tone="neutral">
                  #{edge.source} → #{edge.target}
                </Badge>
                {edge.weight !== undefined && edge.weight !== null && (
                  <Badge tone="amber">w={edge.weight}</Badge>
                )}
              </>
            ) : null}
          </div>
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="inspector-props-json"
            className="text-[10px] font-medium uppercase tracking-wider text-zinc-500"
          >
            Properties (JSON)
          </label>
          <Textarea
            id="inspector-props-json"
            rows={12}
            value={jsonText}
            onChange={(e) => setJsonText(e.target.value)}
            className="leading-relaxed"
          />
          {err && (
            <div className="rounded-lg border border-rose-200 bg-rose-50 px-2.5 py-1.5 text-[11px] text-rose-800">
              {err}
            </div>
          )}
        </div>
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-zinc-200 p-3">
        <Button variant="outline" size="sm" onClick={() => setConfirmOpen(true)} className="text-rose-700 hover:bg-rose-50 hover:border-rose-200">
          <Trash2 className="h-3.5 w-3.5" />
          Delete
        </Button>
        <Button variant="default" size="sm" disabled={saving} onClick={handleSave}>
          <Save className="h-3.5 w-3.5" />
          {saving ? "Saving…" : "Save"}
        </Button>
      </div>

      <Dialog open={confirmOpen} onOpenChange={setConfirmOpen}>
        <DialogContent
          title={`Delete ${node ? "node" : "edge"} #${entity.id}?`}
          description="This sends a real DELETE request to the connected ErgoDB server."
        >
          {node && (
            <label className="mb-4 flex items-center gap-2 rounded-lg border border-zinc-200 bg-zinc-50 px-3 py-2 text-xs text-zinc-800">
              <input
                type="checkbox"
                checked={detach}
                onChange={(e) => setDetach(e.target.checked)}
              />
              Detach delete (also remove incident relationships)
            </label>
          )}
          <div className="flex justify-end gap-2">
            <Button variant="outline" onClick={() => setConfirmOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="danger"
              onClick={async () => {
                try {
                  if (node) {
                    await onDeleteNode(node.id, detach);
                  } else if (edge) {
                    await onDeleteEdge(edge.id);
                  }
                  setConfirmOpen(false);
                } catch (e) {
                  setErr(e instanceof Error ? e.message : "Delete failed.");
                  setConfirmOpen(false);
                }
              }}
            >
              Confirm Delete
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
