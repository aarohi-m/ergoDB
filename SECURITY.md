# Security Policy

> **Status:** Pre-alpha (Phase 1 configuration and documentation only). Security controls described below are architectural requirements scheduled for Phase 5 (network defaults/limits) and Phase 7 (Argon2id, RBAC, TLS, audit logs).

## Planned Security Controls

- **Loopback-only by default:** Server binds to `127.0.0.1:7474` and ErgoStudio to `127.0.0.1:7475`. Non-loopback binding requires authentication enabled.
- **Authentication:** Password hashing with **Argon2id** (per-user CSPRNG salt). Session tokens generated with a CSPRNG, stored hashed, and bounded by TTL with explicit revocation.
- **Authorization (RBAC):** Three roles enforced uniformly across REST, WebSocket, import/export, backup/restore, and administrative commands:
  - `ReadOnly`: read queries, `EXPLAIN`/`PROFILE` on read-only plans, schema/stats inspection.
  - `Writer`: `ReadOnly` plus data mutations, transactions, and permitted imports.
  - `Admin`: `Writer` plus DDL/index management, backup/restore, checkpoint/compaction, user/role administration, and audit inspection.
- **Transport & Web Protection:** Optional TLS via `rustls` (feature-gated `tls`), strict CORS origin allowlists, request body size caps, connection limits, and token-bucket rate limiting.
- **Resource Limits:** Query timeouts, soft memory budgets, maximum variable-length path hop caps, maximum WAL frame payload limits, and cooperative cancellation.
- **Audit Logging & Redaction:** Structured audit events for authentication, authorization failures, DDL, backup/restore, and admin operations. Sensitive values (passwords, bearer tokens, session cookies, and flagged properties) are redacted before logging.
- **Secret Hygiene:** No hardcoded production credentials, API keys, or TLS keys in source control. Use environment variables or untracked config files.

## Reporting a Vulnerability

If you discover a security issue in ErgoDB, please do **not** open a public issue containing exploit details. Contact the repository maintainers privately via GitHub Security Advisories on `https://github.com/aarohi-m/ergoDB` once enabled, or reach out directly to the repository owner with:

- Affected component and version/commit
- Reproduction steps or proof of concept
- Impact assessment (data exposure, corruption, DoS, privilege escalation)
