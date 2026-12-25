export type StudioScreen =
  | "dashboard"
  | "query"
  | "explorer"
  | "schema"
  | "performance"
  | "io"
  | "transactions"
  | "algorithms"
  | "backup"
  | "settings";

export type ConnectionState = "live" | "connecting" | "offline";

export type VisualNodeState =
  | "default"
  | "selected"
  | "visited"
  | "rejected"
  | "added"
  | "removed"
  | "modified"
  | "violating"
  | "simulated";

export interface SourceSpan {
  start: number;
  end: number;
  line: number;
  column: number;
}

export interface ApiErrorPayload {
  code: string;
  message: string;
  request_id?: string;
  span?: SourceSpan;
}

export interface HealthResponse {
  status: string;
  version?: string;
  engine_mode?: string;
  uptime_seconds?: number;
}

export interface BufferPoolStats {
  capacity_pages: number;
  resident_pages: number;
  dirty_pages: number;
  hits: number;
  misses: number;
  evictions: number;
  flushes: number;
}

export interface TxnStats {
  active_txns: number;
  committed_txns: number;
  aborted_txns: number;
  conflict_aborts: number;
  timeout_aborts: number;
  last_commit_ts: number;
  last_lsn: number;
  last_checkpoint_lsn: number;
  bytes_since_checkpoint: number;
  wal_segments: number;
}

export interface ServerStats {
  node_count: number;
  edge_count: number;
  label_count?: number;
  rel_type_count?: number;
  prop_key_count?: number;
  disk_bytes?: number;
  memory_bytes?: number;
  qps?: number;
  latency_p50_ms?: number;
  latency_p95_ms?: number;
  latency_p99_ms?: number;
  buffer_pool?: BufferPoolStats;
  transactions?: TxnStats;
}

export interface GraphNode {
  id: number | string;
  labels: string[];
  properties: Record<string, unknown>;
  state?: VisualNodeState;
}

export interface GraphEdge {
  id: number | string;
  source: number | string;
  target: number | string;
  type: string;
  weight?: number | null;
  properties: Record<string, unknown>;
  state?: VisualNodeState;
}

export interface PlanNode {
  operator: string;
  estimated_rows?: number;
  actual_rows?: number;
  duration_ms?: number;
  index_used?: string;
  detail?: string;
  storage_reads?: number;
  children?: PlanNode[];
}

export interface QueryResult {
  columns: string[];
  rows: unknown[][];
  nodes?: GraphNode[];
  edges?: GraphEdge[];
  total_nodes?: number;
  total_edges?: number;
  duration_ms?: number;
  plan?: PlanNode;
  request_id?: string;
  truncated?: boolean;
}

export interface IndexInfo {
  name: string;
  label: string;
  properties: string[];
  kind: "hash" | "btree" | "composite" | "vertex_centric" | "full_text" | "vector";
  unique: boolean;
  entry_count?: number;
}

export interface ConstraintInfo {
  name: string;
  type: string;
  label: string;
  properties: string[];
}

export interface SchemaResponse {
  labels: Record<string, number> | string[];
  rel_types: Record<string, number> | string[];
  prop_keys: string[];
  indexes?: IndexInfo[];
  constraints?: ConstraintInfo[];
}

export interface MetricsTick {
  ts: string;
  qps: number;
  latency_p50_ms: number;
  latency_p95_ms: number;
  latency_p99_ms: number;
  buffer_hit_rate: number;
  memory_mb: number;
  active_txns: number;
  node_count: number;
  edge_count: number;
}

export interface QueryLogEntry {
  id: string;
  query: string;
  params: string;
  status: "ok" | "error" | "info";
  duration_ms?: number;
  row_count?: number;
  message?: string;
  timestamp: string;
}

export interface SavedQuery {
  id: string;
  title: string;
  query: string;
  category: string;
  created_at: string;
}

export interface QueryTab {
  id: string;
  title: string;
  query: string;
  params: string;
  result: QueryResult | null;
  error: ApiErrorPayload | null;
  running: boolean;
}
