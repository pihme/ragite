# RAGite design notes

This document captures technical concepts and decisions about RAGite's shape. Normative requirements live in [SPEC.md](SPEC.md); Hausteich's derived requirements live in [requirements/hausteich.md](requirements/hausteich.md). The shape decisions from 2026-12-25 are recorded in [SPEC.md](SPEC.md) as `REQ-125` through `REQ-138`.

## Current code shape

The repository still has the old layout: `crates/ragite-core` and `crates/ragite-sqlite`, the SQLite extension only, one model per build, and no `ragite-chunking` or `ragite-models` crates. The target shape below is not implemented yet.

## Target shape

- **Artifacts.** Two artifacts over one shared engine: `ragite-sqlite` is the loadable SQLite extension exposing the SQL virtual table; `ragite` is the Rust library for hosts that own SQLite.
- **Crates.** `ragite-chunking` holds chunk types, the chunker contract and built-in cutters. `ragite-embedding` holds the embedder trait, role and model descriptor types. `ragite` holds storage, search, format handling and the Rust API. `ragite-models` holds opt-in built-in embedding models. `ragite-sqlite` is the extension cdylib. `ragite-core` is removed.
- **SQLite ownership.** The host bundles SQLite and owns the connection and transaction. Ragite never opens a database file, never bundles a second SQLite copy, and never commits or rolls back on its own. The host can create its own tables on the same connection and join them with Ragite tables. The extension keeps the SQL virtual table; the Rust library exposes a Rust API.
- **Chunking.** Built-in formats are `text/plain`, `text/markdown`, `text/html` and `application/vnd.docling.document+json`. The Rust library accepts registered chunkers for new MIME types; the extension accepts only the built-in formats. The caller may supply pre-cut chunks, whose boundaries, offsets, heading paths and metadata are kept as supplied. `ragite-chunking` defines `Chunk`, `ChunkContext` and `Chunker`; the registry lives in a host-created `ragite` context object, not in the database; the engine prepends the item title as the outermost heading path.
- **Models and embeddings.** A model is bound to a table through a model descriptor: model id, dimension and cosine cutoff. Cosine is the fixed metric for now. The descriptor is immutable table metadata; the engine needs no model code to store or search caller-supplied embeddings. A database may hold several tables with different descriptors.
- **Built-in models.** Built-in models live in `ragite-models` as optional dependencies with one Cargo feature per model. No model code or weights are compiled or linked unless selected. Built-in models are not loaded from a path or URL at run time. The SQLite extension stays built-in only in the first cut and has no default model feature; release and CI builds select a model feature explicitly. `ragite` and `ragite-models` both depend on `ragite-embedding` and not on each other.
- **Write path.** The Rust library separates ingestion into prepare/chunk, embed outside SQLite and store. The caller may compute embeddings locally or remotely and then store content, chunks, embeddings and the model descriptor in the host's transaction. Ragite makes no network calls during store. The SQLite extension keeps its built-in `INSERT`/`UPDATE` behavior for built-in models.
- **Query input.** Search takes optional `query_text` and optional `query_embedding` as one value carrying the model id and vector. The embedding's model id must match the table's descriptor. A table with a caller-supplied model requires an embedding; a table with a built-in model can compute one from text. Vector-only search is allowed. Pre-ranking filters are supplied as a caller SQL candidate query or predicate with bound parameters returning `doc_id`; the engine uses that candidate set for both rankings before the depth cut.
- **Storage and search.** One SQLite file holds documents, chunks, vectors and full-text rows. The Rust library uses the same ordinary storage tables directly through the host connection; the SQLite extension adds the virtual table on top. Each Table has a per-table `<name>_meta` table holding its model descriptor. Search is hybrid vector plus FTS5 with Reciprocal Rank Fusion; FTS5 uses `unicode61` without stemming; vector search uses sqlite-vec with cosine distance. WAL mode allows concurrent readers with one write transaction; write transactions serialize, several writer connections may retry on busy, and searches see committed state only.
- **Search results.** The Rust library exposes both surfaces: chunk-level hits with `doc_id`, `chunk_id`, `score`, `source`, chunk text, `start`, `end`, `heading_path` and `meta_json`; and document-level hits with the best chunk score and best passages, grouped by `doc_id`.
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
| 2026-12-25 | `ragite-chunking` defines `Chunk`, `ChunkContext` and `Chunker`; the registry is a host-created `ragite` context; the engine prepends the item title centrally. | recorded | REQ-127, REQ-128, REQ-133 |
| 2026-12-25 | Rust search takes a caller SQL candidate query/predicate with bound parameters returning `doc_id` and applies it before both rankings. | recorded | REQ-135 |
| 2026-12-25 | Add `ragite-embedding` for the embedder trait, role and model descriptor types; `ragite` and `ragite-models` do not depend on each other. | recorded | REQ-130, REQ-131 |
| 2026-12-25 | `ragite-sqlite` has no default model feature; release and CI builds select a model feature explicitly. | recorded | REQ-130, REQ-138 |
| 2026-12-25 | The Rust library uses shared ordinary tables directly; the extension adds the virtual table on top; each Table has a per-table `<name>_meta` table for its model descriptor. | recorded | owner discussion |
| 2026-12-25 | The Rust search API exposes both chunk-level hits and grouped document-level hits. | recorded | REQ-119 |
| 2026-12-25 | A DoclingDocument's schema version is recorded on the value `read_docling` returns, with the warnings from reading it; an unknown version adds a warning and never fails a call or statement, and the extension prints it to stderr. | recorded | REQ-134, #219 |
| 2026-12-25 | Real `docling-serve` v1.43.0 output for a text PDF, a scanned PDF and a DOCX with headings and a table lives in `tests/fixtures/docling-v1.43.0/`; tests read it with `include_str!` and never regenerate it. | recorded | #219 |
| 2026-12-25 | Earlier shapes in RAGite issues #117 and #156 are superseded. | recorded | owner discussion |

## Implementation details

The shape is settled. Exact Rust function names and signatures, module layout inside `ragite`, and model calibration remain implementation details rather than shape questions.
