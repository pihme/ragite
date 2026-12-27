//! RAGite Rust library. Storage, search and the Rust API over the shared engine.
//!
//! A host that owns its SQLite connection uses this crate to create a Table
//! with a model descriptor, store pre-cut Chunks with caller-supplied
//! embeddings, and run chunk-level or grouped document-level hybrid search.
//! Ragite never opens a database and never commits or rolls back; it uses the
//! host's connection and transaction (REQ-125, REQ-126, REQ-136).
//!
//! ```no_run
//! use ragite::{ChunkInput, Connection, Document, ModelDescriptor, create_table, insert_document};
//!
//! # fn main() -> Result<(), ragite::Error> {
//! // The host opens and owns the connection.
//! # let db: *mut core::ffi::c_void = std::ptr::null_mut();
//! let connection = unsafe { Connection::from_raw(db) };
//! let descriptor = ModelDescriptor::new("my-model@rev", 3, 0.8);
//! let table = create_table(&connection, "docs", &descriptor)?;
//! let chunks = [ChunkInput {
//!     text: "hello",
//!     start: 0,
//!     end: 5,
//!     heading_path: &[],
//!     meta_json: None,
//!     model_id: "my-model@rev",
//!     embedding: &[0.1, 0.2, 0.3],
//! }];
//! let document = Document { source: "a.txt", text: "hello", format: "text/plain" };
//! insert_document(&connection, &table, &document, &chunks)?;
//! # Ok(())
//! # }
//! ```
//! # Connections, transactions and concurrency
//!
//! The host opens SQLite and owns the journal mode, the connections and the
//! transactions. For several writer connections and concurrent searches, use
//! WAL and one connection per thread:
//!
//! ```text
//! PRAGMA journal_mode=WAL;   -- once on the database file
//! PRAGMA busy_timeout=5000;  -- per connection; 0 fails a blocked write at once
//! ```
//!
//! SQLite serializes write transactions. A search reads committed state only
//! and does not fail while another connection writes. Ragite never retries and
//! sets no busy timeout: when a call cannot get the lock, it returns
//! [`Error::Busy`], nothing from that call was committed, and the host retries
//! the transaction (REQ-121). Begin a host transaction with `BEGIN IMMEDIATE`
//! when it will write, so two writers do not upgrade a read transaction and
//! abort each other.
#![deny(missing_docs)]

mod context;
mod error;
mod ffi;
mod search;
pub mod sql;
mod store;
mod table;
mod vec;

#[cfg(all(test, not(windows)))]
mod tests;

pub use crate::context::Context;
pub use crate::error::Error;
pub use crate::search::{
    CandidateFilter, CandidateSql, ChunkHit, DocumentHit, FUSION_DEPTH, FusedChunk, QueryEmbedding,
    Restriction, SearchRequest, SqlParam, best_document_scores, chunk_doc_ids, fts_ids, id_list,
    order_fused_chunks, reciprocal_rank_fusion, search_chunks, search_chunks_with_embedder,
    search_documents, search_documents_with_embedder, vector_ids,
};
pub use crate::store::{
    ChunkInput, Document, delete_document, heading_path_json, insert_document, replace_document,
    sha256_hex,
};
pub use crate::table::{
    Connection, Storage, Table, create_table, create_table_in, drop_table, drop_table_in,
    open_table, open_table_in,
};
pub use ragite_chunking::unicode61;
pub use ragite_chunking::{
    Chunk, ChunkContext, Chunker, DoclingChunker, DoclingDocument, HtmlChunker, MarkdownChunker,
    PlainChunker, chunk_docling, chunk_html, chunk_markdown, chunk_plain, embedding_text,
    read_docling,
};
pub use ragite_embedding::{EmbedError, Embedder, ModelDescriptor, Role};
pub use crate::vec::embedding_blob;

/// The opaque SQLite connection handle the shared SQL helpers take.
///
/// The host owns the real connection; this type exists so the SQLite extension
/// (which links the same `libsqlite3-sys`) can call the shared statement
/// helpers. Host code passes a `Connection` instead of touching this handle.
pub use crate::ffi::sqlite3;
