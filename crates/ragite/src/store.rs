//! Writing a Document, its Chunks and their embeddings.
//!
//! Every statement runs on the host's connection inside the host's transaction
//! (REQ-126). Ragite validates embeddings against the Table's descriptor,
//! stores the vectors supplied and makes no network call (REQ-136).

use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::sql::{self, Stmt};
use crate::table::{Connection, Table};

/// The Document fields a host supplies. Chunks are passed separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Document<'a> {
    /// The opaque Source the application attaches to the Document.
    pub source: &'a str,
    /// The whole stored text.
    pub text: &'a str,
    /// The canonical media type.
    pub format: &'a str,
}

/// One pre-cut Chunk with its caller-supplied embedding.
///
/// The boundaries, offsets, heading path and metadata are stored as supplied
/// (REQ-128, REQ-129). The embedding carries no prefix and is stored as given
/// (REQ-131). The model id and vector length are validated against the
/// Table's descriptor before anything is written (REQ-136).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkInput<'a> {
    /// The Chunk text.
    pub text: &'a str,
    /// Inclusive Unicode-scalar index in the Document.
    pub start: usize,
    /// Exclusive Unicode-scalar index in the Document.
    pub end: usize,
    /// The titles above the Chunk, outermost first.
    pub heading_path: &'a [String],
    /// A caller-supplied JSON object, stored verbatim.
    pub meta_json: Option<&'a str>,
    /// The model id the embedding was computed with.
    pub model_id: &'a str,
    /// The caller's embedding for this Chunk.
    pub embedding: &'a [f32],
}

