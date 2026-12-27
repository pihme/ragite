//! Chunk-level and grouped document-level hybrid search.
//!
//! The vector ranking (sqlite-vec, cosine distance) and the full-text ranking
//! (FTS5, `unicode61`) are fused with Reciprocal Rank Fusion, k = 60, equal
//! weights (REQ-15, REQ-132). Each ranking is cut at the fusion depth before
//! fusion. Chunk hits are ordered by score, then `doc_id`, then `chunk_id`;
//! grouped document hits carry one hit per Document, the best Chunk score and
//! up to three best passages (REQ-119, REQ-144).
//!
//! [`vector_ids`] and [`fts_ids`] are the shared ranking queries. The library's
//! [`CandidateFilter`] and the SQLite extension's pushed equalities are two
//! adapters that each narrow the candidate Chunks to a [`Restriction`] before
//! the depth cut (REQ-141).

use std::collections::{HashMap, HashSet};

use ragite_embedding::{Embedder, Role};

use crate::error::Error;
use crate::sql::Stmt;
use crate::table::{Connection, Table};

/// Chunks taken from each ranking before fusion (SPEC section 8.1).
pub const FUSION_DEPTH: usize = 50;

const RRF_K: f64 = 60.0;
const MAX_PASSAGES: usize = 3;

/// Parameter names the ranking statements bind themselves. A candidate filter
/// that uses one of them shares that SQLite parameter with the engine, so the
/// caller's value is overwritten and the filter silently runs on the engine's
/// value instead. [`reject_reserved_parameters`] reports that before binding.
const PARAM_EMBEDDING: &str = ":ragite_embedding";
const PARAM_DEPTH: &str = ":ragite_depth";
const PARAM_FTS: &str = ":ragite_fts";

/// A bound SQL parameter for a caller-supplied candidate filter (REQ-141).
#[derive(Debug, Clone, PartialEq)]
pub enum SqlParam<'a> {
    /// SQL NULL.
    Null,
    /// A signed 64-bit integer.
    Integer(i64),
    /// A floating-point number.
    Real(f64),
    /// A UTF-8 text value.
    Text(&'a str),
    /// A binary value.
    Blob(&'a [u8]),
}

/// The SQL a caller supplies to name the candidate Document set (REQ-141).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateSql<'a> {
    /// A query returning `doc_id` values, for example
    /// `SELECT doc_id FROM items WHERE kind IN (?, ?)`.
    Query(&'a str),
    /// A boolean predicate over the Documents table's `doc_id`, for example
    /// `doc_id IN (SELECT doc_id FROM items WHERE author = ?)`.
    Predicate(&'a str),
}

/// A caller-supplied SQL candidate query or predicate with bound parameters.
///
/// Ragite applies the candidate set to both the vector and full-text rankings
/// before the fusion depth cut. It embeds the SQL in those statements and does
/// not inspect the caller's tables or item fields (REQ-141). Parameters bind
/// in SQLite parameter-index order: the first entry binds parameter 1, the
/// second parameter 2, and so on. The ranking statements bind
/// `:ragite_embedding`, `:ragite_depth`, and `:ragite_fts`. A filter that uses
/// a name that search will bind fails instead of sharing that parameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandidateFilter<'a> {
    /// The query or predicate SQL.
    pub sql: CandidateSql<'a>,
    /// Bound parameters, in SQLite parameter-index order.
    pub params: &'a [SqlParam<'a>],
}

impl<'a> CandidateFilter<'a> {
    /// A complete SQL query returning `doc_id` values.
    pub fn query(sql: &'a str, params: &'a [SqlParam<'a>]) -> Self {
        Self {
            sql: CandidateSql::Query(sql),
            params,
        }
    }

    /// A boolean SQL predicate over the Documents table's `doc_id`.
    pub fn predicate(sql: &'a str, params: &'a [SqlParam<'a>]) -> Self {
        Self {
            sql: CandidateSql::Predicate(sql),
            params,
        }
    }
}

/// The candidate Chunk set a ranking is restricted to before the depth cut
/// (REQ-141).
///
/// `sql` is a SQL query returning `chunk_id` values (the `rowid` of the vec and
/// FTS tables) with positional `?` placeholders bound in order by `params`.
/// [`CandidateFilter`] (the library) and the extension's pushed equalities are
/// two adapters that each build one of these.
#[derive(Debug, Clone, PartialEq)]
pub struct Restriction<'a> {
    /// A SQL query returning `chunk_id` values, with positional `?` placeholders.
    pub sql: String,
    /// Values for the positional placeholders, in SQLite parameter order.
    pub params: &'a [SqlParam<'a>],
}

