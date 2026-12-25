import type { QueryLogEntry, SavedQuery } from "./types";

const KEYS = {
  serverUrl: "ergostudio.serverUrl",
  history: "ergostudio.queryHistory",
  saved: "ergostudio.savedQueries",
  queryTimeoutMs: "ergostudio.queryTimeoutMs",
  maxRenderNodes: "ergostudio.maxRenderNodes",
} as const;

export const STARTER_TEMPLATES: SavedQuery[] = [
  {
    id: "tpl-create-alice",
    title: "Create sample Person node",
    category: "Mutations",
    created_at: "template",
    query: `CREATE (p:Person {name: "Alice", age: 24, role: "Engineer"});`,
  },
  {
    id: "tpl-match-filter",
    title: "Filter nodes by property",
    category: "Reads",
    created_at: "template",
    query: `MATCH (p:Person)\nWHERE p.age > 20\nRETURN p.name, p.age\nORDER BY p.age DESC\nLIMIT 25;`,
  },
  {
    id: "tpl-neighbors",
    title: "Multi-hop neighborhood traversal",
    category: "Paths",
    created_at: "template",
    query: `MATCH (a:Person)-[:KNOWS*1..3]->(b:Person)\nWHERE a.name = "Alice"\nRETURN DISTINCT b.name;`,
  },
  {
    id: "tpl-create-index",
    title: "Create secondary property index",
    category: "Schema",
    created_at: "template",
    query: `CREATE INDEX person_name ON :Person(name);`,
  },
  {
    id: "tpl-profile",
    title: "Profile execution plan & timings",
    category: "Diagnostics",
    created_at: "template",
    query: `PROFILE MATCH (p:Person)\nWHERE p.age > 20\nRETURN p.name, p.age;`,
  },
  {
    id: "tpl-pagerank",
    title: "Run PageRank analytics",
    category: "Algorithms",
    created_at: "template",
    query: `CALL ergo.pagerank({\n  iterations: 20,\n  damping: 0.85\n});`,
  },
];

function safeGet(key: string): string | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function safeSet(key: string, value: string): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or private-browsing failures.
  }
}

export function loadServerUrl(fallback: string): string {
  return safeGet(KEYS.serverUrl) || fallback;
}

export function saveServerUrl(url: string): void {
  safeSet(KEYS.serverUrl, url);
}

export function loadHistory(): QueryLogEntry[] {
  const raw = safeGet(KEYS.history);
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.slice(0, 100) : [];
  } catch {
    return [];
  }
}

export function saveHistory(entries: QueryLogEntry[]): void {
  safeSet(KEYS.history, JSON.stringify(entries.slice(0, 100)));
}

export function loadSavedQueries(): SavedQuery[] {
  const raw = safeGet(KEYS.saved);
  if (!raw) return STARTER_TEMPLATES;
  try {
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) && parsed.length > 0 ? parsed : STARTER_TEMPLATES;
  } catch {
    return STARTER_TEMPLATES;
  }
}

export function saveSavedQueries(items: SavedQuery[]): void {
  safeSet(KEYS.saved, JSON.stringify(items));
}

export function loadNumberSetting(key: "queryTimeoutMs" | "maxRenderNodes", fallback: number): number {
  const raw = safeGet(KEYS[key]);
  const n = raw ? Number(raw) : NaN;
  return Number.isFinite(n) && n > 0 ? n : fallback;
}

export function saveNumberSetting(key: "queryTimeoutMs" | "maxRenderNodes", value: number): void {
  safeSet(KEYS[key], String(value));
}
