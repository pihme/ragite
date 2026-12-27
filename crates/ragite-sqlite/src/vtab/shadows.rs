//! Ordinary storage tables of one Document table, shared with the Rust library.
//!
//! `ragite` creates `documents`, `chunk_rows`, `meta`, `vec` and `fts` in the
//! vtab's schema (REQ-139). The extension adds the `<name>_chunks` companion
//! virtual table on top and reads the rows for its scans. A Chunk write or
//! delete goes through `ragite::insert_document`, `replace_document` and
//! `delete_document`, so both artifacts share one storage path.

use std::collections::HashMap;

use libsqlite3_sys::sqlite3;
use ragite::{Connection, ModelDescriptor, Storage, id_list};

use super::{ALLOW_CREATE, ALLOW_DROP, Row};
use crate::sql::{self, Stmt};

/// One `SELECT` list for a Chunk row joined to its Document.
const CHUNK_PROJECTION: &str =
    "c.chunk_id, c.doc_id, d.source, c.start, c.end, c.heading_path, c.text, c.meta_json";
/// One `SELECT` list for a Document row.
const DOC_PROJECTION: &str = "doc_id, text, source, format, hash";

/// Qualified names for the rows the vtab scans. The names themselves come from
/// [`Storage`], the single source of truth for the shadow-table naming scheme
/// (REQ-139). The vec and FTS names live in the shared ranking in `ragite`.
pub(super) struct Tables {
    pub(super) documents: String,
    pub(super) chunk_rows: String,
    pub(super) meta: String,
    /// Bare companion name, `<table>_chunks`.
    pub(super) companion: String,
}

pub(super) fn tables(schema: &str, table: &str) -> Tables {
    let storage = Storage::new(Some(schema), table);
    Tables {
        documents: storage.qualified(&storage.documents()),
        chunk_rows: storage.qualified(&storage.chunk_rows()),
        meta: storage.qualified(&storage.meta()),
        companion: storage.chunks(),
    }
}

/// Bare names checked before `CREATE`, in the order the storage creates them.
pub(super) fn occupied_names(table: &str) -> [String; 6] {
    Storage::new(None, table).bare_names()
}

/// Create the ordinary storage tables and the companion virtual table.
pub(super) fn create_storage(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
    descriptor: &ModelDescriptor,
) -> Result<(), String> {
    let conn = unsafe { Connection::from_raw(db.cast()) };
    ragite::create_table_in(&conn, Some(schema), table, descriptor)
        .map_err(|err| err.to_string())?;
    let storage = Storage::new(Some(schema), table);
    let companion = storage.qualified(&storage.chunks());
    let parent = super::args_parent_literal(table);
    let key = super::drop_key(schema, &storage.chunks());
    ALLOW_CREATE.lock().expect("create set").insert(key.clone());
    let created = sql::exec(db, &super::companion_create_sql(&companion, &parent));
    ALLOW_CREATE.lock().expect("create set").remove(&key);
    if let Err(err) = created {
        let _ = destroy_storage(db, schema, table);
        return Err(err);
    }
    Ok(())
}

pub(super) fn destroy_storage(db: *mut sqlite3, schema: &str, table: &str) -> Result<(), String> {
    let storage = Storage::new(Some(schema), table);
    let key = super::drop_key(schema, &storage.chunks());
    // The companion's own `xDestroy` is already running. Dropping it again
    // from here would re-enter that destroy.
    let skip_companion = super::DROPPING_COMPANION
        .lock()
        .expect("dropping set")
        .contains(&key);
    if !skip_companion {
        ALLOW_DROP.lock().expect("drop set").insert(key.clone());
        let drop_companion = sql::exec(
            db,
            &format!(
                "DROP TABLE IF EXISTS {}",
                storage.qualified(&storage.chunks())
            ),
        );
        ALLOW_DROP.lock().expect("drop set").remove(&key);
        drop_companion?;
    }
    let conn = unsafe { Connection::from_raw(db.cast()) };
    ragite::drop_table_in(&conn, Some(schema), table).map_err(|err| err.to_string())
}

