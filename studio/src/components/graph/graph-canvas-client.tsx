"use client";

import dynamic from "next/dynamic";

export const GraphExplorerCanvas = dynamic(
  () => import("./graph-explorer-canvas").then((m) => m.GraphExplorerCanvas),
  {
    ssr: false,
    loading: () => (
      <div className="bg-ergo-dots flex h-full min-h-[360px] w-full items-center justify-center rounded-2xl border border-zinc-200 bg-white font-mono text-xs text-zinc-500">
        Initializing WebGL graph canvas…
      </div>
    ),
  },
);
