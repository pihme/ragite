# RAGite design notes

This document captures technical concepts and decisions about RAGite's shape. Normative requirements live in [SPEC.md](SPEC.md); Hausteich's derived requirements live in [requirements/hausteich.md](requirements/hausteich.md). The shape decisions from 2026-12-25 are recorded in [SPEC.md](SPEC.md) as `REQ-125` through `REQ-138`.

## Current code shape

The repository still has the old layout: `crates/ragite-core` and `crates/ragite-sqlite`, the SQLite extension only, one model per build, and no `ragite-chunking` or `ragite-models` crates. The target shape below is not implemented yet.

## Target shape

- **Artifacts.** Two artifacts over one shared engine: `ragite-sqlite` is the loadable SQLite extension exposing the SQL virtual table; `ragite` is the Rust library for hosts that own SQLite.
- **Crates.** `ragite-chunking` holds chunk types, the chunker contract and built-in cutters. `ragite` holds storage, search, format handling and the Rust API. `ragite-models` holds opt-in built-in embedding models. `ragite-sqlite` is the extension cdylib. `ragite-core` is removed.
- **SQLite ownership.** The host bundles SQLite and owns the connection and transaction. Ragite never opens a database file, never bundles a second SQLite copy, and never commits or rolls back on its own. The host can create its own tables on the same connection and join them with Ragite tables. The extension keeps the SQL virtual table; the Rust library exposes a Rust API.
- **Chunking.** Built-in formats are `text/plain`, `text/markdown`, `text/html` and `application/vnd.docling.document+json`. The Rust library accepts registered chunkers for new MIME types; the extension accepts only the built-in formats. The caller may supply pre-cut chunks, whose boundaries, offsets, heading paths and metadata are kept as supplied.
- **Models and embeddings.** A model is bound to a table through a model descriptor: model id, dimension and cosine cutoff. Cosine is the fixed metric for now. The descriptor is immutable table metadata; the engine needs no model code to store or search caller-supplied embeddings. A database may hold several tables with different descriptors.
- **Built-in models.** Built-in models live in `ragite-models` as optional dependencies with one Cargo feature per model. No model code or weights are compiled or linked unless selected. Built-in models are not loaded from a path or URL at run time. The SQLite extension stays built-in only in the first cut.
- **Write path.** The Rust library separates ingestion into prepare/chunk, embed outside SQLite and store. The caller may compute embeddings locally or remotely and then store content, chunks, embeddings and the model descriptor in the host's transaction. Ragite makes no network calls during store. The SQLite extension keeps its built-in `INSERT`/`UPDATE` behavior for built-in models.
- **Query input.** Search takes optional `query_text` and optional `query_embedding` as one value carrying the model id and vector. The embedding's model id must match the table's descriptor. A table with a caller-supplied model requires an embedding; a table with a built-in model can compute one from text. Vector-only search is allowed.
- **Storage and search.** One SQLite file holds documents, chunks, vectors and full-text rows. Search is hybrid vector plus FTS5 with Reciprocal Rank Fusion; FTS5 uses `unicode61` without stemming; vector search uses sqlite-vec with cosine distance. Searches see committed state only, with WAL mode and multiple writers.
- **Earlier issues.** The earlier shapes in RAGite issues #117 and #156 are superseded by these decisions.

## Decisions

| Date | Decision | Status | Reference |
| --- | --- | --- | --- |
| 2026-12-25 | Hausteich requirements are copied into RAGite's spec as REQ-106 through REQ-124 and marked do not reopen. | recorded | [requirements/hausteich.md](requirements/hausteich.md), [SPEC.md](SPEC.md) |
| 2026-12-25 | Keep the loadable SQLite extension and add a separate Rust library artifact for host-controlled chunkers, MIME types and embeddings. | recorded | REQ-125, REQ-138 |
| 2026-12-25 | The host bundles SQLite and owns the connection and transaction; Ragite uses that context and never commits or rolls back. | recorded | REQ-126 |
| 2026-12-25 | Chunkers and built-in cutters live in `ragite-chunking`; the old `ragite-core` crate is removed. | recorded | REQ-125, REQ-127, REQ-128 |
| 2026-12-25 | A table has one model descriptor (id, dimension, cosine cutoff); the engine needs no model code. | recorded | REQ-130, REQ-132 |
| 2026-12-25 | Built-in models live in one `ragite-models` crate with one Cargo feature per model and are opt-in. | recorded | REQ-130 |
| 2026-12-25 | The Rust library separates prepare, embed and store; remote embedding happens outside SQLite. | recorded | REQ-136 |
| 2026-12-25 | The SQLite extension stays built-in only in the first cut. | recorded | REQ-138 |
| 2026-12-25 | Query input uses optional `query_text` and optional `query_embedding` carrying model id and vector together. | recorded | REQ-137 |
| 2026-12-25 | Earlier shapes in RAGite issues #117 and #156 are superseded. | recorded | owner discussion |

## Implementation details

The shape is settled. Exact Rust function names and signatures, module layout inside `ragite`, and model calibration remain implementation details rather than shape questions.
