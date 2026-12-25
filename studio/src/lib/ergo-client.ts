import type {
  ApiErrorPayload,
  GraphEdge,
  GraphNode,
  HealthResponse,
  IndexInfo,
  QueryResult,
  SchemaResponse,
  ServerStats,
} from "./types";

export const DEFAULT_SERVER_URL = "http://127.0.0.1:7474";

export class ErgoApiError extends Error {
  readonly code: string;
  readonly status: number;
  readonly requestId?: string;
  readonly span?: ApiErrorPayload["span"];

  constructor(payload: ApiErrorPayload, status: number) {
    super(payload.message);
    this.name = "ErgoApiError";
    this.code = payload.code;
    this.status = status;
    this.requestId = payload.request_id;
    this.span = payload.span;
  }

  toPayload(): ApiErrorPayload {
    return {
      code: this.code,
      message: this.message,
      request_id: this.requestId,
      span: this.span,
    };
  }
}

export function normalizeBaseUrl(raw: string): string {
  const trimmed = raw.trim().replace(/\/+$/, "");
  return trimmed || DEFAULT_SERVER_URL;
}

export function toWebSocketUrl(baseUrl: string, path: string): string {
  const clean = normalizeBaseUrl(baseUrl);
  const wsBase = clean.startsWith("https://")
    ? clean.replace(/^https:\/\//, "wss://")
    : clean.replace(/^http:\/\//, "ws://");
  return `${wsBase}${path}`;
}

export class ErgoClient {
  private baseUrl: string;
  private token: string | null;

  constructor(baseUrl: string = DEFAULT_SERVER_URL, token: string | null = null) {
    this.baseUrl = normalizeBaseUrl(baseUrl);
    this.token = token;
  }

  setConfig(baseUrl: string, token: string | null) {
    this.baseUrl = normalizeBaseUrl(baseUrl);
    this.token = token;
  }

  getBaseUrl(): string {
    return this.baseUrl;
  }

  private async request<T>(
    path: string,
    init: RequestInit = {},
    timeoutMs = 15_000,
  ): Promise<T> {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    const mergedSignal = init.signal
      ? AbortSignal.any([init.signal, controller.signal])
      : controller.signal;

    const headers = new Headers(init.headers);
    if (!headers.has("Content-Type") && init.body && !(init.body instanceof FormData)) {
      headers.set("Content-Type", "application/json");
    }
    if (this.token) {
      headers.set("Authorization", `Bearer ${this.token}`);
    }

    try {
      const res = await fetch(`${this.baseUrl}${path}`, {
        ...init,
        headers,
        signal: mergedSignal,
      });
      const reqId = res.headers.get("X-Request-Id") ?? undefined;
      if (!res.ok) {
        let payload: ApiErrorPayload = {
          code: `HTTP_${res.status}`,
          message: res.statusText || "Request failed",
          request_id: reqId,
        };
        try {
          const json = await res.json();
          if (json?.error?.message) {
            payload = {
              code: json.error.code ?? payload.code,
              message: json.error.message,
              request_id: json.error.request_id ?? reqId,
              span: json.error.span,
            };
          }
        } catch {
          // Response body was not JSON; retain HTTP status error.
        }
        throw new ErgoApiError(payload, res.status);
      }
      if (res.status === 204) {
        return undefined as T;
      }
      return (await res.json()) as T;
    } catch (err) {
      if (err instanceof ErgoApiError) throw err;
      if (err instanceof DOMException && err.name === "AbortError") {
        throw new ErgoApiError(
          { code: "CANCELLED", message: "Request was cancelled or timed out." },
          0,
        );
      }
      throw new ErgoApiError(
        {
          code: "UNREACHABLE",
          message: `Cannot reach ErgoDB server at ${this.baseUrl}. Start it with \`ergodb start\`.`,
        },
        0,
      );
    } finally {
      clearTimeout(timer);
    }
  }

  health(signal?: AbortSignal) {
    return this.request<HealthResponse>("/api/v1/health", { signal }, 4_000);
  }

  stats(signal?: AbortSignal) {
    return this.request<ServerStats>("/api/v1/stats", { signal }, 6_000);
  }

  schema(signal?: AbortSignal) {
    return this.request<SchemaResponse>("/api/v1/schema", { signal }, 6_000);
  }

  indexes(signal?: AbortSignal) {
    return this.request<IndexInfo[]>("/api/v1/indexes", { signal }, 6_000);
  }

  createIndex(input: {
    name: string;
    label: string;
    properties: string[];
    kind: IndexInfo["kind"];
    unique: boolean;
  }) {
    return this.request<IndexInfo>("/api/v1/indexes", {
      method: "POST",
      body: JSON.stringify(input),
    });
  }

  dropIndex(name: string) {
    return this.request<void>(`/api/v1/indexes/${encodeURIComponent(name)}`, {
      method: "DELETE",
    });
  }

  query(
    query: string,
    params: Record<string, unknown> = {},
    opts?: { signal?: AbortSignal; timeoutMs?: number; txnId?: string; maxRows?: number },
  ) {
    return this.request<QueryResult>(
      "/api/v1/query",
      {
        method: "POST",
        body: JSON.stringify({
          query,
          params,
          txn_id: opts?.txnId,
          max_rows: opts?.maxRows ?? 1000,
        }),
        signal: opts?.signal,
      },
      opts?.timeoutMs ?? 30_000,
    );
  }

  explain(query: string, params: Record<string, unknown> = {}, signal?: AbortSignal) {
    return this.request<QueryResult>("/api/v1/explain", {
      method: "POST",
      body: JSON.stringify({ query, params }),
      signal,
    });
  }

  profile(query: string, params: Record<string, unknown> = {}, signal?: AbortSignal) {
    return this.request<QueryResult>("/api/v1/profile", {
      method: "POST",
      body: JSON.stringify({ query, params }),
      signal,
    });
  }

  getNode(id: string | number) {
    return this.request<GraphNode>(`/api/v1/nodes/${encodeURIComponent(String(id))}`);
  }

  patchNode(id: string | number, properties: Record<string, unknown>) {
    return this.request<GraphNode>(`/api/v1/nodes/${encodeURIComponent(String(id))}`, {
      method: "PATCH",
      body: JSON.stringify({ properties }),
    });
  }

  deleteNode(id: string | number, detach = true) {
    return this.request<void>(
      `/api/v1/nodes/${encodeURIComponent(String(id))}?detach=${detach ? "true" : "false"}`,
      { method: "DELETE" },
    );
  }

  patchEdge(id: string | number, properties: Record<string, unknown>) {
    return this.request<GraphEdge>(`/api/v1/edges/${encodeURIComponent(String(id))}`, {
      method: "PATCH",
      body: JSON.stringify({ properties }),
    });
  }

  deleteEdge(id: string | number) {
    return this.request<void>(`/api/v1/edges/${encodeURIComponent(String(id))}`, {
      method: "DELETE",
    });
  }

  beginTransaction(readOnly = false) {
    return this.request<{ txn_id: string }>("/api/v1/transactions", {
      method: "POST",
      body: JSON.stringify({ read_only: readOnly }),
    });
  }

  commitTransaction(txnId: string) {
    return this.request<void>(`/api/v1/transactions/${encodeURIComponent(txnId)}/commit`, {
      method: "POST",
    });
  }

  rollbackTransaction(txnId: string) {
    return this.request<void>(`/api/v1/transactions/${encodeURIComponent(txnId)}/rollback`, {
      method: "POST",
    });
  }

  importData(format: string, file: File, batchSize: number, skipDuplicates: boolean) {
    const form = new FormData();
    form.append("file", file);
    form.append("format", format);
    form.append("batch_size", String(batchSize));
    form.append("skip_duplicates", String(skipDuplicates));
    return this.request<{ imported_nodes: number; imported_edges: number; errors: string[] }>(
      "/api/v1/import",
      { method: "POST", body: form },
      120_000,
    );
  }

  exportUrl(format: string): string {
    return `${this.baseUrl}/api/v1/export?format=${encodeURIComponent(format)}`;
  }

  triggerBackup(outputDir: string) {
    return this.request<{ backup_path: string; bytes: number; checksum?: string }>(
      "/api/v1/backup",
      { method: "POST", body: JSON.stringify({ output: outputDir }) },
      120_000,
    );
  }

  triggerRestore(backupPath: string) {
    return this.request<{ ok: boolean; message: string }>(
      "/api/v1/restore",
      { method: "POST", body: JSON.stringify({ path: backupPath }) },
      120_000,
    );
  }
}
