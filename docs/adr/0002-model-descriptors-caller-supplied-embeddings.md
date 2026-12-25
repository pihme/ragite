# Model descriptors and caller-supplied embeddings

A Table is bound to one model descriptor: model id, dimension and cosine cutoff. The engine needs no model code to store or search caller-supplied embeddings. Ingestion is split into prepare, embed outside SQLite, and store in the host transaction, so a remote embedding call never happens behind a database write. Built-in models are optional `ragite-models` features and are not compiled or linked unless selected; the SQLite extension keeps the convenience path for built-in models.

Considered options: one build-time global model (blocks remote embeddings and mixing models in one database), or calling a model provider inside the write path (would hold a SQLite transaction across a network call).
