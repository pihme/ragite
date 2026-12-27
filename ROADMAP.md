# Roadmap

RAGite 2.0 is the current major version. This file lists what each major version delivers or is meant to deliver. Details and requirement IDs live in [SPEC.md](SPEC.md).

Statements about future versions reflect the current line of thinking. They are not a commitment.

## Version 1.0

Version 1.0 delivered the SQLite loadable extension with its virtual table interface (INSERT, UPDATE, DELETE, search), source linkage through documents and chunks, a built-in model, and the licensing and NOTICE handling for models. The built-in model, chunk length, overlap, and fusion depth are recorded in SPEC section 8.1. A model is not loaded from a path or a URL at run time.

## Version 2.0

Version 2.0 is released as [`ragite/v2.0.0`](https://github.com/pihme/ragite/releases/tag/ragite/v2.0.0). It delivers one shared engine in two forms (REQ-125):

- **SQLite loadable extension** (`ragite-sqlite`, `libragite.so`): the virtual table interface, usable from any language that can load SQLite extensions. It uses built-in chunkers and built-in models only. Use from Python, Go and Node.js is covered by load tests in `tests/languages/`.
- **Rust library** (`ragite`): a Rust crate for hosts that bring their own SQLite. The host owns the connection and transactions, supplies chunks and embeddings or uses the built-in cutters and the optional built-in model from `ragite-models`, and can register its own chunkers and supply SQL candidate filters. The crates are Git dependencies, not crates.io packages.

Both forms use the built-in model potion-multilingual-128M (101 languages) and store a model descriptor per table. Tables created by 1.1 are not migrated in place; they are recreated and re-indexed.

## Later

- **Language bindings:** extend the tested use of the SQLite loadable extension from other languages, for example C and Java.
- **Statistics on stored documents:** the number of stored documents and their sizes can be queried.
- **Search:** search may become more sophisticated than the fixed Reciprocal Rank Fusion and its fixed candidate depth.
- **Formats:** format handling may be improved beyond the four built-in media types; the Rust library already accepts a chunker registered by the host for a new media type.
