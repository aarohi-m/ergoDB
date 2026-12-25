export interface AlgorithmSpec {
  id: string;
  procedure: string;
  label: string;
  category: "Pathfinding" | "Centrality" | "Community" | "Structure" | "Similarity";
  description: string;
  defaultParams: Record<string, unknown>;
}

export const ALGORITHM_CATALOG: AlgorithmSpec[] = [
  {
    id: "pagerank",
    procedure: "ergo.pagerank",
    label: "PageRank",
    category: "Centrality",
    description: "Iterative link-importance ranking with dangling-node mass preservation.",
    defaultParams: { iterations: 20, damping: 0.85 },
  },
  {
    id: "shortestPath",
    procedure: "ergo.shortestPath",
    label: "Shortest Path (BFS)",
    category: "Pathfinding",
    description: "Unweighted minimum-hop path between source and target nodes.",
    defaultParams: { source: 1, target: 42 },
  },
  {
    id: "dijkstra",
    procedure: "ergo.dijkstra",
    label: "Dijkstra Weighted Path",
    category: "Pathfinding",
    description: "Minimum-weight path; explicitly rejects negative edge weights.",
    defaultParams: { source: 1, target: 42, weight: "weight" },
  },
  {
    id: "astar",
    procedure: "ergo.astar",
    label: "A* Pathfinding",
    category: "Pathfinding",
    description: "Heuristic-guided shortest path over weighted edges.",
    defaultParams: { source: 1, target: 42, weight: "weight" },
  },
  {
    id: "wcc",
    procedure: "ergo.wcc",
    label: "Connected Components",
    category: "Community",
    description: "Partitions undirected connectivity components across the snapshot.",
    defaultParams: {},
  },
  {
    id: "scc",
    procedure: "ergo.scc",
    label: "Strongly Connected Components",
    category: "Community",
    description: "Tarjan SCC decomposition over directed relationships.",
    defaultParams: {},
  },
  {
    id: "louvain",
    procedure: "ergo.louvain",
    label: "Louvain Communities",
    category: "Community",
    description: "Modularity-optimizing community detection.",
    defaultParams: { max_iterations: 20 },
  },
  {
    id: "degree",
    procedure: "ergo.degree",
    label: "Degree Centrality",
    category: "Centrality",
    description: "Computes in-degree, out-degree, and total degree per node.",
    defaultParams: { direction: "both" },
  },
  {
    id: "betweenness",
    procedure: "ergo.betweenness",
    label: "Betweenness Centrality",
    category: "Centrality",
    description: "Identifies bridge nodes lying on shortest paths (Brandes).",
    defaultParams: { normalized: true },
  },
  {
    id: "closeness",
    procedure: "ergo.closeness",
    label: "Closeness Centrality",
    category: "Centrality",
    description: "Measures average shortest-path reachability from every node.",
    defaultParams: {},
  },
  {
    id: "cycleDetect",
    procedure: "ergo.cycleDetect",
    label: "Cycle Detection",
    category: "Structure",
    description: "Detects directed cycles and returns sample cycle paths.",
    defaultParams: { limit: 10 },
  },
  {
    id: "toposort",
    procedure: "ergo.toposort",
    label: "Topological Sort",
    category: "Structure",
    description: "Linear ordering of DAG nodes; rejects cyclic graphs explicitly.",
    defaultParams: {},
  },
  {
    id: "triangles",
    procedure: "ergo.triangles",
    label: "Triangle Counting",
    category: "Structure",
    description: "Counts closed 3-node cliques for clustering analysis.",
    defaultParams: {},
  },
  {
    id: "jaccard",
    procedure: "ergo.jaccard",
    label: "Jaccard Similarity",
    category: "Similarity",
    description: "Neighborhood overlap ratio between pairs of nodes.",
    defaultParams: { top_k: 20 },
  },
];

export function formatCallQuery(proc: string, params: Record<string, unknown>): string {
  const entries = Object.entries(params);
  if (entries.length === 0) return `CALL ${proc}();`;
  const body = entries.map(([k, v]) => `  ${k}: ${JSON.stringify(v)}`).join(",\n");
  return `CALL ${proc}({\n${body}\n});`;
}
