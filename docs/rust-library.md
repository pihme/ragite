# RAGite Rust library

This guide covers the **Rust library** (`ragite`): a Rust application that brings its own SQLite and calls RAGite as a library. If you load `libragite.so` into SQLite and use SQL, you want the **SQLite loadable extension** instead; see the [user guide](guide.md). The real-world example client of the Rust library is [hausteich](https://github.com/pihme/hausteich); its adapter is [`crates/hausteich-server/src/search/ragite.rs`](https://github.com/pihme/hausteich/blob/main/crates/hausteich-server/src/search/ragite.rs).

The API is specified in [SPEC.md](../SPEC.md); requirement ids such as REQ-126 point there. Every name below is a public item of the `ragite` crate at `ragite/v2.0.0`.

## Dependencies

The crates are not published on crates.io. Depend on them from Git and pin the release tag:

```toml
[dependencies]
ragite = { git = "https://github.com/pihme/ragite", tag = "ragite/v2.0.0" }
# Optional: the built-in model potion-multilingual-128M (see "Embeddings" below).
ragite-models = { git = "https://github.com/pihme/ragite", tag = "ragite/v2.0.0", default-features = false, features = ["potion-multilingual-128M"] }
rusqlite = { version = "0.44", features = ["bundled"] }
```

`ragite` does not bundle SQLite. It resolves the SQLite C API against the SQLite that the host links (REQ-126), for example `rusqlite` with its `bundled` feature. sqlite-vec is compiled into `ragite` and registered on the host connection when a table needs it.

## The host owns SQLite

The host opens the database, chooses the journal mode, and begins and commits transactions. RAGite never opens a database file and never commits or rolls back; after an error, rollback is the host's job (REQ-126).

Pass the host connection as a raw handle:

```rust
// SAFETY: `conn` is the host's open rusqlite connection and outlives `connection`.
let connection = unsafe { ragite::Connection::from_raw(conn.handle().cast::<std::ffi::c_void>()) };
```

`Connection::from_raw` is `unsafe` because the caller must guarantee that the pointer is a valid, open SQLite connection that outlives the `ragite::Connection`. RAGite never closes it. `Connection::as_raw` returns the handle again for the host's own SQL.

For several writer connections and concurrent searches, use WAL and one connection per thread:

```text
PRAGMA journal_mode=WAL;   -- once on the database file
PRAGMA busy_timeout=5000;  -- per connection; 0 fails a blocked write at once
```

SQLite serializes write transactions. When a call cannot get the lock, it returns `Error::Busy`, nothing from that call was committed, and the host retries the transaction (REQ-121). RAGite never retries and sets no busy timeout. Begin a transaction that will write with `BEGIN IMMEDIATE`, so two writers do not upgrade a read transaction and abort each other.

## Model descriptor

A table is created with a `ModelDescriptor`: a model id, a dimension and a cosine cutoff (REQ-130). The descriptor is stored in `<name>_meta` and cannot be changed afterwards.

```rust
let descriptor = ragite::ModelDescriptor::new("my-model@rev", 384, 0.8);
```

- `id()`: the model id, stored with the table and checked against every embedding.
- `dimension()`: the number of values in an embedding.
- `cosine_cutoff()`: the maximum cosine distance kept on the vector ranking (REQ-132). It must be finite and between 0 and 2.

For the built-in model, start from `ragite_models::potion_multilingual_128m::descriptor()` (technical id `potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08`, 256 dimensions, cutoff 1.0). Hausteich keeps the id and dimension and replaces only the cutoff with its own calibrated value.

## Tables

```rust
let table = ragite::create_table(&connection, "docs", &descriptor)?;   // later:
let table = ragite::open_table(&connection, "docs")?;                 // reads the descriptor from <name>_meta
ragite::drop_table(&connection, "docs")?;
```

- `create_table(conn, name, descriptor)` creates the ordinary storage tables `<name>_documents`, `<name>_chunk_rows`, `<name>_meta`, `<name>_vec` and `<name>_fts`. The Rust library has no virtual table on top; the host reads these tables with its own SQL when it needs to. `Table` exposes their names, for example `table.documents_table()`.
- `open_table(conn, name)` returns `Error::TableMissing` when the table does not exist. A table left by RAGite 1.1 returns `Error::LegacySchema` and is not changed: recreate it and re-index (see [Upgrading from 1.1](#upgrading-from-11)).
- `drop_table(conn, name)` removes the storage tables and metadata, including the 1.1 descriptor table `<name>_model`.
- `create_table_in`, `open_table_in` and `drop_table_in` take a schema (`None` is `main`) for hosts that attach databases.

## Chunking

Ingestion is split into prepare, embed and store (REQ-136). The host may cut content with a registered chunker or supply pre-cut chunks.

`Context::new()` creates a format registry with the four built-in cutters: `text/plain`, `text/markdown`, `text/html` and `application/vnd.docling.document+json`. The registry lives in this object, not in the database.

- `register_chunker(format, chunker)` registers a host `Chunker` for a media type, or replaces the chunker of an existing one. Matching ignores ASCII letter case; a parameter or an empty type fails with `Error::UnsupportedFormat` (REQ-72, REQ-127).
- `has_format(format)` tells whether a chunker is registered.
- `prepare(&ChunkContext)` cuts the document with the registered chunker and prepends the item title as the outermost heading-path entry (REQ-133, REQ-140). An unregistered format fails with `Error::UnsupportedFormat`, a chunker failure with `Error::Chunking`.

```rust
let mut context = ragite::Context::new();
let chunks = context.prepare(&ragite::ChunkContext {
    title: Some("Installation".to_string()),
    source: "manual.md".to_string(),
    format: "text/markdown".to_string(),
    text: document_text.to_string(),
})?;
```

`prepare` returns `Vec<Chunk>`. Each `Chunk` has `text`, `start`, `end`, `heading_path` and `meta_json`. `chunk.embedding_text()` is the text to embed and index: each heading-path entry, one per line, followed by the chunk text.

## Embeddings

The host computes embeddings outside any SQLite write transaction and passes them in. RAGite stores the vectors as given and makes no network call (REQ-131, REQ-136).

- **Built-in model:** enable `ragite-models` with the feature `potion-multilingual-128M`. `ragite_models::embedder_for(model_id)` returns `None` when the build has no such model, and `Some(Err(_))` when its weights could not be loaded. The embedder implements `Embedder`.
- **Own model:** implement `ragite::Embedder` in host code (`descriptor()` and `embed(text, role)`, with `Role::Query` or `Role::Passage`). This needs no fork and no Cargo feature.
- **Remote or precomputed vectors:** pass them directly; no `Embedder` is needed.

```rust
let embedder = ragite_models::potion_multilingual_128m::model()?;
let vector = embedder.embed(&chunk.embedding_text(), ragite::Role::Passage)?;
```

To add another built-in model to `ragite-models` and enable its feature at build time, see [Add a built-in model](tinkering.md#5-add-a-built-in-model).

## Storing documents

`Document` holds `source`, `text` and `format`. Each `ChunkInput` holds `text`, `start`, `end`, `heading_path`, `meta_json`, `model_id` and `embedding`. Before anything is written, every `model_id` must equal the table's descriptor id and every embedding must have its dimension; otherwise the call fails with `Error::ModelMismatch` or `Error::DimensionMismatch`.

- `insert_document(conn, table, document, chunks)` stores a new document and returns its `doc_id`.
- `replace_document(conn, table, doc_id, document, chunks)` replaces a document's fields and all of its chunks; the `doc_id` stays the same. A missing `doc_id` fails.
- `delete_document(conn, table, doc_id)` deletes a document and its chunks. A missing `doc_id` is a no-op.

Wrap a write and the host's own related writes in one transaction, so they commit or roll back together.

## Searching

`SearchRequest` has `query_text`, `query_embedding`, `limit` and `candidate_filter`.

- `search_chunks(conn, table, request)` returns chunk-level hits (`ChunkHit`: `doc_id`, `chunk_id`, `score`, `source`, `chunk`, `start`, `end`, `heading_path`, `meta_json`).
- `search_documents(conn, table, request)` returns grouped document-level hits (`DocumentHit`: `doc_id`, `chunk_id` of the best chunk, `score` of the best chunk, `source`, and up to three best `passages`). `limit` counts documents (REQ-119, REQ-144).
- `search_chunks_with_embedder(conn, table, embedder, request)` and `search_documents_with_embedder(...)` compute the query embedding from `query_text` with an `Embedder` when `query_embedding` is absent. A given `query_embedding` is used as is.

`query_embedding` is a `QueryEmbedding { model_id, vector }`. Its model id must match the table's descriptor. The plain search functions never compute embeddings themselves: without `query_embedding` they fail with `Error::EmbeddingRequired`. Use the `_with_embedder` variants or supply the embedding. A request with neither `query_text` nor `query_embedding` fails with `Error::NoQuery`. `query_text` alone drives the full-text ranking.

Hits are ordered by score, then `doc_id`, then `chunk_id`. The vector ranking drops neighbors farther than the table's cosine cutoff before fusion.

### Candidate filters

A `CandidateFilter` names the candidate documents with the host's own SQL and is applied to both rankings before the depth cut (REQ-141):

- `CandidateFilter::query(sql, params)`: a query returning `doc_id` values, for example `SELECT doc_id FROM items WHERE kind IN (?, ?)`.
- `CandidateFilter::predicate(sql, params)`: a boolean predicate over the documents table's `doc_id`.

`params` is a slice of `SqlParam` (`Null`, `Integer`, `Real`, `Text`, `Blob`), bound in order. Do not use the parameter names `:ragite_embedding`, `:ragite_depth` or `:ragite_fts`; the ranking statements bind them.

```rust
let params = [ragite::SqlParam::Text("manual")];
let filter = ragite::CandidateFilter::query("SELECT doc_id FROM items WHERE kind = ?", &params);
let request = ragite::SearchRequest {
    query_text: Some("how do I install it"),
    query_embedding: Some(&query_embedding),
    limit: Some(10),
    candidate_filter: Some(&filter),
};
let hits = ragite::search_documents(&connection, &table, &request)?;
```

## Errors

`Error` variants: `Sql`, `Busy`, `EmbeddingRequired`, `NoQuery`, `ModelMismatch`, `DimensionMismatch`, `Embedding`, `TableMissing`, `LegacySchema`, `UnsupportedFormat`, `Chunking`. On `Error::Busy`, roll back and retry the transaction.

## Upgrading from 1.1

RAGite 2.0 does not migrate tables created by 1.1 in place. `open_table` returns `Error::LegacySchema` for them. Export the documents with 1.1, call `drop_table` (it also removes the 1.1 descriptor table), create the table again with 2.0, and re-index the documents.