/// A caller-supplied query embedding and the model it belongs to (REQ-137).
#[derive(Debug, Clone, PartialEq)]
pub struct QueryEmbedding {
    /// The model id the vector was computed with.
    pub model_id: String,
    /// The query vector.
    pub vector: Vec<f32>,
}

/// The input to a chunk-level or grouped document-level search.
#[derive(Debug, Clone, Copy)]
pub struct SearchRequest<'a> {
    /// The query text, full-text searched without a prefix.
    pub query_text: Option<&'a str>,
    /// The query embedding, carrying its model id.
    pub query_embedding: Option<&'a QueryEmbedding>,
    /// The maximum number of hits to return. `None` returns every fused row.
    pub limit: Option<usize>,
    /// A caller-supplied SQL candidate filter applied before ranking (REQ-141).
    pub candidate_filter: Option<&'a CandidateFilter<'a>>,
}

/// One grouped document-level hit (REQ-119, REQ-144).
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentHit {
    /// The Document id.
    pub doc_id: i64,
    /// The Chunk id of the Document's best Chunk.
    pub chunk_id: i64,
    /// The Document's Score: its best Chunk's Score.
    pub score: f64,
    /// The Document's Source.
    pub source: String,
    /// Up to three best passages, ordered by Score then Chunk id.
    pub passages: Vec<ChunkHit>,
}

/// One chunk-level hit.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkHit {
    /// The Document the Chunk belongs to.
    pub doc_id: i64,
    /// The Chunk id (`rowid` of the Chunk table).
    pub chunk_id: i64,
    /// The fused Score.
    pub score: f64,
    /// The Document's Source.
    pub source: String,
    /// The Chunk text, exactly as stored.
    pub chunk: String,
    /// Inclusive Unicode-scalar offset in the Document.
    pub start: i64,
    /// Exclusive Unicode-scalar offset in the Document.
    pub end: i64,
    /// The heading path as a JSON array; `[]` for a plain Chunk.
    pub heading_path: String,
    /// The caller-supplied JSON object, or null.
    pub meta_json: Option<String>,
}

/// One fused Chunk before rows are ordered for a search surface.
///
/// The virtual-table adapter in `ragite-sqlite` uses this together with
/// [`reciprocal_rank_fusion`], [`order_fused_chunks`] and
/// [`best_document_scores`] for its SQL-constrained search (REQ-125).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FusedChunk {
    /// The Chunk id.
    pub chunk_id: i64,
    /// The Document the Chunk belongs to.
    pub doc_id: i64,
    /// The fused Score.
    pub score: f64,
}

/// Fuse two best-first rankings with Reciprocal Rank Fusion, k = 60.
///
/// Position 0 is rank 1, so its term is `1/61`. A Chunk on both lists sums its
/// terms; a Chunk on one list still scores. A repeated id keeps the rank of its
/// first occurrence (REQ-132).
pub fn reciprocal_rank_fusion(vector: &[i64], full_text: &[i64]) -> Vec<(i64, f64)> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for ids in [vector, full_text] {
        let mut seen = HashSet::new();
        for (index, id) in ids.iter().enumerate() {
            if !seen.insert(*id) {
                continue;
            }
            *scores.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + index as f64 + 1.0);
        }
    }
    scores.into_iter().collect()
}

/// Highest Score first. Equal Scores break by Document id, then Chunk id.
pub fn order_fused_chunks(chunks: &mut [FusedChunk]) {
    chunks.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.doc_id.cmp(&right.doc_id))
            .then(left.chunk_id.cmp(&right.chunk_id))
    });
}

/// One Score per Document: the best Chunk Score, not a sum.
///
/// Highest Score first. Equal Scores break by Document id (REQ-119, REQ-144).
pub fn best_document_scores(chunks: &[FusedChunk]) -> Vec<(i64, f64)> {
    let mut best: HashMap<i64, f64> = HashMap::new();
    for chunk in chunks {
        best.entry(chunk.doc_id)
            .and_modify(|score| {
                if chunk.score > *score {
                    *score = chunk.score;
                }
            })
            .or_insert(chunk.score);
    }
    let mut rows: Vec<(i64, f64)> = best.into_iter().collect();
    rows.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.0.cmp(&right.0))
    });
    rows
}

