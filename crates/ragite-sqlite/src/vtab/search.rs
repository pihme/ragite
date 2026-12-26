//! MATCH on a Document table or its companion.
//! The virtual-table callbacks pass the query, the usable equalities, and the
//! surface. This module encodes that plan into `idxStr`, decodes it, and runs
//! the shared ranking in `ragite` against a [`Restriction`] built from the
//! pushed equalities.

use std::ffi::{CStr, c_char, c_int};

use libsqlite3_sys::{
    SQLITE_BLOB, SQLITE_DONE, SQLITE_FLOAT, SQLITE_INTEGER, SQLITE_NULL, SQLITE_OK, SQLITE_TEXT,
    sqlite3, sqlite3_value, sqlite3_value_blob, sqlite3_value_bytes, sqlite3_value_double,
    sqlite3_value_int64, sqlite3_value_text, sqlite3_value_type,
};
use ragite::{
    FUSION_DEPTH, FusedChunk, Restriction, Role, SqlParam, best_document_scores, chunk_doc_ids,
    fts_ids, order_fused_chunks, reciprocal_rank_fusion, vector_ids,
};

use super::{
    COL_C_DOC, COL_C_SOURCE, COL_CHUNK, COL_DOC_ID, COL_END, COL_FORMAT, COL_HASH, COL_META,
    COL_PATH, COL_SOURCE, COL_START, COL_TEXT, Row,
};

unsafe extern "C" {
    fn ragite_vtab_in_first(value: *mut sqlite3_value, out: *mut *mut sqlite3_value) -> c_int;
    fn ragite_vtab_in_next(value: *mut sqlite3_value, out: *mut *mut sqlite3_value) -> c_int;
}

/// Document table, or the read-only companion that lists its Chunks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    Document,
    Companion,
}

/// One `=` or `IN` that SQLite marked usable.
#[derive(Clone, Copy)]
pub(super) struct UsableEq {
    pub(super) column: c_int,
    pub(super) in_list: bool,
}

/// Consumed equalities, and the `idxStr` that carries them to `xFilter`.
pub(super) struct MatchPlan {
    /// Indexes into the offered list, in argv order after the MATCH argument.
    pub(super) consumed: Vec<usize>,
    /// Comma-separated column list. `None` when the search is not narrowed.
    pub(super) idx_str: Option<String>,
    pub(super) estimated_cost: f64,
    pub(super) estimated_rows: i64,
}

struct Table<'a> {
    db: *mut sqlite3,
    schema: &'a str,
    doc_name: &'a str,
    surface: Surface,
}

/// A value from a pushed equality, materialized from its `sqlite3_value` so it
/// can be bound as a [`SqlParam`]. The original type is preserved so a text
/// `'2'` stays text and an integer `2` stays integer (REQ-96).
enum OwnedValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl OwnedValue {
    fn from_value(value: *mut sqlite3_value) -> OwnedValue {
        match unsafe { sqlite3_value_type(value) } {
            SQLITE_NULL => OwnedValue::Null,
            SQLITE_INTEGER => OwnedValue::Integer(unsafe { sqlite3_value_int64(value) }),
            SQLITE_FLOAT => OwnedValue::Real(unsafe { sqlite3_value_double(value) }),
            SQLITE_TEXT => OwnedValue::Text(text(value)),
            SQLITE_BLOB => OwnedValue::Blob(blob(value)),
            _ => OwnedValue::Null,
        }
    }

    fn as_sql_param(&self) -> SqlParam<'_> {
        match self {
            OwnedValue::Null => SqlParam::Null,
            OwnedValue::Integer(value) => SqlParam::Integer(*value),
            OwnedValue::Real(value) => SqlParam::Real(*value),
            OwnedValue::Text(value) => SqlParam::Text(value),
            OwnedValue::Blob(value) => SqlParam::Blob(value),
        }
    }
}

fn text(value: *mut sqlite3_value) -> String {
    unsafe {
        let ptr = sqlite3_value_text(value);
        let n = sqlite3_value_bytes(value) as usize;
        if ptr.is_null() {
            return String::new();
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(ptr.cast::<u8>(), n)).into_owned()
    }
}

fn blob(value: *mut sqlite3_value) -> Vec<u8> {
    unsafe {
        let ptr = sqlite3_value_blob(value);
        let n = sqlite3_value_bytes(value) as usize;
        if ptr.is_null() {
            return Vec::new();
        }
        std::slice::from_raw_parts(ptr.cast::<u8>(), n).to_vec()
    }
}

struct PushedTerm {
    column: c_int,
    values: Vec<OwnedValue>,
}

/// Columns whose `=` or `IN` can select Chunks before the depth is counted.
/// `score` is omitted on both tables. The companion does not expose `format` or `hash`.
pub(super) fn narrows(surface: Surface, column: c_int) -> bool {
    if surface == Surface::Companion {
        column == -1
            || column == COL_CHUNK
            || column == COL_C_DOC
            || column == COL_C_SOURCE
            || column == COL_START
            || column == COL_END
            || column == COL_PATH
            || column == COL_META
    } else {
        column == -1
            || column == COL_DOC_ID
            || column == COL_TEXT
            || column == COL_SOURCE
            || column == COL_FORMAT
            || column == COL_HASH
    }
}

