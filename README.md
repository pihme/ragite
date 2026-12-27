<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/ragite-readme-lockup-dark.svg">
    <img alt="RAGite" src="docs/assets/ragite-readme-lockup-universal.svg" width="280">
  </picture>
</h1>

Embeddable, CPU-friendly retrieval (RAG) for SQLite, as a loadable extension or a Rust library.

[![ci](https://img.shields.io/github/actions/workflow/status/pihme/ragite/ci.yml?branch=main&label=ci&style=flat-square)](https://github.com/pihme/ragite/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/pihme/ragite?display_name=release&label=release&style=flat-square)](https://github.com/pihme/ragite/releases/latest)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2b6f8a?style=flat-square)](#license)

**[Website](https://pihme.github.io/ragite/)** · [Extension guide](docs/guide.md) · [Rust library guide](docs/rust-library.md) · [Releases](https://github.com/pihme/ragite/releases)

## What it is

RAGite is an embeddable retrieval component for retrieval-augmented generation (RAG). It splits text into chunks, computes embeddings on the CPU and finds the best-matching passages with a hybrid search (vector similarity plus full-text BM25), always with a link back to the source document and position. Documents, chunks, vectors and the full-text index live in the same SQLite database: SQLite for RAG.

## Two ways to use RAGite

RAGite 2.0 ships one shared engine in two forms. Throughout this repository, the documentation says which of the two it talks about: the **SQLite loadable extension**, the **Rust library**, or **both**.

| | SQLite loadable extension | Rust library |
| --- | --- | --- |
| Crate / artifact | `ragite-sqlite`, the shared library `libragite.so` | `ragite`, plus the optional `ragite-models` for the built-in model |
| Used from | any language that can load SQLite extensions (SQL) | Rust applications that bring their own SQLite |
| SQLite | your application's SQLite loads the extension | the host opens and owns the SQLite connection; RAGite never opens a database |
| Interface | virtual tables `<name>` and `<name>_chunks`, SQL functions | Rust functions such as `create_table`, `insert_document` and `search_documents` |
| Chunking | the four built-in formats, chunked and embedded on `INSERT` | built-in cutters through `Context::prepare`, a chunker registered by the host, or pre-cut chunks |
| Embeddings | computed by the built-in model in the extension | supplied by the host, or computed with the built-in model from `ragite-models` or a host `Embedder` |
| Guide | [docs/guide.md](docs/guide.md) | [docs/rust-library.md](docs/rust-library.md) |
| Example client | [ragite-demo](https://pihme.github.io/ragite-demo/) ([`pihme/ragite-demo`](https://github.com/pihme/ragite-demo)) | [hausteich](https://github.com/pihme/hausteich) |

## Quickstart

This quickstart uses the **SQLite loadable extension**. For the Rust library, see [Rust library quickstart](#rust-library-quickstart).

Download `libragite.so` from the [latest release](https://github.com/pihme/ragite/releases/latest) ([RAGite 2.0.0](https://github.com/pihme/ragite/releases/tag/ragite/v2.0.0), Linux x86-64), or build it with `cargo build -p ragite-sqlite --release --features potion-multilingual-128M` (see [CONTRIBUTING.md](CONTRIBUTING.md)). Start `sqlite3` in the directory that holds the file:

```sql
SELECT load_extension('./libragite');
SELECT name, technical_id FROM ragite_default_model();
CREATE VIRTUAL TABLE docs USING ragite;
INSERT INTO docs(text, source, format)
VALUES ('# Installation

Run the installer and restart the application.', 'manual.md', 'text/markdown');
SELECT text, source FROM docs WHERE source = 'manual.md';
SELECT chunk, source, score FROM docs_chunks WHERE docs_chunks MATCH 'How do I install it?' LIMIT 5;
```

This block is run as a test (`crates/ragite-sqlite/tests/readme.rs`), so it stays correct.

**[User guide](docs/guide.md):** the SQLite loadable extension in everyday use: storing documents (formats, chunking, updates, transactions), searching with the hybrid `MATCH`, linking results to your own tables, the embedding functions, and models. Its examples are run in CI as well.

- **Loading.** SQLite looks for the exact name you pass and then for that name plus the platform suffix, so pass a path without the suffix: `load_extension('./libragite')` in SQL, `.load ./libragite` in the `sqlite3` shell. `load_extension('ragite')` does not work: the file is called `libragite.so`, and a bare name is looked up on the library search path, not in the current directory. The file name per platform is `libragite.so` (Linux), `libragite.dylib` (macOS), and `ragite.dll` (Windows, so `load_extension('./ragite')` there). Release binaries are published for Linux only so far. Your SQLite must allow extension loading (in Python: `conn.enable_load_extension(True)`; the macOS system `sqlite3` cannot load extensions, use Homebrew SQLite).
- **Model.** `model` may be omitted in `CREATE VIRTUAL TABLE`; the table then uses the build's default built-in Model. The release build enables potion-multilingual-128M, technical id `potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08`, as `ragite_default_model()` reports. To pin it, write `USING ragite(model='potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08')`.

### Rust library quickstart

The **Rust library** is a Git dependency; the crates are not published on crates.io. The host brings its own SQLite, for example through `rusqlite` with its `bundled` feature:

```toml
[dependencies]
ragite = { git = "https://github.com/pihme/ragite", tag = "ragite/v2.0.0" }
# Optional: the built-in model potion-multilingual-128M, embedded at build time.
ragite-models = { git = "https://github.com/pihme/ragite", tag = "ragite/v2.0.0", default-features = false, features = ["potion-multilingual-128M"] }
rusqlite = { version = "0.44", features = ["bundled"] }
```

The host opens the connection, wraps it with `unsafe Connection::from_raw`, and passes pre-cut chunks with their embeddings. This sketch stores caller-supplied vectors of three dimensions:

```rust
use ragite::{ChunkInput, Connection, Document, ModelDescriptor, create_table, insert_document};

fn store(conn: &rusqlite::Connection) -> Result<i64, ragite::Error> {
    // SAFETY: `conn` is open and outlives the borrowed RAGite connection.
    let connection = unsafe { Connection::from_raw(conn.handle().cast()) };
    let table = create_table(&connection, "docs", &ModelDescriptor::new("my-model@rev", 3, 0.8))?;
    let chunks = [ChunkInput {
        text: "hello",
        start: 0,
        end: 5,
        heading_path: &[],
        meta_json: None,
        model_id: "my-model@rev",
        embedding: &[0.1, 0.2, 0.3],
    }];
    let document = Document { source: "a.txt", text: "hello", format: "text/plain" };
    insert_document(&connection, &table, &document, &chunks)
}
```

Chunking with the built-in cutters, the built-in model, transactions, search and candidate filters: [docs/rust-library.md](docs/rust-library.md).

## Example clients

- **SQLite loadable extension:** [ragite-demo](https://pihme.github.io/ragite-demo/), source in [`pihme/ragite-demo`](https://github.com/pihme/ragite-demo).
- **Rust library:** [hausteich](https://github.com/pihme/hausteich); its adapter is `crates/hausteich-server/src/search/ragite.rs`.

## Goal

- One file, in process, no server: documents, chunks, vectors and full-text index live in the same SQLite database (both usage modes).
- Write through the document table and search documents or chunks; `INSERT`, `UPDATE`, `DELETE` and `ROLLBACK` keep everything consistent (SQLite loadable extension). In the Rust library, the host writes documents with their chunks inside its own transactions.
- Runs well on a CPU, with built-in embedding models selected at build time; the Rust library also accepts caller-supplied embeddings.
- One shared Rust engine with two artifacts: the loadable SQLite extension and the Rust library for hosts that own SQLite.

Out of scope: parsing source formats (PDF, Office, ...), answer generation and evaluation. Input is `text/plain`, `text/markdown`, `text/html`, or a DoclingDocument; the Rust library can additionally register a chunker for a new media type.

## Limitations

**SQLite loadable extension only**

- The prebuilt release binary is `libragite.so` for Linux x86-64 only. On other platforms, build the extension yourself.
- The extension uses built-in models only, selected at build time by a Cargo feature (see [Add a built-in model](docs/tinkering.md#5-add-a-built-in-model)). It does not load a model at run time and accepts neither custom chunkers nor caller-supplied embeddings. The release build contains one model, potion-multilingual-128M.
- It accepts only the four built-in formats.
- It is a SQLite virtual table: `ALTER TABLE ... RENAME` is rejected, and the internal storage tables are an implementation detail.

**Rust library only**

- The host supplies and links SQLite; RAGite does not bundle SQLite and never opens a database file.
- The host connection is passed as a raw handle through `unsafe Connection::from_raw`, so the host must guarantee that the handle is valid and outlives the RAGite calls.
- It is a Git dependency (`tag = "ragite/v2.0.0"`), not a crates.io package.
- The built-in model is available only through the optional `ragite-models` crate with the feature `potion-multilingual-128M`. Without it, the host supplies embeddings and query embeddings itself, or implements its own `Embedder` (see [Add a built-in model](docs/tinkering.md#5-add-a-built-in-model)).
- RAGite never commits or rolls back; transactions and retries are the host's job.

**Both**

- Tables created by RAGite 1.1 are not migrated in place. Reads and writes on them fail with `table <name> uses the old schema and must be recreated and re-indexed for 2.0`. Export the documents with 1.1, drop the table, create it again with 2.0, and re-index.
- SQLite allows one write transaction at a time. A write that cannot get the lock fails (the extension reports `SQLITE_BUSY`, the Rust library `Error::Busy`) and commits nothing; the host retries.
- Embeddings are computed on the CPU with static embedding models; there is no GPU path.

The chunker presets, the scoring algorithm and the other presets of the built-in pipeline are fixed. The SQLite extension offers no SQL setting to change how text is cut, how scores are combined, or similar choices. The Rust library cannot change the built-in presets either, but a Rust host can add or replace a chunker with `Context::register_chunker`, or pass pre-cut chunks. Apart from that, a build behaves the same way for every caller. If you want different presets, fork the repository and change the requirements.

Where those presets live in the code, and how to add a document type, write or change a chunker, or change the fusion: [docs/tinkering.md](docs/tinkering.md).

## Status

Version 2.0.0 is the [latest release](https://github.com/pihme/ragite/releases/latest) ([`ragite/v2.0.0`](https://github.com/pihme/ragite/releases/tag/ragite/v2.0.0)). It delivers both the SQLite loadable extension and the Rust library. **Upgrading from 1.1:** tables created by 1.1 are not migrated in place; recreate them and re-index the documents (see [Limitations](#limitations) and [section 6 of the user guide](docs/guide.md#upgrading-from-ragite-11)). Releases follow Semantic Versioning: a breaking change to the SQL interface, or one that requires re-indexing, comes only with a new major version. See [ROADMAP.md](ROADMAP.md) for what comes next.

The design lives in [SPEC.md](SPEC.md). Version 2.0 uses potion-multilingual-128M (256 dimensions; the weights, about 512 MB, are embedded in `libragite.so`, which is about 536 MB), chunks of at most 512 Unicode scalars split on a word boundary with an overlap of 64, and takes the 50 best full-text chunks and up to 50 vector neighbors, then drops vector neighbors farther than the table's recorded cosine cutoff (1.0 for potion-multilingual-128M until calibrated privately).

## Benchmark

How the default Model is chosen (quality on MTEB sets, parity, CPU costs, Pareto front) and how to run it: [bench/README.md](bench/README.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## How this project is built

RAGite is developed agent-first. AI coding agents write all code,
tests, and documentation, and review each other's changes, under human
direction: specs, design decisions, and acceptance based on observed
behaviour and test results. No human reads the code line by line. This
is a deliberate choice. Quality rests on automated tests, CI, and
independent agent review.

Evaluate the code against your own requirements before you depend on it.
Found a problem? Open an issue.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option (SPDX: `MIT OR Apache-2.0`). Third-party software and its licenses: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