/// Search a Table's Chunks with vector and full-text ranking fused.
///
/// The query embedding is supplied by the caller in `query_embedding`
/// (REQ-137). Use [`search_chunks_with_embedder`] to let a built-in or
/// host-supplied embedder compute the query embedding from `query_text`.
pub fn search_chunks(
    conn: &Connection,
    table: &Table,
    request: &SearchRequest<'_>,
) -> Result<Vec<ChunkHit>, Error> {
    let mut hits = search_all_chunks(conn, table, None, request)?;
    if let Some(limit) = request.limit {
        hits.truncate(limit);
    }
    Ok(hits)
}

/// Search a Table's Chunks using an [`Embedder`] for query text.
///
/// When `query_embedding` is present, it is used as given and the embedder is
/// not called (REQ-131, REQ-137). Otherwise, `query_text` is embedded with
/// [`Role::Query`] when the embedder's descriptor matches the Table's model id
/// and dimension. The vector ranking always uses the cutoff recorded in the
/// Table's descriptor (REQ-115, REQ-132). A Table with a caller-supplied model
/// and no embedder still requires `query_embedding`.
pub fn search_chunks_with_embedder(
    conn: &Connection,
    table: &Table,
    embedder: &dyn Embedder,
    request: &SearchRequest<'_>,
) -> Result<Vec<ChunkHit>, Error> {
    let mut hits = search_all_chunks(conn, table, Some(embedder), request)?;
    if let Some(limit) = request.limit {
        hits.truncate(limit);
    }
    Ok(hits)
}

/// Search a Table at the Document level, grouping Chunk hits by `doc_id`.
///
/// The query embedding is supplied by the caller in `query_embedding`
/// (REQ-137). Use [`search_documents_with_embedder`] to let a built-in or
/// host-supplied embedder compute the query embedding from `query_text`.
///
/// Each Document appears once with the Score of its best Chunk and up to three
/// best passages ordered by Score. Documents are ordered by Score, then
/// `doc_id`, then the best Chunk id; `limit` counts Documents (REQ-119,
/// REQ-144).
pub fn search_documents(
    conn: &Connection,
    table: &Table,
    request: &SearchRequest<'_>,
) -> Result<Vec<DocumentHit>, Error> {
    Ok(group_document_hits(
        search_all_chunks(conn, table, None, request)?,
        request.limit,
    ))
}

/// Search a Table at the Document level using an [`Embedder`] for query text.
///
/// When `query_embedding` is present, it is used as given and the embedder is
/// not called (REQ-131, REQ-137). Otherwise, `query_text` is embedded with
/// [`Role::Query`] when the embedder's descriptor matches the Table's model id
/// and dimension. The vector ranking always uses the cutoff recorded in the
/// Table's descriptor (REQ-115, REQ-132). Hits are grouped as in
/// [`search_documents`]: one hit per Document, the best Chunk score, and up to
/// three best passages. `limit` counts Documents. Candidate filters and
/// full-text options are the same [`SearchRequest`] fields.
pub fn search_documents_with_embedder(
    conn: &Connection,
    table: &Table,
    embedder: &dyn Embedder,
    request: &SearchRequest<'_>,
) -> Result<Vec<DocumentHit>, Error> {
    Ok(group_document_hits(
        search_all_chunks(conn, table, Some(embedder), request)?,
        request.limit,
    ))
}

/// One hit per Document: the best Chunk score and up to three best passages.
fn group_document_hits(hits: Vec<ChunkHit>, limit: Option<usize>) -> Vec<DocumentHit> {
    let mut groups: HashMap<i64, Vec<ChunkHit>> = HashMap::new();
    for hit in hits {
        let passages = groups.entry(hit.doc_id).or_default();
        if passages.len() < MAX_PASSAGES {
            passages.push(hit);
        }
    }
    let mut documents: Vec<DocumentHit> = groups
        .into_iter()
        .map(|(doc_id, passages)| {
            let (chunk_id, score, source) = {
                let best = &passages[0];
                (best.chunk_id, best.score, best.source.clone())
            };
            DocumentHit {
                doc_id,
                chunk_id,
                score,
                source,
                passages,
            }
        })
        .collect();
    documents.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.doc_id.cmp(&right.doc_id))
            .then(left.chunk_id.cmp(&right.chunk_id))
    });
    if let Some(limit) = limit {
        documents.truncate(limit);
    }
    documents
}