pub(super) fn plan(surface: Surface, offered: &[UsableEq]) -> MatchPlan {
    let mut consumed = Vec::new();
    let mut columns = Vec::new();
    for (index, eq) in offered.iter().enumerate() {
        if !narrows(surface, eq.column) {
            continue;
        }
        consumed.push(index);
        let token = if eq.in_list {
            format!("i{}", eq.column)
        } else {
            eq.column.to_string()
        };
        columns.push(token);
    }
    // The unconstrained plan must cost more than one that also consumes a
    // column constraint. When the costs are equal, SQLite keeps only the
    // plan with fewer tables, and that plan is the unconstrained MATCH.
    // An inner join then misses rows that the same join returns as a
    // CROSS JOIN (REQ-102).
    let estimated_cost = if columns.is_empty() {
        1_000_000.0
    } else {
        10.0
    };
    let idx_str = if columns.is_empty() {
        None
    } else {
        Some(columns.join(","))
    };
    MatchPlan {
        consumed,
        idx_str,
        estimated_cost,
        estimated_rows: FUSION_DEPTH as i64,
    }
}

/// Ordered rows for one MATCH. `idx_str` is null when the search is not narrowed.
/// `argv[0]` is the query value; the following arguments are the consumed equalities.
pub(super) fn rows(
    db: *mut sqlite3,
    schema: &str,
    doc_name: &str,
    surface: Surface,
    query: &str,
    idx_str: *const c_char,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
) -> Result<Vec<Row>, String> {
    let eqs = match pushed_eqs(idx_str, argc, argv)? {
        Some(eqs) => eqs,
        None => return Ok(Vec::new()),
    };
    let table = Table {
        db,
        schema,
        doc_name,
        surface,
    };
    search_rows(&table, query, &eqs)
}

fn search_rows(table: &Table<'_>, query: &str, eqs: &[PushedTerm]) -> Result<Vec<Row>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let descriptor = super::stored_descriptor(table.db, table.schema, table.doc_name)?;
    let model = super::require_builtin(&descriptor)?;
    let query_vector = model
        .embed(query, Role::Query)
        .map_err(|err| err.message().to_string())?;
    let depth = FUSION_DEPTH;
    let conn = super::connection(table.db);
    let shared = super::open_shared(table.db, table.schema, table.doc_name)?;
    let mut sql_params: Vec<SqlParam<'_>> = Vec::new();
    let restriction = build_restriction(&shared, table.surface, eqs, &mut sql_params)?;
    let vector = vector_ids(&conn, &shared, &query_vector, depth, restriction.as_ref())
        .map_err(|err| err.to_string())?;
    let full_text = fts_ids(&conn, &shared, query, depth, restriction.as_ref())
        .map_err(|err| err.to_string())?;
    let fused = reciprocal_rank_fusion(&vector, &full_text);
    let chunk_ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
    let doc_of = chunk_doc_ids(&conn, &shared, &chunk_ids).map_err(|err| err.to_string())?;
    let mut chunks = Vec::new();
    for (chunk_id, score) in fused {
        let Some(doc_id) = doc_of.get(&chunk_id).copied() else {
            continue;
        };
        chunks.push(FusedChunk {
            chunk_id,
            doc_id,
            score,
        });
    }
    if table.surface == Surface::Companion {
        order_fused_chunks(&mut chunks);
        load_scored_chunks(table, &chunks)
    } else {
        load_scored_docs(table, &best_document_scores(&chunks))
    }
}

/// `idxStr` lists consumed constraints, in argv order after the MATCH argument.
/// A token `iN` is an `IN` list on column N. Any other token is `=` on that column.
/// `Ok(None)` means the constraints match no stored value.
fn pushed_eqs(
    idx_str: *const c_char,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
) -> Result<Option<Vec<PushedTerm>>, String> {
    if idx_str.is_null() {
        return Ok(Some(Vec::new()));
    }
    let text = unsafe { CStr::from_ptr(idx_str) }.to_string_lossy();
    if text.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut eqs = Vec::new();
    for (offset, part) in text.split(',').enumerate() {
        let in_list = part.starts_with('i');
        let number = if in_list { &part[1..] } else { part };
        let column = number
            .parse::<c_int>()
            .map_err(|_| format!("search plan is invalid: {text}"))?;
        let argv_index = 1 + offset as isize;
        if argv.is_null() || argv_index >= argc as isize {
            return Err(format!("search plan is invalid: {text}"));
        }
        let value = unsafe { *argv.offset(argv_index) };
        if value.is_null() {
            return Err(format!("search plan is invalid: {text}"));
        }
        let values = if in_list {
            in_values(value)?
        } else if unsafe { sqlite3_value_type(value) } == SQLITE_NULL {
            return Ok(None);
        } else {
            vec![OwnedValue::from_value(value)]
        };
        if values.is_empty() {
            return Ok(None);
        }
        eqs.push(PushedTerm { column, values });
    }
    Ok(Some(eqs))
}

