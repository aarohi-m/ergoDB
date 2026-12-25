"use client";

import dynamic from "next/dynamic";
import { useEffect, useRef } from "react";
import type * as Monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
import type { ApiErrorPayload } from "@/lib/types";

const MonacoEditor = dynamic(() => import("@monaco-editor/react"), {
  ssr: false,
  loading: () => (
    <div className="flex h-full w-full items-center justify-center bg-white font-mono text-xs text-zinc-500">
      Loading ErgoQL editor…
    </div>
  ),
});

let loaderConfigured = false;
function ensureLocalMonaco() {
  if (loaderConfigured || typeof window === "undefined") return;
  loader.config({ paths: { vs: "/monaco/vs" } });
  loaderConfigured = true;
}

function registerErgoQL(monaco: typeof Monaco) {
  if (!monaco.languages.getLanguages().some((l) => l.id === "ergoql")) {
    monaco.languages.register({ id: "ergoql" });
    monaco.languages.setMonarchTokensProvider("ergoql", {
      ignoreCase: true,
      keywords: [
        "MATCH", "OPTIONAL", "WHERE", "RETURN", "DISTINCT", "CREATE", "MERGE",
        "SET", "REMOVE", "DELETE", "DETACH", "WITH", "UNWIND", "UNION", "ALL",
        "ORDER", "BY", "ASC", "DESC", "SKIP", "LIMIT", "AND", "OR", "NOT", "XOR",
        "IS", "NULL", "IN", "STARTS", "ENDS", "CONTAINS", "AS", "OF", "BEGIN",
        "COMMIT", "ROLLBACK", "EXPLAIN", "PROFILE", "CALL", "YIELD", "INDEX",
        "ON", "DROP", "SHOW", "UNIQUE", "CONSTRAINTS", "INDEXES", "SCHEMA",
        "TRUE", "FALSE", "TRACE", "WHY", "BRANCH", "DIFF", "SIMULATE",
      ],
      tokenizer: {
        root: [
          [/--.*$/, "comment"],
          [/"([^"\\]|\\.)*"/, "string"],
          [/'([^'\\]|\\.)*'/, "string"],
          [/\$[a-zA-Z_]\w*/, "variable"],
          [/:\s*[a-zA-Z_]\w*/, "type"],
          [/\b\d+(\.\d+)?\b/, "number"],
          [/[{}()\[\],.:;]/, "delimiter"],
          [/[=<>!+\-*/%]+/, "operator"],
          [/[a-zA-Z_]\w*/, { cases: { "@keywords": "keyword", "@default": "identifier" } }],
        ],
      },
    });
    monaco.languages.registerCompletionItemProvider("ergoql", {
      provideCompletionItems(model, position) {
        const word = model.getWordUntilPosition(position);
        const range = {
          startLineNumber: position.lineNumber,
          endLineNumber: position.lineNumber,
          startColumn: word.startColumn,
          endColumn: word.endColumn,
        };
        const keywords = [
          "MATCH", "OPTIONAL MATCH", "WHERE", "RETURN", "DISTINCT", "CREATE",
          "MERGE", "SET", "REMOVE", "DELETE", "DETACH DELETE", "ORDER BY",
          "SKIP", "LIMIT", "WITH", "UNWIND", "UNION", "EXPLAIN", "PROFILE",
          "BEGIN", "COMMIT", "ROLLBACK", "CREATE INDEX", "SHOW SCHEMA",
          "SHOW INDEXES", "CALL ergo.pagerank", "CALL ergo.shortestPath",
        ];
        return {
          suggestions: keywords.map((kw) => ({
            label: kw,
            kind: monaco.languages.CompletionItemKind.Keyword,
            insertText: kw,
            range,
          })),
        };
      },
    });
  }

  monaco.editor.defineTheme("ergo-light", {
    base: "vs",
    inherit: true,
    rules: [
      { token: "keyword", foreground: "6d28d9", fontStyle: "bold" },
      { token: "type", foreground: "0284c7", fontStyle: "bold" },
      { token: "string", foreground: "047857" },
      { token: "number", foreground: "b45309" },
      { token: "variable", foreground: "be123c" },
      { token: "comment", foreground: "71717a", fontStyle: "italic" },
      { token: "operator", foreground: "0a0a0b" },
    ],
    colors: {
      "editor.background": "#ffffff",
      "editor.foreground": "#0a0a0b",
      "editor.lineHighlightBackground": "#f4f4f5",
      "editor.selectionBackground": "#6d28d924",
      "editorLineNumber.foreground": "#71717a",
      "editorLineNumber.activeForeground": "#0a0a0b",
      "editorCursor.foreground": "#6d28d9",
      "editorGutter.background": "#fafafa",
    },
  });
  monaco.editor.setTheme("ergo-light");
}

function utf8ByteOffsetToUtf16(text: string, targetByte: number): number {
  const encoder = new TextEncoder();
  let bytes = 0;
  let utf16 = 0;
  for (const ch of text) {
    if (bytes >= targetByte) break;
    bytes += encoder.encode(ch).length;
    utf16 += ch.length;
  }
  return utf16;
}

export function ErgoQLEditor({
  value,
  onChange,
  onExecute,
  error,
}: {
  value: string;
  onChange: (next: string) => void;
  onExecute: () => void;
  error: ApiErrorPayload | null;
}) {
  ensureLocalMonaco();
  const monacoRef = useRef<typeof Monaco | null>(null);
  const editorRef = useRef<Monaco.editor.IStandaloneCodeEditor | null>(null);
  const onExecuteRef = useRef(onExecute);
  onExecuteRef.current = onExecute;

  useEffect(() => {
    const monaco = monacoRef.current;
    const editor = editorRef.current;
    if (!monaco || !editor) return;
    const model = editor.getModel();
    if (!model) return;
    if (!error?.span) {
      monaco.editor.setModelMarkers(model, "ergoql", []);
      return;
    }
    const source = model.getValue();
    const startOffset = utf8ByteOffsetToUtf16(source, error.span.start);
    const endOffset = Math.max(startOffset + 1, utf8ByteOffsetToUtf16(source, error.span.end));
    const startPos = model.getPositionAt(startOffset);
    const endPos = model.getPositionAt(endOffset);
    monaco.editor.setModelMarkers(model, "ergoql", [
      {
        severity: monaco.MarkerSeverity.Error,
        message: error.message,
        startLineNumber: startPos.lineNumber,
        startColumn: startPos.column,
        endLineNumber: endPos.lineNumber,
        endColumn: endPos.column,
      },
    ]);
  }, [error, value]);

  return (
    <div className="h-full min-h-[160px] w-full overflow-hidden bg-white">
      <MonacoEditor
        height="100%"
        language="ergoql"
        theme="ergo-light"
        value={value}
        onChange={(v) => onChange(v ?? "")}
        beforeMount={registerErgoQL}
        onMount={(editor, monaco) => {
          editorRef.current = editor;
          monacoRef.current = monaco;
          editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => {
            onExecuteRef.current();
          });
        }}
        options={{
          fontFamily: "var(--font-geist-mono), ui-monospace, Consolas, monospace",
          fontSize: 13,
          lineHeight: 22,
          minimap: { enabled: false },
          scrollBeyondLastLine: false,
          padding: { top: 14, bottom: 14 },
          automaticLayout: true,
          tabSize: 2,
          wordWrap: "on",
          renderLineHighlight: "line",
          smoothScrolling: true,
        }}
      />
    </div>
  );
}