/// True when `table` is a RAGite 1.1 schema. A missing table is `Ok(false)`.
/// This does not write.
pub(super) fn is_legacy_schema(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<bool, String> {
    if sql::exists(db, schema, &format!("{table}_meta"))? {
        return Ok(false);
    }
    let conn = unsafe { Connection::from_raw(db.cast()) };
    match ragite::open_table_in(&conn, Some(schema), table) {
        Err(ragite::Error::LegacySchema(_)) => Ok(true),
        Err(ragite::Error::TableMissing(_)) => Ok(false),
        Err(err) => Err(err.to_string()),
        Ok(_) => Ok(false),
    }
}

pub(super) fn legacy_message(table: &str) -> String {
    ragite::Error::LegacySchema(table.to_string()).to_string()
}

/// Fail when `table` is a RAGite 1.1 schema. A missing table is left for the
/// caller. This does not write. `xConnect` does not use this: `DROP TABLE`
/// has to connect before `xDestroy` can remove the old shadows.
pub(super) fn reject_legacy_schema(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<(), String> {
    if is_legacy_schema(db, schema, table)? {
        Err(legacy_message(table))
    } else {
        Ok(())
    }
}

/// The model descriptor stored in `<name>_meta` (REQ-130, REQ-139).
pub(super) fn read_descriptor(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<ModelDescriptor, String> {
    // 1.1 has no `<name>_meta`. Report that before SQLite says the table is missing.
    reject_legacy_schema(db, schema, table)?;
    let meta = tables(schema, table).meta;
    let stmt = Stmt::prepare(
        db,
        &format!("SELECT model_id, dimension, cosine_cutoff FROM {meta} LIMIT 1"),
    )?;
    if !stmt.step()? {
        return Err(format!("stored model is missing: {table}"));
    }
    let id = stmt
        .column_text(0)
        .ok_or_else(|| format!("stored model is missing: {table}"))?;
    let dimension = stmt.column_i64(1).max(0) as usize;
    let cutoff = stmt
        .column_double(2)
        .ok_or_else(|| format!("stored model is missing: {table}"))?;
    Ok(ModelDescriptor::new(id, dimension, cutoff))
}

pub(super) fn stored_model_id(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<String, String> {
    Ok(read_descriptor(db, schema, table)?.id().to_string())
}

pub(super) fn scan_chunks(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
) -> Result<Vec<Row>, String> {
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(db, &chunk_sql(&names, "ORDER BY c.doc_id, c.chunk_id"))?;
    read_all(&stmt, read_chunk)
}

pub(super) fn chunk_by_id(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
    chunk_id: i64,
) -> Result<Vec<Row>, String> {
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(db, &chunk_sql(&names, "WHERE c.chunk_id = ?1"))?;
    stmt.bind_i64(1, chunk_id)?;
    read_one(&stmt, read_chunk)
}

/// Rows in `chunk_ids` order. A missing id is skipped. Score stays unset.
pub(super) fn chunks_for_ids(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
    chunk_ids: &[i64],
) -> Result<Vec<Row>, String> {
    if chunk_ids.is_empty() {
        return Ok(Vec::new());
    }
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(
        db,
        &chunk_sql(
            &names,
            &format!("WHERE c.chunk_id IN ({})", id_list(chunk_ids)),
        ),
    )?;
    rows_in_order(&stmt, chunk_ids, read_chunk, chunk_id_of)
}

pub(super) fn scan_documents(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
) -> Result<Vec<Row>, String> {
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(db, &doc_sql(&names, "ORDER BY doc_id"))?;
    read_all(&stmt, read_doc)
}

pub(super) fn document_by_id(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
    doc_id: i64,
) -> Result<Vec<Row>, String> {
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(db, &doc_sql(&names, "WHERE doc_id = ?1"))?;
    stmt.bind_i64(1, doc_id)?;
    read_one(&stmt, read_doc)
}

/// Rows in `doc_ids` order. A missing id is skipped. Score stays unset.
pub(super) fn documents_for_ids(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
    doc_ids: &[i64],
) -> Result<Vec<Row>, String> {
    if doc_ids.is_empty() {
        return Ok(Vec::new());
    }
    let names = tables(schema, doc_name);
    let stmt = Stmt::prepare(
        db,
        &doc_sql(&names, &format!("WHERE doc_id IN ({})", id_list(doc_ids))),
    )?;
    rows_in_order(&stmt, doc_ids, read_doc, doc_id_of)
}

fn chunk_sql(names: &Tables, tail: &str) -> String {
    format!(
        "SELECT {CHUNK_PROJECTION} FROM {chunks} c JOIN {docs} d ON d.doc_id = c.doc_id {tail}",
        chunks = names.chunk_rows,
        docs = names.documents,
    )
}

fn doc_sql(names: &Tables, tail: &str) -> String {
    format!(
        "SELECT {DOC_PROJECTION} FROM {documents} {tail}",
        documents = names.documents,
    )
}

fn read_chunk(stmt: &Stmt) -> Row {
    Row::Chunk {
        chunk_id: stmt.column_i64(0),
        doc_id: stmt.column_i64(1),
        source: stmt.column_text(2).unwrap_or_default(),
        start: stmt.column_i64(3),
        end: stmt.column_i64(4),
        heading_path: stmt.column_text(5).unwrap_or_else(|| "[]".to_string()),
        text: stmt.column_text(6).unwrap_or_default(),
        meta_json: stmt.column_text(7),
        score: None,
    }
}

fn read_doc(stmt: &Stmt) -> Row {
    Row::Doc {
        doc_id: stmt.column_i64(0),
        text: stmt.column_text(1).unwrap_or_default(),
        source: stmt.column_text(2).unwrap_or_default(),
        format: stmt.column_text(3).unwrap_or_default(),
        hash: stmt.column_text(4).unwrap_or_default(),
        score: None,
    }
}

fn read_all(stmt: &Stmt, read: fn(&Stmt) -> Row) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    while stmt.step()? {
        rows.push(read(stmt));
    }
    Ok(rows)
}

fn read_one(stmt: &Stmt, read: fn(&Stmt) -> Row) -> Result<Vec<Row>, String> {
    if !stmt.step()? {
        return Ok(Vec::new());
    }
    Ok(vec![read(stmt)])
}

fn chunk_id_of(row: &Row) -> i64 {
    match row {
        Row::Chunk { chunk_id, .. } => *chunk_id,
        Row::Doc { .. } => 0,
    }
}

fn doc_id_of(row: &Row) -> i64 {
    match row {
        Row::Doc { doc_id, .. } => *doc_id,
        Row::Chunk { .. } => 0,
    }
}

fn rows_in_order(
    stmt: &Stmt,
    ids: &[i64],
    read: fn(&Stmt) -> Row,
    id_of: fn(&Row) -> i64,
) -> Result<Vec<Row>, String> {
    let mut by_id = HashMap::new();
    while stmt.step()? {
        let row = read(stmt);
        by_id.insert(id_of(&row), row);
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(row) = by_id.remove(id) else {
            continue;
        };
        out.push(row);
    }
    Ok(out)
}