fn search_all_chunks(
    conn: &Connection,
    table: &Table,
    embedder: Option<&dyn Embedder>,
    request: &SearchRequest<'_>,
) -> Result<Vec<ChunkHit>, Error> {
    let descriptor = table.descriptor();
    let computed;
    let embedding = match request.query_embedding {
        Some(embedding) => embedding,
        None => {
            let Some(text) = request.query_text else {
                return Err(Error::NoQuery);
            };
            let Some(embedder) = embedder else {
                // A caller-supplied model has no model code in this crate, so
                // the engine cannot compute an embedding from text (REQ-137).
                return Err(Error::EmbeddingRequired);
            };
            let embedder_descriptor = embedder.descriptor();
            if embedder_descriptor.id() != descriptor.id() {
                return Err(Error::ModelMismatch {
                    expected: descriptor.id().to_string(),
                    got: embedder_descriptor.id().to_string(),
                });
            }
            if embedder_descriptor.dimension() != descriptor.dimension() {
                return Err(Error::DimensionMismatch {
                    expected: descriptor.dimension(),
                    got: embedder_descriptor.dimension(),
                });
            }
            let vector = embedder
                .embed(text, Role::Query)
                .map_err(|err| Error::Embedding(err.message().to_string()))?;
            computed = QueryEmbedding {
                model_id: descriptor.id().to_string(),
                vector,
            };
            &computed
        }
    };
    if embedding.model_id != descriptor.id() {
        return Err(Error::ModelMismatch {
            expected: descriptor.id().to_string(),
            got: embedding.model_id.clone(),
        });
    }
    if embedding.vector.len() != descriptor.dimension() {
        return Err(Error::DimensionMismatch {
            expected: descriptor.dimension(),
            got: embedding.vector.len(),
        });
    }

    crate::vec::ensure(conn.db())?;
    let restriction = candidate_restriction(request.candidate_filter, table);
    let vector = vector_ids(
        conn,
        table,
        &embedding.vector,
        FUSION_DEPTH,
        restriction.as_ref(),
    )?;
    let full_text = match request.query_text {
        Some(text) => fts_ids(conn, table, text, FUSION_DEPTH, restriction.as_ref())?,
        None => Vec::new(),
    };
    let mut fused = attach_doc_ids(conn, table, reciprocal_rank_fusion(&vector, &full_text))?;
    order_fused_chunks(&mut fused);
    load_hits(conn, table, &fused)
}

/// The candidate Chunk ids for the vector ranking: nearest by cosine within the
/// Table's cutoff, restricted to the candidate set, capped at `depth`
/// (REQ-132).
pub fn vector_ids(
    conn: &Connection,
    table: &Table,
    vector: &[f32],
    depth: usize,
    restriction: Option<&Restriction<'_>>,
) -> Result<Vec<i64>, Error> {
    if let Some(restriction) = restriction {
        reject_reserved_parameters(conn, restriction, &[PARAM_EMBEDDING, PARAM_DEPTH])?;
    }
    let vec_table = table.qualified(&table.vec_table());
    let sql = match restriction {
        Some(r) => format!(
            "WITH candidates(chunk_id) AS ({restriction}) \
             SELECT rowid, distance FROM {vec_table} \
             WHERE embedding MATCH {PARAM_EMBEDDING} AND k = {PARAM_DEPTH} \
               AND rowid IN (SELECT chunk_id FROM candidates) \
             ORDER BY distance",
            restriction = r.sql,
        ),
        None => format!(
            "SELECT rowid, distance FROM {vec_table} \
             WHERE embedding MATCH {PARAM_EMBEDDING} AND k = {PARAM_DEPTH} \
             ORDER BY distance"
        ),
    };
    let stmt = conn.prepare(&sql)?;
    bind_restriction(&stmt, restriction)?;
    let embedding_index = stmt.bind_parameter_index(PARAM_EMBEDDING)?;
    stmt.bind_blob(embedding_index, &crate::vec::embedding_blob(vector))?;
    let depth_index = stmt.bind_parameter_index(PARAM_DEPTH)?;
    stmt.bind_i64(depth_index, depth as i64)?;
    let cutoff = table.descriptor().cosine_cutoff();
    let mut ids = Vec::new();
    while stmt.step()? {
        // NULL (undefined cosine) and NaN are not <= the cutoff.
        let Some(distance) = stmt.column_double(1) else {
            continue;
        };
        if distance.is_nan() || distance > cutoff {
            continue;
        }
        ids.push(stmt.column_i64(0));
    }
    Ok(ids)
}