fn in_values(handle: *mut sqlite3_value) -> Result<Vec<OwnedValue>, String> {
    let mut values = Vec::new();
    let mut item = std::ptr::null_mut();
    let mut rc = unsafe { ragite_vtab_in_first(handle, &mut item) };
    while rc == SQLITE_OK && !item.is_null() {
        if unsafe { sqlite3_value_type(item) } != SQLITE_NULL {
            values.push(OwnedValue::from_value(item));
        }
        rc = unsafe { ragite_vtab_in_next(handle, &mut item) };
    }
    if rc != SQLITE_DONE && rc != SQLITE_OK {
        return Err("search constraint list failed".to_string());
    }
    Ok(values)
}

/// The chunk-id [`Restriction`] the pushed equalities name, or `None` when the
/// search is not narrowed. The values are materialized into `sql_params`, whose
/// storage must outlive the returned restriction.
fn build_restriction<'a>(
    table: &'a ragite::Table,
    surface: Surface,
    eqs: &'a [PushedTerm],
    sql_params: &'a mut Vec<SqlParam<'a>>,
) -> Result<Option<Restriction<'a>>, String> {
    if eqs.is_empty() {
        return Ok(None);
    }
    let storage = table.storage();
    let chunk_rows = storage.qualified(&storage.chunk_rows());
    let documents = storage.qualified(&storage.documents());
    let mut terms = Vec::with_capacity(eqs.len());
    let mut next_param = 1usize;
    for eq in eqs {
        let expr = column_expr(surface, eq.column)?;
        let start = next_param;
        for value in &eq.values {
            sql_params.push(value.as_sql_param());
            next_param += 1;
        }
        if eq.values.len() == 1 {
            terms.push(format!("{expr} = ?{start}"));
        } else {
            let list = (start..next_param)
                .map(|p| format!("?{p}"))
                .collect::<Vec<_>>()
                .join(", ");
            terms.push(format!("{expr} IN ({list})"));
        }
    }
    let sql = format!(
        "SELECT c.chunk_id FROM {chunk_rows} c JOIN {documents} d ON d.doc_id = c.doc_id WHERE {}",
        terms.join(" AND ")
    );
    Ok(Some(Restriction {
        sql,
        params: sql_params,
    }))
}

fn column_expr(surface: Surface, column: c_int) -> Result<&'static str, String> {
    let chunks = surface == Surface::Companion;
    Ok(match (chunks, column) {
        (true, COL_C_SOURCE) | (false, COL_SOURCE) => "d.source",
        (true, COL_CHUNK) => "c.text",
        (true, -1) => "c.chunk_id",
        (true, COL_C_DOC) => "c.doc_id",
        (true, COL_START) => "c.start",
        (true, COL_END) => "c.\"end\"",
        (true, COL_PATH) => "c.heading_path",
        (true, COL_META) => "c.meta_json",
        (false, -1) | (false, COL_DOC_ID) => "d.doc_id",
        (false, COL_TEXT) => "d.text",
        (false, COL_FORMAT) => "d.format",
        (false, COL_HASH) => "d.hash",
        _ => return Err("search plan is invalid".to_string()),
    })
}

fn load_scored_chunks(table: &Table<'_>, chunks: &[FusedChunk]) -> Result<Vec<Row>, String> {
    let ids: Vec<i64> = chunks.iter().map(|chunk| chunk.chunk_id).collect();
    let rows = super::shadows::chunks_for_ids(table.db, table.schema, table.doc_name, &ids)?;
    let mut by_id = std::collections::HashMap::new();
    for row in rows {
        if let Row::Chunk { chunk_id, .. } = &row {
            by_id.insert(*chunk_id, row);
        }
    }
    let mut out = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let Some(mut row) = by_id.remove(&chunk.chunk_id) else {
            continue;
        };
        if let Row::Chunk { score, .. } = &mut row {
            *score = Some(chunk.score);
        }
        out.push(row);
    }
    Ok(out)
}

fn load_scored_docs(table: &Table<'_>, docs: &[(i64, f64)]) -> Result<Vec<Row>, String> {
    let ids: Vec<i64> = docs.iter().map(|(id, _)| *id).collect();
    let rows = super::shadows::documents_for_ids(table.db, table.schema, table.doc_name, &ids)?;
    let mut by_id = std::collections::HashMap::new();
    for row in rows {
        if let Row::Doc { doc_id, .. } = &row {
            by_id.insert(*doc_id, row);
        }
    }
    let mut out = Vec::with_capacity(docs.len());
    for (doc_id, score) in docs {
        let Some(mut row) = by_id.remove(doc_id) else {
            continue;
        };
        if let Row::Doc { score: slot, .. } = &mut row {
            *slot = Some(*score);
        }
        out.push(row);
    }
    Ok(out)
}
