"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Link from "next/link";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  ArrowLeftRight,
  Database,
  GitBranch,
  HardDriveDownload,
  Layers,
  LayoutDashboard,
  Search,
  Settings,
  Sparkles,
  Terminal,
} from "lucide-react";
import { DEFAULT_SERVER_URL, ErgoApiError, ErgoClient, toWebSocketUrl } from "@/lib/ergo-client";
import {
  loadHistory,
  loadNumberSetting,
  loadSavedQueries,
  loadServerUrl,
  saveHistory,
  saveNumberSetting,
  saveSavedQueries,
  saveServerUrl,
  STARTER_TEMPLATES,
} from "@/lib/storage";
import type {
  ConnectionState,
  GraphEdge,
  GraphNode,
  IndexInfo,
  MetricsTick,
  QueryLogEntry,
  QueryTab,
  SavedQuery,
  SchemaResponse,
  ServerStats,
  StudioScreen,
} from "@/lib/types";
import { ERGO_EASE } from "@/lib/motion";
import { KbdHint } from "@/components/ui/primitives";
import { StatusBeacon } from "@/components/ui/composites";
import { CommandPalette } from "@/components/studio/command-palette";
import { DashboardScreen } from "@/components/screens/dashboard-screen";
import { QueryScreen } from "@/components/screens/query-screen";
import { ExplorerScreen } from "@/components/screens/explorer-screen";
import { SchemaScreen } from "@/components/screens/schema-screen";
import { PerformanceScreen } from "@/components/screens/performance-screen";
import { IoScreen } from "@/components/screens/io-screen";
import { TransactionsScreen } from "@/components/screens/transactions-screen";
import { AlgorithmsScreen } from "@/components/screens/algorithms-screen";
import { BackupScreen } from "@/components/screens/backup-screen";
import { SettingsScreen } from "@/components/screens/settings-screen";

const NAV_ITEMS: { id: StudioScreen; label: string; icon: React.ReactNode }[] = [
  { id: "dashboard", label: "Overview", icon: <LayoutDashboard className="h-4 w-4" /> },
  { id: "query", label: "Query", icon: <Terminal className="h-4 w-4" /> },
  { id: "explorer", label: "Explorer", icon: <GitBranch className="h-4 w-4" /> },
  { id: "schema", label: "Schema", icon: <Layers className="h-4 w-4" /> },
  { id: "performance", label: "Metrics", icon: <Activity className="h-4 w-4" /> },
  { id: "io", label: "Import/Export", icon: <ArrowLeftRight className="h-4 w-4" /> },
  { id: "transactions", label: "Txns", icon: <Database className="h-4 w-4" /> },
  { id: "algorithms", label: "Algorithms", icon: <Sparkles className="h-4 w-4" /> },
  { id: "backup", label: "Backup", icon: <HardDriveDownload className="h-4 w-4" /> },
  { id: "settings", label: "Settings", icon: <Settings className="h-4 w-4" /> },
];

function makeTab(id: string, title = "Query 1", query = STARTER_TEMPLATES[1].query): QueryTab {
  return {
    id,
    title,
    query,
    params: "{}",
    result: null,
    error: null,
    running: false,
  };
}