/// The candidate Chunk ids for the full-text ranking: BM25 over every token of
/// `text`, restricted to the candidate set, capped at `depth` (REQ-75).
pub fn fts_ids(
    conn: &Connection,
    table: &Table,
    text: &str,
    depth: usize,
    restriction: Option<&Restriction<'_>>,
) -> Result<Vec<i64>, Error> {
    if let Some(restriction) = restriction {
        reject_reserved_parameters(conn, restriction, &[PARAM_FTS, PARAM_DEPTH])?;
    }
    let tokens = ragite_chunking::unicode61::tokens(text);
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let fts = table.qualified(&table.fts_table());
    // MATCH and bm25() name the FTS table without a schema prefix.
    let fts_bare = table.storage().fts_match();
    let sql = match restriction {
        Some(r) => format!(
            "WITH candidates(chunk_id) AS ({restriction}) \
             SELECT rowid FROM {fts} WHERE {fts_bare} MATCH {PARAM_FTS} \
               AND rowid IN (SELECT chunk_id FROM candidates) \
             ORDER BY bm25({fts_bare}) LIMIT {PARAM_DEPTH}",
            restriction = r.sql,
        ),
        None => format!(
            "SELECT rowid FROM {fts} WHERE {fts_bare} MATCH {PARAM_FTS} \
             ORDER BY bm25({fts_bare}) LIMIT {PARAM_DEPTH}"
        ),
    };
    let stmt = conn.prepare(&sql)?;
    bind_restriction(&stmt, restriction)?;
    let fts_index = stmt.bind_parameter_index(PARAM_FTS)?;
    stmt.bind_text(fts_index, &fts_and(&tokens))?;
    let depth_index = stmt.bind_parameter_index(PARAM_DEPTH)?;
    stmt.bind_i64(depth_index, depth as i64)?;
    let mut ids = Vec::new();
    while stmt.step()? {
        ids.push(stmt.column_i64(0));
    }
    Ok(ids)
}

/// The Document id of each Chunk id, for the given Chunk ids.
pub fn chunk_doc_ids(
    conn: &Connection,
    table: &Table,
    ids: &[i64],
) -> Result<HashMap<i64, i64>, Error> {
    let mut map = HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let stmt = conn.prepare(&format!(
        "SELECT chunk_id, doc_id FROM {chunk_rows} WHERE chunk_id IN ({})",
        id_list(ids)
    ))?;
    while stmt.step()? {
        map.insert(stmt.column_i64(0), stmt.column_i64(1));
    }
    Ok(map)
}

/// The chunk-id restriction a [`CandidateFilter`] names, or `None` for a full
/// search over every Chunk.
fn candidate_restriction<'a>(
    candidate: Option<&'a CandidateFilter<'a>>,
    table: &Table,
) -> Option<Restriction<'a>> {
    let candidate = candidate?;
    let sql = match candidate.sql {
        CandidateSql::Query(sql) => {
            let chunk_rows = table.qualified(&table.chunk_rows_table());
            format!(
                "SELECT chunk_id FROM {chunk_rows} WHERE doc_id IN ({})",
                strip_sql_terminator(sql)
            )
        }
        CandidateSql::Predicate(sql) => {
            let chunk_rows = table.qualified(&table.chunk_rows_table());
            let documents = table.qualified(&table.documents_table());
            format!(
                "SELECT chunk_id FROM {chunk_rows} WHERE doc_id IN \
                 (SELECT doc_id FROM {documents} WHERE ({}))",
                strip_sql_terminator(sql)
            )
        }
    };
    Some(Restriction {
        sql,
        params: candidate.params,
    })
}

fn strip_sql_terminator(sql: &str) -> &str {
    let mut trimmed = sql.trim();
    while let Some(rest) = trimmed.strip_suffix(';') {
        trimmed = rest.trim_end();
    }
    trimmed
}

