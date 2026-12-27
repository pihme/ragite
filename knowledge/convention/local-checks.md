---
type: Runbook
title: Local checks CI does not enforce
description: "Format only files you changed, build the featured extension before cargo test, and do not treat a workspace clippy denial as a CI failure."
generated: { by: agent/cli, at: "2026-12-27T13:39:23Z" }
status: stable
---

The binding Rust and SQLite shell is nix develop ./nix/sqlite. make test, which also builds the extension, runs in nix develop ./nix/bindings.

cargo test does not rebuild libragite.so. Build it first with cargo build -p ragite-sqlite --features potion-multilingual-128M. Default features are empty, so a build without that feature has no embedded model. CONTRIBUTING.md shows the build command without the feature; the Makefile is the command CI runs.

cargo fmt --all -- --check fails on existing edition-2024 files under the Nix rustfmt. CI does not run rustfmt. Format only the files you changed, and do not format a whole existing file.

cargo clippy --workspace --all-targets -- -D warnings fails on existing ragite-chunking lints. The coverage job's clippy step is report-only and does not fail CI.

# Related Concepts
- [CI jobs required before ready-for-qa](ci-handover.md): Both constrain what must pass before a pull request is handed to QA.
