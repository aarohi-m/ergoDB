"use client";

import { useState } from "react";
import { Panel, PanelGroup, PanelResizeHandle } from "react-resizable-panels";
import {
  AlertCircle,
  Bookmark,
  Clock,
  FileCode2,
  GitBranch,
  History,
  Play,
  Plus,
  Square,
  X,
} from "lucide-react";
import type {
  GraphEdge,
  GraphNode,
  QueryLogEntry,
  QueryTab,
  SavedQuery,
  SchemaResponse,
} from "@/lib/types";
import { ErgoQLEditor } from "@/components/editor/ergoql-editor";
import { GraphExplorerCanvas } from "@/components/graph/graph-canvas-client";
import { PlanTree } from "@/components/query/plan-tree";
import { ResultTable } from "@/components/query/result-table";
import { SlidingPillTabs } from "@/components/ui/composites";
import { Badge, Button, KbdHint, Textarea } from "@/components/ui/primitives";
import { formatMs, formatNumber } from "@/lib/utils";

type ResultView = "graph" | "table" | "json" | "plan" | "stats";

export function QueryScreen({
  tabs,
  activeTabId,
  schema,
  savedQueries,
  history,
  maxRenderNodes,
  onSelectTab,
  onAddTab,
  onCloseTab,
  onUpdateTab,
  onExecute,
  onExplain,
  onProfile,
  onCancel,
  onSaveQuery,
  onSelectEntity,
}: {
  tabs: QueryTab[];
  activeTabId: string;
  schema: SchemaResponse | null;
  savedQueries: SavedQuery[];
  history: QueryLogEntry[];
  maxRenderNodes: number;
  onSelectTab: (id: string) => void;
  onAddTab: (initial?: { title?: string; query?: string }) => void;
  onCloseTab: (id: string) => void;
  onUpdateTab: (id: string, patch: Partial<QueryTab>) => void;
  onExecute: (tabId: string) => void;
  onExplain: (tabId: string) => void;
  onProfile: (tabId: string) => void;
  onCancel: (tabId: string) => void;
  onSaveQuery: (title: string, query: string) => void;
  onSelectEntity: (node: GraphNode | null, edge: GraphEdge | null) => void;
}) {
  const activeTab = tabs.find((t) => t.id === activeTabId) ?? tabs[0];
  const [sidebarTab, setSidebarTab] = useState<"schema" | "saved" | "history">("schema");
  const [resultView, setResultView] = useState<ResultView>("table");
  const [showParams, setShowParams] = useState(false);

  const labelNames = schema
    ? Array.isArray(schema.labels)
      ? schema.labels
      : Object.keys(schema.labels)
    : [];
  const relNames = schema
    ? Array.isArray(schema.rel_types)
      ? schema.rel_types
      : Object.keys(schema.rel_types)
    : [];

  return (
    <div className="surface-card flex h-[calc(100vh-116px)] min-h-[560px] flex-col overflow-hidden rounded-2xl">
      <PanelGroup direction="horizontal" autoSaveId="ergo-query-h" className="flex-1 min-h-0">
        {/* Left explorer sidebar */}
        <Panel defaultSize={22} minSize={16} maxSize={34} className="min-w-0 bg-zinc-50/70">
          <div className="flex h-full flex-col border-r border-zinc-200">
            <div className="flex gap-1 border-b border-zinc-200 p-2">
              {(
                [
                  { id: "schema", label: "Schema", icon: <GitBranch className="h-3 w-3" /> },
                  { id: "saved", label: "Saved", icon: <Bookmark className="h-3 w-3" /> },
                  { id: "history", label: "History", icon: <History className="h-3 w-3" /> },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setSidebarTab(item.id)}
                  className={`inline-flex flex-1 items-center justify-center gap-1 rounded-lg px-2 py-1.5 text-[11px] font-medium transition-colors ${
                    sidebarTab === item.id
                      ? "bg-zinc-950 text-white"
                      : "text-zinc-600 hover:bg-zinc-200/70 hover:text-zinc-950"
                  }`}
                >
                  {item.icon}
                  {item.label}
                </button>
              ))}
            </div>

            <div className="flex-1 space-y-4 overflow-auto p-3">
              {sidebarTab === "schema" && (
                <>
                  <div className="space-y-1.5">
                    <div className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                      Node Labels
                    </div>
                    {labelNames.length === 0 ? (
                      <p className="text-[11px] text-zinc-500">
                        No labels loaded yet. Connect to inspect live schema.
                      </p>
                    ) : (
                      <div className="flex flex-wrap gap-1.5">
                        {labelNames.map((lbl) => (
                          <button
                            key={lbl}
                            type="button"
                            onClick={() =>
                              onUpdateTab(activeTab.id, {
                                query: `MATCH (n:${lbl})\nRETURN n\nLIMIT 25;`,
                              })
                            }
                            className="rounded-full border border-sky-200 bg-sky-50 px-2 py-0.5 font-mono text-[11px] text-sky-800 hover:bg-sky-100"
                          >
                            :{lbl}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>

                  <div className="space-y-1.5">
                    <div className="font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                      Relationships
                    </div>
                    {relNames.length === 0 ? (
                      <p className="text-[11px] text-zinc-500">No relationship types loaded.</p>
                    ) : (
                      <div className="flex flex-wrap gap-1.5">
                        {relNames.map((rt) => (
                          <button
                            key={rt}
                            type="button"
                            onClick={() =>
                              onUpdateTab(activeTab.id, {
                                query: `MATCH (a)-[r:${rt}]->(b)\nRETURN a, r, b\nLIMIT 25;`,
                              })
                            }
                            className="rounded-full border border-violet-200 bg-violet-50 px-2 py-0.5 font-mono text-[11px] text-violet-800 hover:bg-violet-100"
                          >
                            [:{rt}]
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </>
              )}

              {sidebarTab === "saved" && (
                <div className="space-y-2">
                  {savedQueries.map((sq) => (
                    <button
                      key={sq.id}
                      type="button"
                      onClick={() => onAddTab({ title: sq.title, query: sq.query })}
                      className="w-full rounded-xl border border-zinc-200 bg-white p-2.5 text-left transition-colors hover:border-zinc-400"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate text-xs font-semibold text-zinc-900">
                          {sq.title}
                        </span>
                        <Badge tone="neutral">{sq.category}</Badge>
                      </div>
                      <p className="mt-1 truncate font-mono text-[10px] text-zinc-500">
                        {sq.query.replace(/\s+/g, " ")}
                      </p>
                    </button>
                  ))}
                </div>
              )}

              {sidebarTab === "history" && (
                <div className="space-y-2">
                  {history.length === 0 ? (
                    <p className="text-[11px] text-zinc-500">
                      Executed queries and diagnostics will appear here (stored locally).
                    </p>
                  ) : (
                    history.map((entry) => (
                      <button
                        key={entry.id}
                        type="button"
                        onClick={() =>
                          onUpdateTab(activeTab.id, {
                            query: entry.query,
                            params: entry.params,
                          })
                        }
                        className="w-full rounded-xl border border-zinc-200 bg-white p-2.5 text-left hover:border-zinc-400"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <Badge
                            tone={
                              entry.status === "ok"
                                ? "emerald"
                                : entry.status === "error"
                                  ? "rose"
                                  : "sky"
                            }
                          >
                            {entry.status}
                          </Badge>
                          <span className="font-mono text-[10px] tabular-nums text-zinc-500">
                            {entry.duration_ms !== undefined ? formatMs(entry.duration_ms) : entry.timestamp}
                          </span>
                        </div>
                        <p className="mt-1 truncate font-mono text-[11px] text-zinc-800">
                          {entry.query.replace(/\s+/g, " ")}
                        </p>
                      </button>
                    ))
                  )}
                </div>
              )}
            </div>
          </div>
        </Panel>

        <PanelResizeHandle className="w-1 bg-transparent transition-colors hover:bg-violet-500/30" />

        {/* Central editor + results split */}
        <Panel defaultSize={78} minSize={45} className="min-w-0">
          <PanelGroup direction="vertical" autoSaveId="ergo-query-v" className="h-full">
            {/* Top Editor Pane */}
            <Panel defaultSize={44} minSize={24} className="flex min-h-0 flex-col bg-white">
              {/* Tab bar */}
              <div className="flex items-center gap-1 overflow-x-auto border-b border-zinc-200 bg-zinc-50 px-2 py-1.5">
                {tabs.map((tab) => {
                  const active = tab.id === activeTab.id;
                  return (
                    <div
                      key={tab.id}
                      className={`group inline-flex shrink-0 items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs font-medium transition-colors ${
                        active
                          ? "border-zinc-300 bg-white text-zinc-950 shadow-sm"
                          : "border-transparent text-zinc-600 hover:bg-zinc-200/60"
                      }`}
                    >
                      <button
                        type="button"
                        onClick={() => onSelectTab(tab.id)}
                        className="inline-flex items-center gap-1.5"
                      >
                        <FileCode2 className="h-3 w-3 text-violet-700" />
                        {tab.title}
                      </button>
                      {tabs.length > 1 && (
                        <button
                          type="button"
                          aria-label={`Close ${tab.title}`}
                          onClick={() => onCloseTab(tab.id)}
                          className="rounded p-0.5 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-900"
                        >
                          <X className="h-3 w-3" />
                        </button>
                      )}
                    </div>
                  );
                })}
                <button
                  type="button"
                  aria-label="New query tab"
                  onClick={() => onAddTab()}
                  className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-lg text-zinc-600 hover:bg-zinc-200/70 hover:text-zinc-950"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              </div>

              {/* Editor action bar */}
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-200 bg-white px-3 py-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  {activeTab.running ? (
                    <Button size="sm" variant="danger" onClick={() => onCancel(activeTab.id)}>
                      <Square className="h-3 w-3" />
                      Cancel
                    </Button>
                  ) : (
                    <Button size="sm" variant="default" onClick={() => onExecute(activeTab.id)}>
                      <Play className="h-3 w-3" />
                      Run Query
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={activeTab.running}
                    onClick={() => onExplain(activeTab.id)}
                  >
                    Explain
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={activeTab.running}
                    onClick={() => onProfile(activeTab.id)}
                  >
                    Profile
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => setShowParams((v) => !v)}
                  >
                    {showParams ? "Hide Params" : "Params"}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => onSaveQuery(activeTab.title, activeTab.query)}
                  >
                    <Bookmark className="h-3 w-3" />
                    Save
                  </Button>
                </div>
                <div className="hidden items-center gap-2 text-[11px] text-zinc-500 sm:flex">
                  Run <KbdHint>Ctrl+Enter</KbdHint>
                </div>
              </div>

              {/* Monaco Editor (+ optional parameter JSON drawer) */}
              <div className="flex min-h-0 flex-1 overflow-hidden">
                <div className="min-w-0 flex-1">
                  <ErgoQLEditor
                    value={activeTab.query}
                    onChange={(next) => onUpdateTab(activeTab.id, { query: next })}
                    onExecute={() => onExecute(activeTab.id)}
                    error={activeTab.error}
                  />
                </div>
                {showParams && (
                  <div className="w-64 shrink-0 border-l border-zinc-200 bg-zinc-50 p-2.5">
                    <div className="mb-1.5 font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                      Parameters (JSON)
                    </div>
                    <Textarea
                      rows={8}
                      value={activeTab.params}
                      onChange={(e) => onUpdateTab(activeTab.id, { params: e.target.value })}
                      placeholder='{"name": "Alice"}'
                    />
                  </div>
                )}
              </div>

              {/* Structured diagnostic error bar */}
              {activeTab.error && (
                <div className="flex items-start gap-2.5 border-t border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-900">
                  <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-rose-600" />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge tone="rose" className="font-mono text-[10px]">
                        {activeTab.error.code}
                      </Badge>
                      {activeTab.error.span && (
                        <span className="font-mono text-[10px] text-rose-700">
                          line {activeTab.error.span.line}, col {activeTab.error.span.column}
                        </span>
                      )}
                      {activeTab.error.request_id && (
                        <span className="font-mono text-[10px] text-rose-600">
                          req: {activeTab.error.request_id}
                        </span>
                      )}
                    </div>
                    <p className="mt-0.5 break-words font-mono text-[11px]">
                      {activeTab.error.message}
                    </p>
                  </div>
                </div>
              )}
            </Panel>

            <PanelResizeHandle className="h-1 bg-zinc-100 transition-colors hover:bg-violet-500/30" />

            {/* Bottom Results Pane */}
            <Panel defaultSize={56} minSize={24} className="flex min-h-0 flex-col bg-white">
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-200 bg-zinc-50/70 px-3 py-2">
                <SlidingPillTabs<ResultView>
                  label="Result view"
                  layoutGroup="query-result-view"
                  active={resultView}
                  onChange={setResultView}
                  tabs={[
                    { id: "table", label: "Table", badge: activeTab.result?.rows.length },
                    { id: "graph", label: "Graph", badge: activeTab.result?.nodes?.length },
                    { id: "json", label: "JSON" },
                    { id: "plan", label: "Plan" },
                    { id: "stats", label: "Stats" },
                  ]}
                />
                {activeTab.result?.duration_ms !== undefined && (
                  <span className="inline-flex items-center gap-1.5 font-mono text-[11px] tabular-nums text-zinc-600">
                    <Clock className="h-3 w-3 text-zinc-400" />
                    {formatMs(activeTab.result.duration_ms)}
                  </span>
                )}
              </div>

              <div className="min-h-0 flex-1 overflow-auto">
                {!activeTab.result ? (
                  <div className="bg-ergo-grid-light flex h-full flex-col items-center justify-center gap-2 p-6 text-center">
                    <p className="text-xs font-semibold text-zinc-900">Ready to execute</p>
                    <p className="max-w-sm text-[11px] text-zinc-600">
                      Press <KbdHint>Ctrl+Enter</KbdHint> or click <strong>Run Query</strong> to send this
                      statement to `/api/v1/query`.
                    </p>
                  </div>
                ) : resultView === "table" ? (
                  <ResultTable
                    columns={activeTab.result.columns}
                    rows={activeTab.result.rows}
                  />
                ) : resultView === "graph" ? (
                  <div className="h-full p-2">
                    <GraphExplorerCanvas
                      nodes={activeTab.result.nodes ?? []}
                      edges={activeTab.result.edges ?? []}
                      maxRenderNodes={maxRenderNodes}
                      onSelectNode={(n) => onSelectEntity(n, null)}
                      onSelectEdge={(e) => onSelectEntity(null, e)}
                    />
                  </div>
                ) : resultView === "json" ? (
                  <pre className="h-full overflow-auto bg-zinc-50 p-4 font-mono text-[11px] leading-relaxed text-zinc-800">
                    {JSON.stringify(activeTab.result, null, 2)}
                  </pre>
                ) : resultView === "plan" ? (
                  activeTab.result.plan ? (
                    <PlanTree plan={activeTab.result.plan} />
                  ) : (
                    <div className="flex h-full items-center justify-center p-6 text-xs text-zinc-500">
                      Click Explain or Profile to populate operator plan metrics.
                    </div>
                  )
                ) : (
                  <div className="grid grid-cols-1 gap-3 p-4 sm:grid-cols-3">
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                        Duration
                      </div>
                      <div className="mt-1 font-mono text-lg font-semibold tabular-nums text-zinc-950">
                        {formatMs(activeTab.result.duration_ms)}
                      </div>
                    </div>
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                        Rows Returned
                      </div>
                      <div className="mt-1 font-mono text-lg font-semibold tabular-nums text-zinc-950">
                        {formatNumber(activeTab.result.rows.length)}
                      </div>
                    </div>
                    <div className="surface-card rounded-xl p-3">
                      <div className="text-[10px] font-medium uppercase tracking-wider text-zinc-500">
                        Graph Entities
                      </div>
                      <div className="mt-1 font-mono text-lg font-semibold tabular-nums text-zinc-950">
                        {formatNumber(activeTab.result.nodes?.length ?? 0)} /{" "}
                        {formatNumber(activeTab.result.edges?.length ?? 0)}
                      </div>
                    </div>
                  </div>
                )}
              </div>
            </Panel>
          </PanelGroup>
        </Panel>
      </PanelGroup>
    </div>
  );
}