/// Store a new Document and its Chunks. Returns the new `doc_id`.
pub fn insert_document(
    conn: &Connection,
    table: &Table,
    document: &Document<'_>,
    chunks: &[ChunkInput<'_>],
) -> Result<i64, Error> {
    validate_embeddings(table, chunks)?;
    let documents = table.qualified(&table.documents_table());
    let stmt = Stmt::prepare(
        conn.db(),
        &format!("INSERT INTO {documents} (source, text, format, hash) VALUES (?1, ?2, ?3, ?4)"),
    )?;
    stmt.bind_text(1, document.source)?;
    stmt.bind_text(2, document.text)?;
    stmt.bind_text(3, document.format)?;
    stmt.bind_text(4, &sha256_hex(document.text))?;
    stmt.step()?;
    let doc_id = sql::last_insert_rowid(conn.db());
    insert_chunks(conn, table, doc_id, chunks)?;
    Ok(doc_id)
}

/// Replace a Document's fields and all of its Chunks. The `doc_id` is stable.
pub fn replace_document(
    conn: &Connection,
    table: &Table,
    doc_id: i64,
    document: &Document<'_>,
    chunks: &[ChunkInput<'_>],
) -> Result<(), Error> {
    validate_embeddings(table, chunks)?;
    let documents = table.qualified(&table.documents_table());
    let update = Stmt::prepare(
        conn.db(),
        &format!(
            "UPDATE {documents} SET source = ?1, text = ?2, format = ?3, hash = ?4 WHERE doc_id = ?5"
        ),
    )?;
    update.bind_text(1, document.source)?;
    update.bind_text(2, document.text)?;
    update.bind_text(3, document.format)?;
    update.bind_text(4, &sha256_hex(document.text))?;
    update.bind_i64(5, doc_id)?;
    update.step()?;
    if sql::changes(conn.db()) == 0 {
        return Err(Error::Sql(format!("document {doc_id} does not exist")));
    }
    delete_chunks(conn, table, doc_id)?;
    insert_chunks(conn, table, doc_id, chunks)?;
    Ok(())
}

/// Delete a Document and all of its Chunks. A missing `doc_id` is a no-op.
pub fn delete_document(conn: &Connection, table: &Table, doc_id: i64) -> Result<(), Error> {
    delete_chunks(conn, table, doc_id)?;
    let documents = table.qualified(&table.documents_table());
    let stmt = Stmt::prepare(
        conn.db(),
        &format!("DELETE FROM {documents} WHERE doc_id = ?1"),
    )?;
    stmt.bind_i64(1, doc_id)?;
    stmt.step()?;
    Ok(())
}

fn validate_embeddings(table: &Table, chunks: &[ChunkInput<'_>]) -> Result<(), Error> {
    let descriptor = table.descriptor();
    for chunk in chunks {
        if chunk.model_id != descriptor.id() {
            return Err(Error::ModelMismatch {
                expected: descriptor.id().to_string(),
                got: chunk.model_id.to_string(),
            });
        }
        if chunk.embedding.len() != descriptor.dimension() {
            return Err(Error::DimensionMismatch {
                expected: descriptor.dimension(),
                got: chunk.embedding.len(),
            });
        }
    }
    Ok(())
}

fn insert_chunks(
    conn: &Connection,
    table: &Table,
    doc_id: i64,
    chunks: &[ChunkInput<'_>],
) -> Result<(), Error> {
    crate::vec::ensure(conn.db())?;
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let vec_table = table.qualified(&table.vec_table());
    let fts = table.qualified(&table.fts_table());
    for chunk in chunks {
        let insert = Stmt::prepare(
            conn.db(),
            &format!(
                "INSERT INTO {chunk_rows} (doc_id, start, end, heading_path, text, meta_json) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
            ),
        )?;
        insert.bind_i64(1, doc_id)?;
        insert.bind_i64(2, chunk.start as i64)?;
        insert.bind_i64(3, chunk.end as i64)?;
        insert.bind_text(4, &heading_path_json(chunk.heading_path))?;
        insert.bind_text(5, chunk.text)?;
        match chunk.meta_json {
            Some(meta) => insert.bind_text(6, meta)?,
            None => insert.bind_null(6)?,
        }
        insert.step()?;
        let chunk_id = sql::last_insert_rowid(conn.db());

        let vec_insert = Stmt::prepare(
            conn.db(),
            &format!("INSERT INTO {vec_table} (rowid, embedding) VALUES (?1, ?2)"),
        )?;
        vec_insert.bind_i64(1, chunk_id)?;
        vec_insert.bind_blob(2, &crate::vec::embedding_blob(chunk.embedding))?;
        vec_insert.step()?;

        let indexed = ragite_chunking::embedding_text(chunk.heading_path, chunk.text);
        let fts_insert = Stmt::prepare(
            conn.db(),
            &format!("INSERT INTO {fts} (rowid, text) VALUES (?1, ?2)"),
        )?;
        fts_insert.bind_i64(1, chunk_id)?;
        fts_insert.bind_text(2, &indexed)?;
        fts_insert.step()?;
    }
    Ok(())
}

fn delete_chunks(conn: &Connection, table: &Table, doc_id: i64) -> Result<(), Error> {
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let vec_table = table.qualified(&table.vec_table());
    let fts = table.qualified(&table.fts_table());
    let select = Stmt::prepare(
        conn.db(),
        &format!("SELECT chunk_id FROM {chunk_rows} WHERE doc_id = ?1"),
    )?;
    select.bind_i64(1, doc_id)?;
    let mut ids = Vec::new();
    while select.step()? {
        ids.push(select.column_i64(0));
    }
    for chunk_id in ids {
        let vec_delete = Stmt::prepare(
            conn.db(),
            &format!("DELETE FROM {vec_table} WHERE rowid = ?1"),
        )?;
        vec_delete.bind_i64(1, chunk_id)?;
        vec_delete.step()?;
        let fts_delete = Stmt::prepare(conn.db(), &format!("DELETE FROM {fts} WHERE rowid = ?1"))?;
        fts_delete.bind_i64(1, chunk_id)?;
        fts_delete.step()?;
    }
    let rows = Stmt::prepare(
        conn.db(),
        &format!("DELETE FROM {chunk_rows} WHERE doc_id = ?1"),
    )?;
    rows.bind_i64(1, doc_id)?;
    rows.step()?;
    Ok(())
}

/// SHA-256 of the UTF-8 bytes of `text`, as 64 lowercase hex characters.
pub fn sha256_hex(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// A JSON array of strings, outermost heading first (REQ-129).
pub fn heading_path_json(titles: &[String]) -> String {
    serde_json::to_string(titles).unwrap_or_else(|_| "[]".to_string())
}