/// Fail when `restriction` uses a name in `reserved`.
///
/// SQLite keeps one slot per name. Preparing the restriction by itself asks
/// SQLite which names are real parameters, so a mention inside a string or a
/// comment is not a collision.
fn reject_reserved_parameters(
    conn: &Connection,
    restriction: &Restriction<'_>,
    reserved: &[&str],
) -> Result<(), Error> {
    let probe = conn.prepare(&restriction.sql)?;
    for name in reserved {
        if probe.bind_parameter_index(name).is_ok() {
            return Err(Error::Sql(format!(
                "candidate filter uses reserved parameter {name}"
            )));
        }
    }
    Ok(())
}

/// Bind a restriction's parameters at positions 1, 2, ... before the ranking's
/// own named parameters, which are looked up by name.
fn bind_restriction(stmt: &Stmt, restriction: Option<&Restriction<'_>>) -> Result<(), Error> {
    let Some(restriction) = restriction else {
        return Ok(());
    };
    for (offset, param) in restriction.params.iter().enumerate() {
        let index = i32::try_from(offset + 1)
            .map_err(|_| Error::Sql("too many restriction parameters".to_string()))?;
        match param {
            SqlParam::Null => stmt.bind_null(index)?,
            SqlParam::Integer(value) => stmt.bind_i64(index, *value)?,
            SqlParam::Real(value) => stmt.bind_double(index, *value)?,
            SqlParam::Text(value) => stmt.bind_text(index, value)?,
            SqlParam::Blob(value) => stmt.bind_blob(index, value)?,
        }
    }
    Ok(())
}

/// AND of the query's tokens, each quoted so FTS5 sees no syntax (REQ-75).
fn fts_and(tokens: &[String]) -> String {
    let mut query = String::new();
    for (index, token) in tokens.iter().enumerate() {
        if index > 0 {
            query.push_str(" AND ");
        }
        query.push('"');
        for ch in token.chars() {
            if ch == '"' {
                query.push('"');
            }
            query.push(ch);
        }
        query.push('"');
    }
    query
}

fn attach_doc_ids(
    conn: &Connection,
    table: &Table,
    fused: Vec<(i64, f64)>,
) -> Result<Vec<FusedChunk>, Error> {
    let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
    let doc_of = chunk_doc_ids(conn, table, &ids)?;
    let mut out = Vec::with_capacity(fused.len());
    for (chunk_id, score) in fused {
        if let Some(doc_id) = doc_of.get(&chunk_id) {
            out.push(FusedChunk {
                chunk_id,
                doc_id: *doc_id,
                score,
            });
        }
    }
    Ok(out)
}

fn load_hits(
    conn: &Connection,
    table: &Table,
    chunks: &[FusedChunk],
) -> Result<Vec<ChunkHit>, Error> {
    if chunks.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = chunks.iter().map(|chunk| chunk.chunk_id).collect();
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let documents = table.qualified(&table.documents_table());
    let stmt = conn.prepare(
        &format!(
            "SELECT c.chunk_id, c.doc_id, d.source, c.start, c.end, c.heading_path, c.text, c.meta_json \
             FROM {chunk_rows} c JOIN {documents} d ON d.doc_id = c.doc_id \
             WHERE c.chunk_id IN ({})",
            id_list(&ids)
        ),
    )?;
    let mut by_id = HashMap::new();
    while stmt.step()? {
        let chunk_id = stmt.column_i64(0);
        by_id.insert(
            chunk_id,
            ChunkHit {
                doc_id: stmt.column_i64(1),
                chunk_id,
                score: 0.0,
                source: stmt.column_text(2).unwrap_or_default(),
                start: stmt.column_i64(3),
                end: stmt.column_i64(4),
                heading_path: stmt.column_text(5).unwrap_or_else(|| "[]".to_string()),
                chunk: stmt.column_text(6).unwrap_or_default(),
                meta_json: stmt.column_text(7),
            },
        );
    }
    let mut out = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        let Some(mut hit) = by_id.remove(&chunk.chunk_id) else {
            continue;
        };
        hit.score = chunk.score;
        out.push(hit);
    }
    Ok(out)
}

/// A comma-separated list of ids for an `IN (...)` clause.
pub fn id_list(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}
