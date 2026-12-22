# ErgoQL Language Reference (Draft — Phase 4)

> **Status:** Design specification. ErgoQL is an original declarative graph query language inspired by Cypher and graph query standards. ErgoDB does **not** claim full Cypher compatibility.

## Compilation Pipeline

```text
Query String
  -> Lexer (with byte spans, 1-based line/column)
  -> Parser (recursive-descent + Pratt expressions)
  -> Abstract Syntax Tree (AST)
  -> Semantic Analyzer (scopes, types, schema, procedure checks)
  -> Logical Query Plan
  -> Cost-Based Optimizer (constant folding, pushdown, index selection, join ordering)
  -> Physical Query Plan
  -> Pull-Based Execution Engine (cancellation + memory budget + PROFILE counters)
  -> Query Results
```

## Planned Core Syntax

```ergoql
-- Create nodes
CREATE (p:Person {name: "Alice", age: 24});

-- Filter and project
MATCH (p:Person)
WHERE p.age > 20
RETURN p.name, p.age;

-- Create relationships
MATCH (a:Person), (b:Person)
WHERE a.name = "Alice" AND b.name = "Bob"
CREATE (a)-[:KNOWS {since: 2024}]->(b);

-- Pattern matching
MATCH (a:Person)-[:KNOWS]->(b:Person)
RETURN a.name, b.name;

-- Update properties
MATCH (p:Person {name: "Alice"})
SET p.age = 25;

-- Detach delete (removes incident edges safely, including self-loops & parallel edges)
MATCH (p:Person {name: "Alice"})
DETACH DELETE p;

-- Variable-length path (bounded by max_path_hops safety limit)
MATCH (a:Person)-[:KNOWS*1..3]->(b:Person)
RETURN DISTINCT b.name;

-- Secondary index DDL
CREATE INDEX person_name ON :Person(name);
```

## Progressive Clauses & Expressions

- **Clauses:** `CREATE`, `MATCH`, `OPTIONAL MATCH`, `MERGE` (`ON CREATE SET` / `ON MATCH SET`), `SET`, `REMOVE`, `DELETE`, `DETACH DELETE`, `WHERE`, `RETURN` (`DISTINCT`, aliases), `ORDER BY` (`ASC`/`DESC`), `SKIP`, `LIMIT`, `WITH`, `UNWIND`, `UNION` / `UNION ALL`.
- **Paths:** directed `->` / `<-`, undirected `-`, bounded variable length `[:TYPE*min..max]`, `shortestPath(...)`, `allShortestPaths(...)`.
- **Aggregations:** `COUNT`, `SUM`, `AVG`, `MIN`, `MAX`, `COLLECT`.
- **Expressions:** boolean operators (`AND`, `OR`, `NOT`, `XOR`) with three-valued `NULL` logic, comparisons (`=`, `<>`, `<`, `<=`, `>`, `>=`), `IS NULL` / `IS NOT NULL`, `IN`, `STARTS WITH`, `ENDS WITH`, `CONTAINS`, arithmetic (`+`, `-`, `*`, `/`, `%`), property access, list/map/vector literals, parameters (`$param`).
- **DDL & Introspection:** `CREATE [UNIQUE] INDEX`, `DROP INDEX`, `SHOW INDEXES`, `SHOW CONSTRAINTS`, `SHOW SCHEMA`.
- **Transactions:** `BEGIN`, `COMMIT`, `ROLLBACK`.
- **Diagnostics:** `EXPLAIN <query>`, `PROFILE <query>`.
- **Procedures (Phase 7/8):** `CALL ergo.pagerank({iterations: 20, damping: 0.85});`, `CALL ergo.shortestPath({source: 1, target: 42});`, `CALL ergo.fts.search(...)`, `CALL ergo.vector.search(...)`.
- **Temporal (Phase 8):** `MATCH (n:Person) AS OF "2026-01-01T00:00:00Z" RETURN n;`.

## Native Value Types

`NULL`, `BOOLEAN`, `INTEGER` (`i64`), `FLOAT` (`f64` with deterministic total ordering: `-0.0 == +0.0`, canonical `NaN`), `STRING`, `BYTES`, `DATE`, `DATETIME` (UTC), `DURATION`, `LIST`, `MAP`, `VECTOR` (`f32[]`).

## Parser Error Diagnostics

Errors include byte span, 1-based line and column, caret underline snippet, expected token set, and structured error code so ErgoShell and ErgoStudio Monaco markers share identical diagnostic metadata.

## Grammar Overview (EBNF Sketch)

```ebnf
statement     = [ "EXPLAIN" | "PROFILE" ] ( txn_stmt | ddl_stmt | show_stmt | query_union ) [ ";" ] ;
txn_stmt      = "BEGIN" | "COMMIT" | "ROLLBACK" ;
ddl_stmt      = "CREATE" [ "UNIQUE" ] "INDEX" ident "ON" ":" ident "(" ident { "," ident } ")"
              | "DROP" "INDEX" ident ;
show_stmt     = "SHOW" ( "INDEXES" | "CONSTRAINTS" | "SCHEMA" ) ;
query_union   = single_query { "UNION" [ "ALL" ] single_query } ;
single_query  = { clause } [ return_clause ] ;
clause        = match_clause | create_clause | merge_clause | set_clause | remove_clause
              | delete_clause | with_clause | unwind_clause | call_clause ;
match_clause  = [ "OPTIONAL" ] "MATCH" pattern_list [ "AS" "OF" string_lit ] [ "WHERE" expr ] ;
return_clause = "RETURN" [ "DISTINCT" ] projection_list
                [ "ORDER" "BY" sort_item { "," sort_item } ]
                [ "SKIP" expr ] [ "LIMIT" expr ] ;
```