export function StudioApp() {
  const [screen, setScreen] = useState<StudioScreen>("dashboard");
  const [paletteOpen, setPaletteOpen] = useState(false);

  const [serverUrl, setServerUrl] = useState(DEFAULT_SERVER_URL);
  const [authToken, setAuthToken] = useState<string | null>(null);
  const [queryTimeoutMs, setQueryTimeoutMs] = useState(30_000);
  const [maxRenderNodes, setMaxRenderNodes] = useState(1000);

  const [connection, setConnection] = useState<ConnectionState>("connecting");
  const [stats, setStats] = useState<ServerStats | null>(null);
  const [schema, setSchema] = useState<SchemaResponse | null>(null);
  const [indexes, setIndexes] = useState<IndexInfo[]>([]);
  const [metrics, setMetrics] = useState<MetricsTick[]>([]);
  const [metricsPaused, setMetricsPaused] = useState(false);

  const [tabs, setTabs] = useState<QueryTab[]>(() => [makeTab("tab-1")]);
  const [activeTabId, setActiveTabId] = useState("tab-1");
  const [savedQueries, setSavedQueries] = useState<SavedQuery[]>(STARTER_TEMPLATES);
  const [history, setHistory] = useState<QueryLogEntry[]>([]);

  const [graphNodes, setGraphNodes] = useState<GraphNode[]>([]);
  const [graphEdges, setGraphEdges] = useState<GraphEdge[]>([]);
  const [selectedNode, setSelectedNode] = useState<GraphNode | null>(null);
  const [selectedEdge, setSelectedEdge] = useState<GraphEdge | null>(null);

  const abortMapRef = useRef<Map<string, AbortController>>(new Map());
  const client = useMemo(() => new ErgoClient(serverUrl, authToken), [serverUrl, authToken]);

  // Hydrate client-side preferences safely after mount (static export safe).
  useEffect(() => {
    setServerUrl(loadServerUrl(DEFAULT_SERVER_URL));
    setQueryTimeoutMs(loadNumberSetting("queryTimeoutMs", 30_000));
    setMaxRenderNodes(loadNumberSetting("maxRenderNodes", 1000));
    setSavedQueries(loadSavedQueries());
    setHistory(loadHistory());

    const params = new URLSearchParams(window.location.search);
    const requestedScreen = NAV_ITEMS.find(({ id }) => id === params.get("view"));
    if (requestedScreen) setScreen(requestedScreen.id);

    const initialQuery = params.get("q");
    if (initialQuery && initialQuery.trim().length > 0) {
      setTabs([makeTab("tab-1", "Query 1", initialQuery)]);
      setActiveTabId("tab-1");
      setScreen("query");
    }
  }, []);

  const refreshServerState = useCallback(async () => {
    setConnection("connecting");
    try {
      await client.health();
      setConnection("live");
      const [st, sc, idx] = await Promise.allSettled([
        client.stats(),
        client.schema(),
        client.indexes(),
      ]);
      if (st.status === "fulfilled") setStats(st.value);
      if (sc.status === "fulfilled") setSchema(sc.value);
      if (idx.status === "fulfilled") setIndexes(idx.value);
    } catch {
      setConnection("offline");
      setStats(null);
      setSchema(null);
      setIndexes([]);
    }
  }, [client]);

  useEffect(() => {
    void refreshServerState();
  }, [refreshServerState]);

  // Live WebSocket telemetry (only connects when server health check succeeded).
  useEffect(() => {
    if (connection !== "live" || metricsPaused || typeof window === "undefined") return;
    const ws = new WebSocket(toWebSocketUrl(serverUrl, "/api/v1/ws/metrics"));
    ws.onmessage = (evt) => {
      try {
        const tick = JSON.parse(evt.data) as MetricsTick;
        setMetrics((prev) => [...prev.slice(-59), tick]);
      } catch {
        // Ignore malformed telemetry frame.
      }
    };
    return () => {
      ws.close();
    };
  }, [connection, serverUrl, metricsPaused]);

  const appendHistory = useCallback((entry: QueryLogEntry) => {
    setHistory((prev) => {
      const next = [entry, ...prev].slice(0, 100);
      saveHistory(next);
      return next;
    });
  }, []);

  const updateTab = useCallback((id: string, patch: Partial<QueryTab>) => {
    setTabs((prev) => prev.map((t) => (t.id === id ? { ...t, ...patch } : t)));
  }, []);

  const addTab = useCallback((initial?: { title?: string; query?: string }) => {
    const id = `tab-${Date.now()}`;
    setTabs((prev) => {
      const next = [
        ...prev,
        makeTab(id, initial?.title ?? `Query ${prev.length + 1}`, initial?.query ?? ""),
      ];
      return next;
    });
    setActiveTabId(id);
  }, []);

  const closeTab = useCallback(
    (id: string) => {
      abortMapRef.current.get(id)?.abort();
      abortMapRef.current.delete(id);
      setTabs((prev) => {
        if (prev.length <= 1) return prev;
        const next = prev.filter((t) => t.id !== id);
        if (activeTabId === id) setActiveTabId(next[0].id);
        return next;
      });
    },
    [activeTabId],
  );

  const runTab = useCallback(
    async (tabId: string, mode: "query" | "explain" | "profile") => {
      const tab = tabs.find((t) => t.id === tabId);
      if (!tab) return;

      let parsedParams: Record<string, unknown> = {};
      try {
        const raw = JSON.parse(tab.params || "{}");
        if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
          updateTab(tabId, {
            error: { code: "INVALID_PARAMS", message: "Parameters must be a JSON object." },
          });
          return;
        }
        parsedParams = raw;
      } catch (e) {
        updateTab(tabId, {
          error: {
            code: "INVALID_PARAMS",
            message: e instanceof Error ? e.message : "Invalid parameters JSON.",
          },
        });
        return;
      }

      abortMapRef.current.get(tabId)?.abort();
      const controller = new AbortController();
      abortMapRef.current.set(tabId, controller);
      updateTab(tabId, { running: true, error: null });

      try {
        const res =
          mode === "explain"
            ? await client.explain(tab.query, parsedParams, controller.signal)
            : mode === "profile"
              ? await client.profile(tab.query, parsedParams, controller.signal)
              : await client.query(tab.query, parsedParams, {
                  signal: controller.signal,
                  timeoutMs: queryTimeoutMs,
                });

        updateTab(tabId, { result: res, running: false, error: null });
        if (res.nodes && res.nodes.length > 0) {
          setGraphNodes(res.nodes);
          setGraphEdges(res.edges ?? []);
        }
        appendHistory({
          id: `h-${Date.now()}`,
          query: tab.query,
          params: tab.params,
          status: "ok",
          duration_ms: res.duration_ms,
          row_count: res.rows.length,
          timestamp: new Date().toLocaleTimeString(),
        });
        void refreshServerState();
      } catch (err) {
        const payload =
          err instanceof ErgoApiError
            ? err.toPayload()
            : { code: "CLIENT_ERROR", message: err instanceof Error ? err.message : "Unknown error" };
        updateTab(tabId, { running: false, error: payload });
        appendHistory({
          id: `h-${Date.now()}`,
          query: tab.query,
          params: tab.params,
          status: "error",
          message: payload.message,
          timestamp: new Date().toLocaleTimeString(),
        });
      } finally {
        abortMapRef.current.delete(tabId);
      }
    },
    [tabs, client, queryTimeoutMs, updateTab, appendHistory, refreshServerState],
  );

  const handleLoadSubgraph = useCallback(async () => {
    try {
      const res = await client.query("MATCH (n) OPTIONAL MATCH (n)-[r]->(m) RETURN n, r, m LIMIT 250;");
      setGraphNodes(res.nodes ?? []);
      setGraphEdges(res.edges ?? []);
    } catch (error) {
      setConnection("offline");
      throw error;
    }
  }, [client]);

  const handleSaveQuery = useCallback((title: string, query: string) => {
    setSavedQueries((prev) => {
      const next: SavedQuery[] = [
        {
          id: `sq-${Date.now()}`,
          title: title || "Saved Query",
          query,
          category: "Saved",
          created_at: new Date().toISOString(),
        },
        ...prev,
      ];
      saveSavedQueries(next);
      return next;
    });
  }, []);

  return (
    <div className="flex h-dvh w-full overflow-hidden bg-canvas text-zinc-950">
      <a href="#studio-main" className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-white focus:px-4 focus:py-2">
        Skip to workspace
      </a>
      {/* Slim Left Navigation Rail (Desktop) */}
      <aside className="hidden w-[212px] shrink-0 flex-col border-r border-zinc-200 bg-white lg:flex">
        <Link
          href="/"
          title="Back to ErgoDB home"
          className="flex h-14 items-center gap-2.5 border-b border-zinc-100 px-4 transition-colors hover:bg-zinc-50"
        >
          <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-zinc-950 font-mono text-xs font-bold text-white shadow-sm">
            E
          </div>
          <div className="min-w-0">
            <div className="text-sm font-semibold tracking-tight text-zinc-950">ErgoStudio</div>
            <div className="font-mono text-[10px] text-zinc-500">Property Graph DB</div>
          </div>
        </Link>

        <nav className="flex-1 space-y-0.5 overflow-auto p-2.5" aria-label="Primary navigation">
          {NAV_ITEMS.map((item) => {
            const active = screen === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setScreen(item.id)}
                aria-current={active ? "page" : undefined}
                className={`flex w-full items-center gap-2.5 rounded-xl px-3 py-2.5 text-sm font-medium transition-colors ${
                  active
                    ? "bg-violet-50 text-violet-900 ring-1 ring-inset ring-violet-200"
                    : "text-zinc-600 hover:bg-zinc-100 hover:text-zinc-950"
                }`}
              >
                <span className={active ? "text-violet-800" : "text-zinc-500"}>{item.icon}</span>
                <span>{item.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="border-t border-zinc-100 p-3">
          <button
            type="button"
            onClick={() => setPaletteOpen(true)}
            className="flex w-full items-center justify-between rounded-xl border border-zinc-200 bg-zinc-50 px-2.5 py-2 text-[11px] text-zinc-600 transition-colors hover:border-zinc-300 hover:text-zinc-950"
          >
            <span className="inline-flex items-center gap-2">
              <Search className="h-3.5 w-3.5" />
              Command…
            </span>
            <KbdHint>Ctrl+K</KbdHint>
          </button>
        </div>
      </aside>

      {/* Main Column */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Top Bar */}
        <header className="flex h-14 shrink-0 items-center justify-between gap-3 border-b border-zinc-200 bg-white/90 px-4 backdrop-blur-md">
          <div className="flex min-w-0 items-center gap-2.5">
            <Link
              href="/"
              title="Back to ErgoDB home"
              className="flex h-7 w-7 items-center justify-center rounded-lg bg-zinc-950 font-mono text-xs font-bold text-white lg:hidden"
            >
              E
            </Link>
            <span className="truncate text-sm font-semibold text-zinc-950">
              {NAV_ITEMS.find((n) => n.id === screen)?.label}
            </span>
            <span className="hidden rounded-full border border-zinc-200 bg-zinc-50 px-2 py-0.5 font-mono text-[10px] text-zinc-600 sm:inline-block">
              {serverUrl}
            </span>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => setPaletteOpen(true)}
              aria-label="Open command palette"
              className="inline-flex h-9 items-center gap-2 rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 text-xs text-zinc-700 hover:border-zinc-300"
            >
              <Search className="h-3 w-3" />
              <span className="hidden sm:inline">Search</span>
              <span className="hidden sm:inline"><KbdHint>Ctrl+K</KbdHint></span>
            </button>
            <StatusBeacon state={connection} onClick={() => void refreshServerState()} />
          </div>
        </header>

        {/* Mobile horizontal nav */}
        <nav aria-label="Primary navigation" className="flex shrink-0 gap-1 overflow-x-auto border-b border-zinc-200 bg-white px-3 py-1.5 lg:hidden">
          {NAV_ITEMS.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setScreen(item.id)}
              aria-current={screen === item.id ? "page" : undefined}
              className={`inline-flex min-h-9 shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium ${
                screen === item.id ? "bg-violet-50 text-violet-900 ring-1 ring-inset ring-violet-200" : "text-zinc-700"
              }`}
            >
              {item.icon}
              {item.label}
            </button>
          ))}
        </nav>

        {/* Content Viewport */}
        <main id="studio-main" tabIndex={-1} className="min-h-0 flex-1 overflow-auto p-4 md:p-5">
          <AnimatePresence mode="wait">
            <motion.div
              key={screen}
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -4 }}
              transition={{ duration: 0.16, ease: ERGO_EASE }}
              className="mx-auto h-full max-w-[1600px]"
            >
              {screen === "dashboard" && (
                <DashboardScreen
                  connection={connection}
                  serverUrl={serverUrl}
                  stats={stats}
                  metrics={metrics}
                  templates={savedQueries}
                  onNavigate={setScreen}
                  onLoadTemplate={(tpl) => {
                    addTab({ title: tpl.title, query: tpl.query });
                    setScreen("query");
                  }}
                  onReconnect={() => void refreshServerState()}
                />
              )}

              {screen === "query" && (
                <QueryScreen
                  tabs={tabs}
                  activeTabId={activeTabId}
                  schema={schema}
                  savedQueries={savedQueries}
                  history={history}
                  maxRenderNodes={maxRenderNodes}
                  onSelectTab={setActiveTabId}
                  onAddTab={addTab}
                  onCloseTab={closeTab}
                  onUpdateTab={updateTab}
                  onExecute={(id) => void runTab(id, "query")}
                  onExplain={(id) => void runTab(id, "explain")}
                  onProfile={(id) => void runTab(id, "profile")}
                  onCancel={(id) => abortMapRef.current.get(id)?.abort()}
                  onSaveQuery={handleSaveQuery}
                  onSelectEntity={(n, e) => {
                    setSelectedNode(n);
                    setSelectedEdge(e);
                    setScreen("explorer");
                  }}
                />
              )}

              {screen === "explorer" && (
                <ExplorerScreen
                  nodes={graphNodes}
                  edges={graphEdges}
                  maxRenderNodes={maxRenderNodes}
                  selectedNode={selectedNode}
                  selectedEdge={selectedEdge}
                  onSelectNode={(n) => {
                    setSelectedNode(n);
                    setSelectedEdge(null);
                  }}
                  onSelectEdge={(e) => {
                    setSelectedEdge(e);
                    setSelectedNode(null);
                  }}
                  onCloseInspector={() => {
                    setSelectedNode(null);
                    setSelectedEdge(null);
                  }}
                  onSaveNode={async (id, props) => {
                    const updated = await client.patchNode(id, props);
                    setGraphNodes((prev) => prev.map((n) => (String(n.id) === String(id) ? updated : n)));
                    setSelectedNode(updated);
                  }}
                  onSaveEdge={async (id, props) => {
                    const updated = await client.patchEdge(id, props);
                    setGraphEdges((prev) => prev.map((e) => (String(e.id) === String(id) ? updated : e)));
                    setSelectedEdge(updated);
                  }}
                  onDeleteNode={async (id, detach) => {
                    await client.deleteNode(id, detach);
                    setGraphNodes((prev) => prev.filter((n) => String(n.id) !== String(id)));
                    setGraphEdges((prev) =>
                      prev.filter((e) => String(e.source) !== String(id) && String(e.target) !== String(id)),
                    );
                    setSelectedNode(null);
                  }}
                  onDeleteEdge={async (id) => {
                    await client.deleteEdge(id);
                    setGraphEdges((prev) => prev.filter((e) => String(e.id) !== String(id)));
                    setSelectedEdge(null);
                  }}
                  onLoadSample={handleLoadSubgraph}
                />
              )}

              {screen === "schema" && (
                <SchemaScreen
                  schema={schema}
                  indexes={indexes}
                  onCreateIndex={async (input) => {
                    await client.createIndex(input);
                    await refreshServerState();
                  }}
                  onDropIndex={async (name) => {
                    await client.dropIndex(name);
                    await refreshServerState();
                  }}
                  onRefresh={() => void refreshServerState()}
                />
              )}

              {screen === "performance" && (
                <PerformanceScreen
                  connection={connection}
                  stats={stats}
                  metrics={metrics}
                  paused={metricsPaused}
                  onTogglePause={() => setMetricsPaused((v) => !v)}
                />
              )}

              {screen === "io" && <IoScreen client={client} />}

              {screen === "transactions" && <TransactionsScreen stats={stats} client={client} />}

              {screen === "algorithms" && (
                <AlgorithmsScreen
                  onRunInStudio={(title, query) => {
                    addTab({ title, query });
                    setScreen("query");
                  }}
                />
              )}

              {screen === "backup" && <BackupScreen client={client} />}

              {screen === "settings" && (
                <SettingsScreen
                  serverUrl={serverUrl}
                  connection={connection}
                  queryTimeoutMs={queryTimeoutMs}
                  maxRenderNodes={maxRenderNodes}
                  onSaveConnection={(url, token) => {
                    saveServerUrl(url);
                    setServerUrl(url);
                    setAuthToken(token);
                  }}
                  onSaveLimits={(t, m) => {
                    saveNumberSetting("queryTimeoutMs", t);
                    saveNumberSetting("maxRenderNodes", m);
                    setQueryTimeoutMs(t);
                    setMaxRenderNodes(m);
                  }}
                  onReconnect={() => void refreshServerState()}
                />
              )}
            </motion.div>
          </AnimatePresence>
        </main>
      </div>

      <CommandPalette
        open={paletteOpen}
        onOpenChange={setPaletteOpen}
        onNavigate={setScreen}
        onRunQuery={() => void runTab(activeTabId, "query")}
        onReconnect={() => void refreshServerState()}
      />
    </div>
  );
}
