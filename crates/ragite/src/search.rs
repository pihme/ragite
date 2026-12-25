//! Chunk-level and grouped document-level hybrid search.
//!
//! The vector ranking (sqlite-vec, cosine distance) and the full-text ranking
//! (FTS5, `unicode61`) are fused with Reciprocal Rank Fusion, k = 60, equal
//! weights (REQ-15, REQ-132). Each ranking is cut at the fusion depth before
//! fusion. Chunk hits are ordered by score, then `doc_id`, then `chunk_id`;
//! grouped document hits carry one hit per Document, the best Chunk score and
//! up to three best passages (REQ-119, REQ-144).

use std::collections::{HashMap, HashSet};

use crate::error::Error;
use crate::sql::{Stmt, quote_ident};
use crate::table::{Connection, Table};

/// Chunks taken from each ranking before fusion (SPEC section 8.1).
pub const FUSION_DEPTH: usize = 50;

const RRF_K: f64 = 60.0;
const MAX_PASSAGES: usize = 3;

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

struct FusedChunk {
    chunk_id: i64,
    doc_id: i64,
    score: f64,
}

/// Search a Table's Chunks with vector and full-text ranking fused.
pub fn search_chunks(
    conn: &Connection,
    table: &Table,
    request: &SearchRequest<'_>,
) -> Result<Vec<ChunkHit>, Error> {
    let mut hits = search_all_chunks(conn, table, request)?;
    if let Some(limit) = request.limit {
        hits.truncate(limit);
    }
    Ok(hits)
}

/// Search a Table at the Document level, grouping Chunk hits by `doc_id`.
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
    let hits = search_all_chunks(conn, table, request)?;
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
    if let Some(limit) = request.limit {
        documents.truncate(limit);
    }
    Ok(documents)
}

fn search_all_chunks(
    conn: &Connection,
    table: &Table,
    request: &SearchRequest<'_>,
) -> Result<Vec<ChunkHit>, Error> {
    let embedding = match request.query_embedding {
        Some(embedding) => embedding,
        None => {
            if request.query_text.is_none() {
                return Err(Error::NoQuery);
            }
            // No built-in model is registered in this crate, so the engine
            // cannot compute a query embedding from text (REQ-137).
            return Err(Error::EmbeddingRequired);
        }
    };
    let descriptor = table.descriptor();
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
    let vector = vector_ids(conn, table, &embedding.vector, FUSION_DEPTH)?;
    let full_text = match request.query_text {
        Some(text) => fts_ids(conn, table, text, FUSION_DEPTH)?,
        None => Vec::new(),
    };
    let mut fused = attach_doc_ids(conn, table, reciprocal_rank_fusion(&vector, &full_text))?;
    fused.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.doc_id.cmp(&right.doc_id))
            .then(left.chunk_id.cmp(&right.chunk_id))
    });
    load_hits(conn, table, &fused)
}

fn vector_ids(
    conn: &Connection,
    table: &Table,
    vector: &[f32],
    depth: usize,
) -> Result<Vec<i64>, Error> {
    let vec_table = quote_ident(&table.vec_table());
    let stmt = Stmt::prepare(
        conn.db(),
        &format!(
            "SELECT rowid, distance FROM {vec_table} \
             WHERE embedding MATCH ?1 AND k = ?2 ORDER BY distance"
        ),
    )?;
    stmt.bind_blob(1, &crate::vec::embedding_blob(vector))?;
    stmt.bind_i64(2, depth as i64)?;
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

fn fts_ids(conn: &Connection, table: &Table, text: &str, depth: usize) -> Result<Vec<i64>, Error> {
    let tokens = ragite_chunking::unicode61::tokens(text);
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let fts = quote_ident(&table.fts_table());
    let stmt = Stmt::prepare(
        conn.db(),
        &format!(
            "SELECT rowid FROM {fts} WHERE {fts} MATCH ?1 \
             ORDER BY bm25({fts}) LIMIT ?2"
        ),
    )?;
    stmt.bind_text(1, &fts_and(&tokens))?;
    stmt.bind_i64(2, depth as i64)?;
    let mut ids = Vec::new();
    while stmt.step()? {
        ids.push(stmt.column_i64(0));
    }
    Ok(ids)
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

fn reciprocal_rank_fusion(vector: &[i64], full_text: &[i64]) -> Vec<(i64, f64)> {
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

fn attach_doc_ids(
    conn: &Connection,
    table: &Table,
    fused: Vec<(i64, f64)>,
) -> Result<Vec<FusedChunk>, Error> {
    if fused.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
    let chunk_rows = quote_ident(&table.chunk_rows_table());
    let stmt = Stmt::prepare(
        conn.db(),
        &format!(
            "SELECT chunk_id, doc_id FROM {chunk_rows} WHERE chunk_id IN ({})",
            id_list(&ids)
        ),
    )?;
    let mut doc_of = HashMap::new();
    while stmt.step()? {
        doc_of.insert(stmt.column_i64(0), stmt.column_i64(1));
    }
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
    let chunk_rows = quote_ident(&table.chunk_rows_table());
    let documents = quote_ident(&table.documents_table());
    let stmt = Stmt::prepare(
        conn.db(),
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

fn id_list(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
}
