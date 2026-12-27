# RAGite user guide

This is the guide for the **SQLite loadable extension** (`libragite.so`), which any application can load into SQLite and use through SQL. If you embed RAGite in a Rust application that brings its own SQLite, read the [Rust library guide](rust-library.md) instead. An example client of the extension is [ragite-demo](https://pihme.github.io/ragite-demo/) ([`pihme/ragite-demo`](https://github.com/pihme/ragite-demo)).

This guide covers everyday use of the RAGite SQLite extension: storing documents, searching them, linking results back to your own data, the embedding functions, and models. Every `sql` block below is run in CI, top to bottom in one `sqlite3` session (TC-271), so the examples work as written. Lines starting with `-- expect:` are checked by that test; they are ordinary SQL comments for you.

The behaviour described here is specified in [SPEC.md](../SPEC.md); requirement ids such as REQ-75 point there.

Contents:

1. [Loading the extension](#1-loading-the-extension)
2. [Storing documents](#2-storing-documents)
3. [Searching](#3-searching)
4. [Linking results to your own data](#4-linking-results-to-your-own-data)
5. [Embedding functions](#5-embedding-functions)
6. [Models](#6-models)

## 1. Loading the extension

Start `sqlite3` in the directory that holds the extension and load it without the file suffix (`libragite.so` on Linux, `libragite.dylib` on macOS, `ragite.dll` on Windows, loaded as `./ragite`). From Python, call `conn.enable_load_extension(True)` first, then `conn.load_extension("./libragite")`.

```sql
SELECT load_extension('./libragite');
SELECT name, technical_id FROM ragite_default_model();
-- expect: "name":"potion-multilingual-128M"
```

## 2. Storing documents

### Creating a table

`CREATE VIRTUAL TABLE <name> USING ragite` creates two tables you use:

- `<name>`, the **document table**: one row per document, with the columns `doc_id`, `text`, `source`, `format`, `hash`, and `score`. You write here.
- `<name>_chunks`, the **chunk table**: read-only, one row per chunk, with the columns `chunk`, `doc_id`, `source`, `start`, `end`, `heading_path`, `meta_json`, and `score`.

It also creates internal tables, such as `<name>_documents`, `<name>_chunk_rows`, `<name>_vec`, and `<name>_fts`. They are an implementation detail: do not query or write them directly, and do not rely on their names or columns. The table uses the build's default model unless you pass `model` (see [section 6](#6-models)).

```sql
CREATE VIRTUAL TABLE docs USING ragite;
SELECT ragite_table_model('docs') AS model;
-- expect: "model":"potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08"
```

One database can hold several RAGite tables. `ALTER TABLE ... RENAME` is not supported on them.

### Inserting

An `INSERT` takes the whole document as `text`. RAGite stores it, cuts it into chunks, embeds each chunk, and indexes it for full-text search, all inside your transaction. `source` is your own label for the document (a path, URL, title, or the id of a row in your own table); RAGite returns it with every chunk. `format` is the media type; `hash` defaults to the SHA-256 of the text. `doc_id` is assigned by RAGite.

```sql
INSERT INTO docs(text, source) VALUES
  ('Plain text is cut at blank lines.

Each paragraph becomes one chunk.', 'notes.txt');

INSERT INTO docs(text, source, format) VALUES
  ('# Installation

Download the file and run the installer.

## Upgrading

Stop the service before you replace the binary.', 'manual.md', 'text/markdown');

INSERT INTO docs(text, source, format) VALUES
  ('<h1>FAQ</h1><p>The extension runs on the <b>CPU</b>; no GPU is needed.</p><script>ignored()</script>',
   'https://example.com/faq', 'text/html');

SELECT doc_id, source, format, length(hash) AS hash_len FROM docs ORDER BY doc_id;
-- expect: "doc_id":3,"source":"https://example.com/faq","format":"text/html","hash_len":64
```

The accepted formats are `text/plain` (the default), `text/markdown`, `text/html`, and `application/vnd.docling.document+json` (a [Docling](https://github.com/docling-project/docling) document as JSON). Case does not matter, and RAGite stores the lowercase form. A parameter such as `; charset=utf-8` or any other type fails the statement.

A DoclingDocument is the way to bring in PDFs and Office files: convert them with Docling, then insert the JSON. Its chunks carry `meta_json` with the page, section, and the Docling element reference:

```sql
INSERT INTO docs(text, source, format) VALUES (
  '{"schema_name": "DoclingDocument",
    "texts": [
      {"self_ref": "#/texts/0", "label": "section_header", "text": "Warranty", "prov": [{"page_no": 2}]},
      {"self_ref": "#/texts/1", "label": "text", "text": "The warranty lasts two years.", "prov": [{"page_no": 2}]}
    ],
    "body": {"children": [{"$ref": "#/texts/0"}, {"$ref": "#/texts/1"}]}}',
  'contract.pdf', 'application/vnd.docling.document+json');

SELECT chunk, heading_path, meta_json FROM docs_chunks WHERE source = 'contract.pdf';
-- expect: "chunk":"The warranty lasts two years.","heading_path":"[\"Warranty\"]","meta_json":"{\"page\":2,\"section\":\"Warranty\",\"element\":\"#/texts/1\"}"
```

### How documents are chunked

Chunking is fixed for a build; there are no chunking parameters to pass. To change it in the code, see [tinkering.md](tinkering.md). The built-in chunkers cut as follows:

- A chunk holds at most **512 Unicode characters**. A longer paragraph is split after a space, tab, or newline when one falls inside that limit. The next piece starts on such a boundary at least **64 characters** earlier, or further back when that is what lands on a boundary. A stretch with no whitespace is still cut at 512, and the next piece then repeats the last 64 characters. A piece shorter than 64 characters is not repeated.
- `text/plain`: one chunk per paragraph (paragraphs are separated by a blank line).
- `text/markdown`: each heading line is its own chunk; the text under it is cut at blank lines. A fenced or indented code block stays one paragraph. `heading_path` lists the headings above a chunk.
- `text/html`: each `h1`–`h6` is a chunk; `p`, `li`, `pre`, `blockquote`, `td`, `th`, and `textarea` are paragraphs. `script` and `style` are dropped; whitespace is collapsed outside `pre`.
- DoclingDocument: each text item, table, and key-value item is cut on its own; section headers fill `heading_path`.

`start` and `end` give the chunk's position in characters (Unicode scalar values, not bytes), counted from 0 with `end` exclusive. For plain text and Markdown the chunk is exactly that slice of the stored text, so `substr(text, start + 1, end - start)` gives it back:

```sql
SELECT c.chunk, c.heading_path, c.start, c.end,
       substr(d.text, c.start + 1, c.end - c.start) = c.chunk AS same
FROM docs_chunks AS c JOIN docs AS d ON d.rowid = c.doc_id
WHERE c.source = 'manual.md';
-- expect: "chunk":"Stop the service before you replace the binary.","heading_path":"[\"Installation\",\"Upgrading\"]"
-- expect: "same":1
```

For HTML, `start` and `end` mark the span of HTML that produced the visible text; for a DoclingDocument they count inside that element's text.

### Updating and deleting

`UPDATE` and `DELETE` name a document by `doc_id` (or select documents with any `WHERE`). Changing `text` or `format` re-chunks and re-embeds the document; changing only `source` or `hash` recomputes nothing. A re-chunked document gets new chunk ids. `DELETE` removes the document with its chunks, vectors, and full-text rows.

```sql
UPDATE docs SET source = 'notes/readme.txt' WHERE doc_id = 1;
UPDATE docs SET text = 'Plain text is cut at blank lines. A single newline stays in the paragraph.'
WHERE doc_id = 1;
SELECT count(*) AS chunks FROM docs_chunks WHERE doc_id = 1;
-- expect: "chunks":1
```

### Transactions

All writes of a statement happen in your transaction. Wrap bulk loads in one transaction for speed, and `ROLLBACK` undoes everything, including the chunks, vectors, and full-text rows:

```sql
BEGIN;
INSERT INTO docs(text, source) VALUES ('A draft that will be rolled back.', 'draft.txt');
DELETE FROM docs WHERE source = 'notes/readme.txt';
ROLLBACK;
SELECT (SELECT count(*) FROM docs WHERE source = 'draft.txt') AS drafts,
       (SELECT count(*) FROM docs WHERE source = 'notes/readme.txt') AS kept;
-- expect: "drafts":0,"kept":1
```

### Concurrent readers and writers

RAGite stores everything in SQLite, so several connections in one process follow SQLite's rules. For one writer at a time with searches running alongside, open the database file in WAL mode and give every connection its own SQLite handle:

```text
PRAGMA journal_mode=WAL;   -- once, on the database file
PRAGMA busy_timeout=5000;  -- per connection; optional, 0 fails a blocked write at once
```

Under WAL, a search reads the last committed state. It does not fail because another connection is writing, and it never returns half of a Document: the Document, its chunks, vectors and full-text rows either all committed or none did. Readers and the writer run together; SQLite still allows only one write transaction at a time, so a second writer waits for `busy_timeout` and then is refused.

When a write cannot take the lock, SQLite fails the statement with `SQLITE_BUSY` (`database is locked`) and commits nothing from it. A host retries it: roll back its own transaction if it has one open, run the work again, and treat repeated `SQLITE_BUSY` as backpressure. The extension never retries on its own. A host that begins a transaction it will write in uses `BEGIN IMMEDIATE`, so two writers do not upgrade a read transaction and abort each other. The Rust library reports the same case as `ragite::Error::Busy`; see its crate documentation.

## 3. Searching

### Hybrid search with MATCH

`MATCH` runs RAGite's search: it embeds the query, takes up to 50 nearest chunks by cosine distance and the 50 best full-text (BM25) chunks, and fuses the two rankings with Reciprocal Rank Fusion (k = 60, equal weights). A vector neighbor farther than the cosine cutoff stored in the table's model descriptor is left out before that fusion. The chunks that remain are ranked again from the closest, so the closest one that stayed is still rank 1. The full-text list is not shortened by that distance. The `score` column is that fused score; higher is better, and rows come back best first.

- On `<name>_chunks`, `MATCH` returns chunks.
- On `<name>`, it returns each matching document once, scored by its best chunk.
- Use `LIMIT` to take fewer rows. Without it you get every fused row. `LIMIT` does not change scores. See [Narrowing a search](#narrowing-a-search).
- No rows means the full-text list was empty and none of the nearest chunks were within that distance. A full-text hit can still come back when its vector is farther than the distance.

```sql
SELECT chunk, source, round(score, 4) AS score
FROM docs_chunks WHERE docs_chunks MATCH 'How do I upgrade?' LIMIT 3;

SELECT doc_id, source, round(score, 4) AS score
FROM docs WHERE docs MATCH 'Does it need a GPU?' LIMIT 1;
-- expect: "source":"https://example.com/faq"
```

The score is a rank among the rows that remain, not a similarity and not the distance. `1/61` (about 0.0164) means best remaining row on one list, not "close enough." A chunk in both lists adds both terms (at most `2/61`, about 0.0328). Compare scores within one query, not across queries, and do not use them as an absolute threshold.

k, the weights, the candidate depth, and the cutoff are fixed in the code and recorded with the table. You cannot set the distance. potion-multilingual-128M records 1.0 until it is calibrated privately. Another collection can sit closer or farther than that cutoff. [tinkering.md](tinkering.md#4-influence-search-results-and-the-fusion) shows where they live and what SQL can still do on top of the fused rows.

### Narrowing a search

`=` and `IN` on this table's own columns select the rows **before** the 50 candidates are chosen (REQ-135). Name the manual and the search stays inside it, including when other documents would otherwise fill those 50 slots:

```sql
SELECT source FROM docs
WHERE docs MATCH 'How do I upgrade?' AND source = 'manual.md';
-- expect: "source":"manual.md"
```

On `docs` those columns are `doc_id`, `text`, `source`, `format`, `hash`, and `rowid`. On `docs_chunks` they are `chunk`, `doc_id`, `source`, `start`, `end`, `heading_path`, `meta_json`, and `rowid`. Several of them together all apply: `source = 'manual.md' AND format = 'text/markdown'` searches that subset and nothing else. The score is the rank **inside the subset**, so the same chunk can score differently when the query has no such filter.

A join key on a column of this table is the same kind of constraint (REQ-135). `JOIN pages ON pages.path = docs.source` searches inside each path, once per row of `pages`, so a document outside the global top 50 comes back when `pages` names its source. An inner join, a `CROSS JOIN`, and a `LEFT JOIN` with `pages` on the left all do this.

These do not select rows before the search. Each one only sees the fused candidates, so a real match outside the top 50 can be missing:

- `score` is filled in by the fusion. It is a rank, not a distance. `WHERE score > 0.02` compares that rank and can drop a one-list row (rank 1 on one list is about 0.0164). It cannot reach a chunk the rankings left out, whether that chunk was past the top 50 or farther than the table's model-descriptor cosine cutoff (REQ-132).
- `LIMIT` and `OFFSET` take a window of the fused rows, and `ORDER BY` reorders them. They do not change who was ranked or what the scores are (REQ-101).
- A condition that mentions **only the other table** never reaches RAGite. `JOIN pages ON pages.lang = 'en'` attaches your columns to chunks the search already returned. [Linking results](#4-linking-results-to-your-own-data) shows both kinds of join.
- `LIKE`, `!=`, `<`, `>`, and `BETWEEN` do not name the rows to keep, so they also run only on the fused rows (REQ-135). `source = 'wikipedia'` finds a document outside the global top 50. `source LIKE 'wiki%'` does not. An `OR` of equalities, such as `source = 'a' OR source = 'b'`, is included when SQLite turns it into `IN` or runs one search per value.

### What the full-text side matches

The query text is plain text (REQ-75). RAGite splits it the way the full-text index does: a token is a run of letters and numbers, and every other character is a separator. A chunk is a full-text hit only when it contains every token. The tokens may sit in any order, and other words in the chunk do not matter. `AND`, `OR`, `NOT`, `*`, and quotes are not operators. A star does not search for a prefix, and there is no stemming, so `install` does not match `installation`. `How do I install it?` is a hit only when the chunk contains each of those words. A chunk that has only some of them is left to the vector ranking. `replace the binary` matches the sentence below, including when those words appear in another order or with other words between them:

```sql
SELECT chunk, round(score, 4) AS score
FROM docs_chunks WHERE docs_chunks MATCH 'replace the binary' LIMIT 1;
-- expect: "chunk":"Stop the service before you replace the binary."
```

## 4. Linking results to your own data

`source` is yours: store whatever lets you find the original, and keep everything else (URL, title, author, permissions) in your own tables. Joining on `source`, `doc_id`, or `rowid` narrows the search to those rows, including a document outside the global top 50. A condition that mentions only your table does not. See [Narrowing a search](#narrowing-a-search). Two common patterns:

**Join on `source`.** Use your own key as `source` and join it back:

```sql
CREATE TABLE pages (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
INSERT INTO pages(id, url, title) VALUES
  (10, 'https://example.com/billing', 'Billing'),
  (11, 'https://example.com/shipping', 'Shipping');

INSERT INTO docs(text, source) VALUES
  ('Invoices are sent on the first day of each month.', 'page:10'),
  ('Orders ship within two business days.', 'page:11');

SELECT p.title, p.url, c.chunk, round(c.score, 4) AS score
FROM docs_chunks AS c
JOIN pages AS p ON c.source = 'page:' || p.id
WHERE docs_chunks MATCH 'When will my order arrive?'
LIMIT 3;
-- expect: "title":"Shipping","url":"https://example.com/shipping"
```

**Keep a mapping from `doc_id`.** `INSERT` assigns `doc_id`, which `last_insert_rowid()` returns right after the insert; store it in your table. Every chunk carries its `doc_id`, and `rowid` on the document table is `doc_id` (a direct lookup):

```sql
CREATE TABLE articles (id INTEGER PRIMARY KEY, title TEXT, path TEXT, doc_id INTEGER);
INSERT INTO docs(text, source) VALUES ('Back up the database before every upgrade.', 'kb/backup.md');
INSERT INTO articles(title, path, doc_id) VALUES ('Backups', 'kb/backup.md', last_insert_rowid());

SELECT a.title, a.path, c.chunk, c.heading_path
FROM docs_chunks AS c
JOIN articles AS a ON a.doc_id = c.doc_id
WHERE docs_chunks MATCH 'backup before upgrading'
LIMIT 1;
-- expect: "title":"Backups","path":"kb/backup.md"
```

To show a chunk in context, read the whole document by `doc_id`, and use `start`/`end` to highlight it (plain text and Markdown; see [chunking](#how-documents-are-chunked)):

```sql
SELECT d.source, d.text AS document, c.start, c.end
FROM docs_chunks AS c JOIN docs AS d ON d.rowid = c.doc_id
WHERE docs_chunks MATCH 'Stop the service' LIMIT 1;
-- expect: "source":"manual.md"
```

Remember to delete the RAGite document when you delete the row it belongs to (for example in your application code or with a trigger).

## 5. Embedding functions

RAGite exposes the model it uses, so you can embed text for your own purposes:

- `ragite_embed(table, text, role)` embeds with the model of that RAGite document table.
- `ragite_embed_model(technical_id, text, role)` embeds with a model by its technical id; it works before any table exists.
- `role` is `'query'` or `'passage'`. It selects the model's query or passage prefix, as RAGite uses them for searches and chunks. potion-multilingual-128M has empty prefixes, but another model may not, so pass the role that matches the use.

Both return a BLOB of little-endian float32 values, one per dimension (256 for potion-multilingual-128M, so 1024 bytes), the layout sqlite-vec uses. Both are deterministic, so you can use them in generated columns and indexes. Empty text fails.

```sql
SELECT length(ragite_embed('docs', 'hello world', 'passage')) AS bytes,
       length(ragite_embed_model('potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08', 'hello world', 'query')) AS bytes_too;
-- expect: "bytes":1024,"bytes_too":1024
```

Uses:

**Similarity between two texts.** Loading the extension registers sqlite-vec 0.1.9. `vec_version()` returns that version. Its scalar functions, including `vec_distance_cosine` (0 means the same direction), and the modules `vec0` and `vec_each` are available for your own tables. `vec_npy_file`, `vec_npy_each`, and the static-blob helpers are absent.

```sql
SELECT vec_version() AS version;
-- expect: "version":"v0.1.9"
```

```sql
SELECT round(vec_distance_cosine(ragite_embed('docs', 'reset my password', 'query'),
                                 ragite_embed('docs', 'How can I change my password?', 'passage')), 4) AS close,
       round(vec_distance_cosine(ragite_embed('docs', 'reset my password', 'query'),
                                 ragite_embed('docs', 'Orders ship within two business days.', 'passage')), 4) AS far,
       vec_distance_cosine(ragite_embed('docs', 'reset my password', 'query'),
                           ragite_embed('docs', 'How can I change my password?', 'passage'))
       < vec_distance_cosine(ragite_embed('docs', 'reset my password', 'query'),
                             ragite_embed('docs', 'Orders ship within two business days.', 'passage')) AS closer;
-- expect: "closer":1
```

**Your own vector index**, for example over product titles that you do not want as RAGite documents:

```sql
CREATE TABLE products (id INTEGER PRIMARY KEY, title TEXT);
INSERT INTO products(title) VALUES ('Stainless steel water bottle'), ('Wireless keyboard'), ('Hiking backpack');
CREATE VIRTUAL TABLE product_vec USING vec0(embedding float[256] distance_metric=cosine);
INSERT INTO product_vec(rowid, embedding)
  SELECT id, ragite_embed('docs', title, 'passage') FROM products;

SELECT p.title FROM product_vec AS v JOIN products AS p ON p.id = v.rowid
WHERE v.embedding MATCH ragite_embed('docs', 'something to drink from', 'query') AND k = 1;
-- expect: "title":"Stainless steel water bottle"
```

**Precomputed or exported vectors.** Store the BLOB once (for example a frequent query, or vectors for another tool) and reuse it; `vec_to_json` from sqlite-vec turns it into a JSON array:

```sql
CREATE TABLE saved_queries (q TEXT PRIMARY KEY, v BLOB);
INSERT INTO saved_queries VALUES ('upgrade', ragite_embed('docs', 'How do I upgrade?', 'query'));
SELECT json_array_length(vec_to_json(v)) AS dims FROM saved_queries;
-- expect: "dims":256
```

In Python, `struct.unpack(f"<{len(blob) // 4}f", blob)` or `numpy.frombuffer(blob, "<f4")` reads the BLOB.

## 6. Models

### The built-in model and its technical id

A build may contain one or more models, each behind its own Cargo feature. The release build enables potion-multilingual-128M (a static [Model2Vec](https://github.com/MinishLab/model2vec) model, 101 languages, MIT, 256 dimensions). Its **technical id** is `name@revision`, where the revision is the Hugging Face commit of the weights:

```sql
SELECT name, technical_id FROM ragite_list_models();
-- expect: "technical_id":"potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08"
```

A table stores the technical id of its model when it is created and keeps it; the model of a table cannot be changed afterwards. Pin the id explicitly if you want a mismatch to be loud rather than silent:

```sql
CREATE VIRTUAL TABLE pinned USING ragite(model='potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08');
SELECT ragite_table_model('pinned') AS model;
-- expect: "model":"potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08"
```

`model='default'`, an empty value, a file path, or a URL fail. An id that this build does not contain fails too.

### Opening a database with a different build

If a database was indexed with a model that the loaded extension does not contain (for example a table created by a build with a different built-in model), `SELECT` of the stored columns still works, but `MATCH`, `INSERT`, an `UPDATE` of `text` or `format`, and `ragite_embed` on that table fail. `ragite_table_model('<name>')` tells you which model a table needs.

### Upgrading from RAGite 1.1

RAGite 2.0 does not migrate a table created by RAGite 1.1 in place. On such a table, `SELECT`, `INSERT`, `UPDATE` and `DELETE` fail with `table <name> uses the old schema and must be recreated and re-indexed for 2.0` and leave the stored rows unchanged. To upgrade:

1. While the database is still used with RAGite 1.1, export the documents, for example `text`, `source`, `format` and `hash` of the document table, to a file or another table.
2. With RAGite 2.0 loaded, run `DROP TABLE <name>`. For a 1.1 table this removes both virtual tables and the 1.1 shadow tables, so the name can be created again.
3. Create the table again with `CREATE VIRTUAL TABLE <name> USING ragite`.
4. Insert the exported documents again, so they are chunked and embedded by 2.0.

These steps are written as prose on purpose: the `sql` blocks of this guide run in CI in one session, and a 1.1 table cannot be created there. New `doc_id` values are assigned in the new table, so update any mapping you keep (see [section 4](#4-linking-results-to-your-own-data)).

### Switching to another model (re-indexing)

Vectors from different models are not comparable, so switching means re-indexing. RAGite does not re-embed a table in place; create a new table, copy the documents with `INSERT ... SELECT`, and drop the old one:

```sql
CREATE VIRTUAL TABLE docs_new USING ragite;
INSERT INTO docs_new(text, source, format, hash) SELECT text, source, format, hash FROM docs;
SELECT (SELECT count(*) FROM docs) = (SELECT count(*) FROM docs_new) AS copied;
-- expect: "copied":1
DROP TABLE docs_new;
```

`DROP TABLE <name>` removes the document table, its chunk table, and its internal tables. New `doc_id` values are assigned in the new table, so update any mapping you keep (see [section 4](#4-linking-results-to-your-own-data)). Copy from a table whose model can no longer be loaded works too, because it only reads stored columns. Because a table cannot be renamed, give the new table its final name, or keep the old and new names in your application configuration.

### Using a different model

The SQLite loadable extension does **not** load a model at run time, from a path, a URL, or the Hugging Face hub, and it accepts no caller-supplied embeddings. A different model is chosen **at build time** by selecting a Cargo feature. The Rust library is different: besides built-in models from `ragite-models`, the host can supply embeddings itself or implement its own `Embedder` (see the [Rust library guide](rust-library.md#embeddings)).

- The only built-in model today is `potion-multilingual-128M`. The release build selects it with `--features potion-multilingual-128M`; a build with no model feature has no built-in model (REQ-143):

  ```bash
  cargo build -p ragite-sqlite --release --features potion-multilingual-128M
  ```

  The resulting extension reports `potion-multilingual-128M@73908c3438cf…` as its one model and default. The weights are fetched from Hugging Face at a pinned revision and SHA-256-verified at build time (`crates/ragite-models/build.rs`). `bench/build_model.sh` runs exactly this command.
- To use a different model, add a Cargo feature for it in `crates/ragite-models` (a code change, not a build flag) — see [Add a built-in model](tinkering.md#5-add-a-built-in-model) in Tinkering with RAGite. A build may include one or more built-in models; each is reported through `ragite_list_models()`.

Such a build is a separate extension file. Tables created with it store its technical id and can only be searched with it.
