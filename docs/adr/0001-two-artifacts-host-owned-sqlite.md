# Two artifacts over one engine, with host-owned SQLite

RAGite ships as a loadable SQLite extension (`ragite-sqlite`) and a Rust library (`ragite`). Both share one storage and search engine; chunking lives in `ragite-chunking`, embedding contracts in `ragite-embedding`, and opt-in built-in models in `ragite-models`. The Rust library is a guest in the host's SQLite connection and transaction: it never opens the database or commits, while the extension remains the SQL-first path with built-in chunkers and opt-in built-in models.

Considered options: keeping the loadable extension as the only artifact (limits Rust hosts and remote embeddings), or building a separate Rust storage implementation (duplicates the engine and prevents sharing one database).
