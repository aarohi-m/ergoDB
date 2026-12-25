"use client";

import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { Badge } from "@/components/ui/primitives";

function renderCell(val: unknown) {
  if (val === null || val === undefined) {
    return <span className="font-mono text-[11px] italic text-zinc-400">NULL</span>;
  }
  if (typeof val === "boolean") {
    return <Badge tone={val ? "emerald" : "rose"}>{String(val)}</Badge>;
  }
  if (typeof val === "number") {
    return <span className="font-mono text-xs tabular-nums text-zinc-900">{val}</span>;
  }
  if (typeof val === "string") {
    return <span className="font-mono text-xs text-zinc-800">{val}</span>;
  }
  const str = JSON.stringify(val);
  return (
    <span className="block max-w-[340px] truncate font-mono text-[11px] text-zinc-600" title={str}>
      {str}
    </span>
  );
}

export function ResultTable({
  columns,
  rows,
}: {
  columns: string[];
  rows: unknown[][];
}) {
  const [sortCol, setSortCol] = useState<number | null>(null);
  const [asc, setAsc] = useState(true);

  const sortedRows = useMemo(() => {
    if (sortCol === null) return rows;
    return [...rows].sort((a, b) => {
      const av = a[sortCol];
      const bv = b[sortCol];
      if (av === bv) return 0;
      if (av === null || av === undefined) return 1;
      if (bv === null || bv === undefined) return -1;
      const cmp =
        typeof av === "number" && typeof bv === "number"
          ? av - bv
          : String(av).localeCompare(String(bv));
      return asc ? cmp : -cmp;
    });
  }, [rows, sortCol, asc]);

  if (columns.length === 0) {
    return (
      <div className="flex h-full items-center justify-center p-6 text-xs text-zinc-500">
        Query returned zero columns.
      </div>
    );
  }

  return (
    <div className="h-full w-full overflow-auto bg-white">
      <table className="w-full border-collapse text-left">
        <thead className="sticky top-0 z-10 bg-zinc-50/95 backdrop-blur-md">
          <tr>
            <th className="w-10 border-b border-zinc-200 px-3 py-2 font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-500">
              #
            </th>
            {columns.map((col, idx) => (
              <th
                key={col}
                className="border-b border-zinc-200 px-3 py-2 text-[11px] font-semibold uppercase tracking-wider text-zinc-700"
              >
                <button
                  type="button"
                  onClick={() => {
                    if (sortCol === idx) {
                      setAsc((v) => !v);
                    } else {
                      setSortCol(idx);
                      setAsc(true);
                    }
                  }}
                  className="inline-flex items-center gap-1 hover:text-zinc-950"
                >
                  {col}
                  {sortCol === idx &&
                    (asc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {sortedRows.slice(0, 500).map((row, rIdx) => (
            <tr key={rIdx} className="border-b border-zinc-100 transition-colors hover:bg-zinc-50/80">
              <td className="px-3 py-2 font-mono text-[10px] tabular-nums text-zinc-400">
                {rIdx + 1}
              </td>
              {columns.map((_, cIdx) => (
                <td key={cIdx} className="px-3 py-2 align-top">
                  {renderCell(row[cIdx])}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      {sortedRows.length > 500 && (
        <div className="border-t border-zinc-200 bg-amber-50 px-3 py-2 text-[11px] text-amber-800">
          Showing first 500 of {sortedRows.length.toLocaleString()} rows. Use LIMIT/SKIP to page results.
        </div>
      )}
    </div>
  );
}
