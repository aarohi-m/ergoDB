# Contributing to ErgoDB

Thank you for contributing to ErgoDB. This repository prioritizes **correctness, durability, and honesty of guarantees** over feature count.

## Toolchain Requirements

- **Rust:** stable (`1.89.0+` for edition 2024 and `std::fs::File::try_lock()`; audited on `1.97.1`)
- **Rust components:** `rustfmt`, `clippy`
- **Node.js:** `22.x` (required only for `studio/` frontend work starting in Phase 6)
- **Docker:** optional, used for container builds and Linux `cargo-fuzz` runs

## Repository Conventions

1. **No external database wrappers:** ErgoDB must remain a standalone engine.
2. **Runtime-agnostic core:** Crates `ergo-core` through `ergo-algorithms` must remain synchronous and free of Tokio, Axum, Ratatui, and frontend dependencies.
3. **No speculative `unsafe`:** Workspace lints will forbid `unsafe_code` unless a narrowly scoped, benchmark-proven exception is explicitly approved and documented with a `SAFETY:` comment.
4. **No fabricated output:** Never commit mock query results, hardcoded dashboard metrics, or invented benchmark numbers.
5. **No secrets:** Never commit passwords, tokens, API keys, TLS private keys, or `.env` files.
6. **Git safety:** Never perform destructive Git operations or push to remotes without explicit approval.

## Verification Gates

Once Cargo crates exist (Phase 2 onward), every phase and pull request must pass:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

Starting in Phase 6 (`studio/`), also run:

```powershell
npm run lint
npx tsc --noEmit
npm run build
npx playwright test
```

On Linux/macOS or Docker CI (Phase 3+ fuzzing):

```bash
cargo +nightly fuzz run fuzz_ergoql_parser -- -runs=10000
cargo +nightly fuzz run fuzz_wal_decoder -- -runs=10000
cargo +nightly fuzz run fuzz_page_codec -- -runs=10000
```

## Configuration & Docs

- Formatting rules: [rustfmt.toml](rustfmt.toml)
- Linting rules: [clippy.toml](clippy.toml)
- Runtime configuration template: [ergodb.example.toml](ergodb.example.toml)
- Architecture overview: [ARCHITECTURE.md](ARCHITECTURE.md)
- Phase checklist: [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md)
