//! Library tests. Cases are numbered in TESTSPEC.md.
//!
//! These tests open their own in-memory SQLite connection to stand in for the
//! host; Ragite itself never opens a database (REQ-126).

use core::ffi::c_void;
use std::ffi::CString;
use std::ptr;

use crate::error::Error;
use crate::ffi::{self, SQLITE_OK, sqlite3};
use crate::sql::Stmt;
use crate::{
    ChunkInput, Connection, Document, ModelDescriptor, QueryEmbedding, SearchRequest, create_table,
    delete_document, drop_table, insert_document, open_table, replace_document, search_chunks,
    search_documents,
};

/// A host-owned in-memory database, for tests only.
struct TestDb {
    db: *mut sqlite3,
}

impl TestDb {
    fn open() -> Self {
        let name = CString::new(":memory:").unwrap();
        let mut db = ptr::null_mut();
        let rc = unsafe {
            ffi::sqlite3_open_v2(
                name.as_ptr(),
                &mut db,
                ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_MEMORY,
                ptr::null(),
            )
        };
        assert_eq!(rc, SQLITE_OK);
        Self { db }
    }

    fn conn(&self) -> Connection {
        unsafe { Connection::from_raw(self.db.cast::<c_void>()) }
    }

    fn exec(&self, sql: &str) {
        crate::sql::exec(self.db, sql).unwrap_or_else(|err| panic!("{sql}: {err}"));
    }

    fn try_exec(&self, sql: &str) -> Result<(), Error> {
        crate::sql::exec(self.db, sql)
    }

    fn scalar_i64(&self, sql: &str) -> i64 {
        let stmt = Stmt::prepare(self.db, sql).unwrap();
        assert!(stmt.step().unwrap(), "no row for {sql}");
        stmt.column_i64(0)
    }

    fn scalar_text(&self, sql: &str) -> Option<String> {
        let stmt = Stmt::prepare(self.db, sql).unwrap();
        assert!(stmt.step().unwrap(), "no row for {sql}");
        stmt.column_text(0)
    }

    /// `(chunk_id, doc_id, start, end)` rows for one Table, ordered by chunk id.
    fn chunk_positions(&self, table_name: &str) -> Vec<(i64, i64, i64, i64)> {
        let sql = format!(
            "SELECT chunk_id, doc_id, start, end FROM {table_name}_chunk_rows ORDER BY chunk_id"
        );
        let stmt = Stmt::prepare(self.db, &sql).unwrap();
        let mut rows = Vec::new();
        while stmt.step().unwrap() {
            rows.push((
                stmt.column_i64(0),
                stmt.column_i64(1),
                stmt.column_i64(2),
                stmt.column_i64(3),
            ));
        }
        rows
    }

    fn table_exists(&self, name: &str) -> bool {
        crate::sql::table_exists(self.db, name).unwrap()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_close_v2(self.db);
        }
    }
}

fn descriptor() -> ModelDescriptor {
    ModelDescriptor::new("test-model@rev1", 2, 0.5)
}

fn doc<'a>(source: &'a str, text: &'a str) -> Document<'a> {
    Document {
        source,
        text,
        format: "text/plain",
    }
}

/// `ChunkInput` with no heading path and no metadata.
fn chunk<'a>(text: &'a str, start: usize, end: usize, embedding: &'a [f32]) -> ChunkInput<'a> {
    ChunkInput {
        text,
        start,
        end,
        heading_path: &[],
        meta_json: None,
        model_id: "test-model@rev1",
        embedding,
    }
}

fn query(model_id: &str, vector: Vec<f32>) -> QueryEmbedding {
    QueryEmbedding {
        model_id: model_id.to_string(),
        vector,
    }
}

#[test]
fn tc_324_create_table_writes_ordinary_tables_and_meta() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    assert_eq!(table.name(), "docs");
    assert_eq!(table.descriptor().id(), "test-model@rev1");
    for name in [
        "docs_documents",
        "docs_chunk_rows",
        "docs_vec",
        "docs_fts",
        "docs_meta",
    ] {
        assert!(db.table_exists(name), "{name} is missing");
    }
    assert_eq!(
        db.scalar_text("SELECT model_id FROM docs_meta"),
        Some("test-model@rev1".to_string())
    );
    assert_eq!(db.scalar_i64("SELECT dimension FROM docs_meta"), 2);
    assert_eq!(
        open_table(&conn, "docs").unwrap().descriptor(),
        &descriptor()
    );
}

#[test]
fn tc_315_several_tables_in_one_database_keep_their_own_descriptor() {
    let db = TestDb::open();
    let conn = db.conn();
    create_table(&conn, "docs", &descriptor()).unwrap();
    let other = ModelDescriptor::new("other-model@rev2", 3, 0.9);
    create_table(&conn, "notes", &other).unwrap();
    assert_eq!(
        open_table(&conn, "docs").unwrap().descriptor().id(),
        "test-model@rev1"
    );
    assert_eq!(open_table(&conn, "notes").unwrap().descriptor(), &other);
}

#[test]
fn tc_315_table_descriptor_is_immutable() {
    let db = TestDb::open();
    let conn = db.conn();
    create_table(&conn, "docs", &descriptor()).unwrap();
    assert!(
        db.try_exec(
            "INSERT INTO docs_meta (model_id, dimension, cosine_cutoff) VALUES ('other', 9, 0.5)"
        )
        .is_err()
    );
    assert!(db.try_exec("UPDATE docs_meta SET dimension = 9").is_err());
    assert!(db.try_exec("DELETE FROM docs_meta").is_err());
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_meta"), 1);
    assert_eq!(db.scalar_i64("SELECT dimension FROM docs_meta"), 2);
}

#[test]
fn tc_315_create_table_rejects_an_invalid_cutoff() {
    let db = TestDb::open();
    let conn = db.conn();
    for cutoff in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 2.1] {
        let invalid = ModelDescriptor::new("test-model@rev1", 2, cutoff);
        let err = create_table(&conn, "docs", &invalid).unwrap_err();
        assert!(
            err.to_string()
                .contains("cosine cutoff must be finite and between 0 and 2"),
            "{cutoff}: {err}"
        );
        assert!(!db.table_exists("docs_documents"));
        assert!(!db.table_exists("docs_meta"));
    }
}

#[test]
fn tc_321_store_rejects_an_embedding_of_the_wrong_dimension() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let chunks = [chunk("hello", 0, 5, &[0.1, 0.2, 0.3])];
    let err = insert_document(&conn, &table, &doc("a", "hello"), &chunks).unwrap_err();
    assert_eq!(
        err,
        Error::DimensionMismatch {
            expected: 2,
            got: 3
        }
    );
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 0);
}

#[test]
fn tc_321_store_rejects_an_embedding_from_another_model() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let wrong = [ChunkInput {
        text: "hello",
        start: 0,
        end: 5,
        heading_path: &[],
        meta_json: None,
        model_id: "other-model@rev2",
        embedding: &[1.0, 0.0],
    }];
    let expected = Error::ModelMismatch {
        expected: "test-model@rev1".to_string(),
        got: "other-model@rev2".to_string(),
    };
    let err = insert_document(&conn, &table, &doc("a", "hello"), &wrong).unwrap_err();
    assert_eq!(err, expected);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 0);

    let original = [chunk("hello", 0, 5, &[1.0, 0.0])];
    let doc_id = insert_document(&conn, &table, &doc("a", "hello"), &original).unwrap();
    let err = replace_document(&conn, &table, doc_id, &doc("a", "changed"), &wrong).unwrap_err();
    assert_eq!(err, expected);
    assert_eq!(
        db.scalar_text("SELECT text FROM docs_documents WHERE doc_id = 1"),
        Some("hello".to_string())
    );
    assert_eq!(db.chunk_positions("docs"), vec![(1, doc_id, 0, 5)]);
}

#[test]
fn tc_314_store_keeps_caller_offsets_and_metadata() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let path = vec!["Intro".to_string(), "Install".to_string()];
    let chunks = [
        ChunkInput {
            text: "install now",
            start: 7,
            end: 18,
            heading_path: &path,
            meta_json: Some(r#"{"page":3}"#),
            model_id: "test-model@rev1",
            embedding: &[1.0, 0.0],
        },
        chunk("more", 20, 24, &[0.0, 1.0]),
    ];
    let doc_id = insert_document(
        &conn,
        &table,
        &doc("manual.md", "intro install now more"),
        &chunks,
    )
    .unwrap();
    assert_eq!(doc_id, 1);
    let positions = db.chunk_positions("docs");
    assert_eq!(positions, vec![(1, 1, 7, 18), (2, 1, 20, 24)]);
    assert_eq!(
        db.scalar_text("SELECT heading_path FROM docs_chunk_rows WHERE chunk_id = 1"),
        Some(r#"["Intro","Install"]"#.to_string())
    );
    assert_eq!(
        db.scalar_text("SELECT meta_json FROM docs_chunk_rows WHERE chunk_id = 1"),
        Some(r#"{"page":3}"#.to_string())
    );
    assert_eq!(
        db.scalar_text("SELECT meta_json FROM docs_chunk_rows WHERE chunk_id = 2"),
        None
    );
}

#[test]
fn tc_311_host_table_joins_to_storage_and_returns_positions() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let chunks = [chunk("hello", 0, 5, &[1.0, 0.0])];
    let doc_id = insert_document(&conn, &table, &doc("a.txt", "hello"), &chunks).unwrap();
    db.exec(
        "CREATE TABLE items(item_id INTEGER PRIMARY KEY, doc_id INTEGER NOT NULL, kind TEXT NOT NULL)",
    );
    db.exec(&format!(
        "INSERT INTO items(item_id, doc_id, kind) VALUES (10, {doc_id}, 'wiki')"
    ));

    let sql = "SELECT i.kind, c.chunk_id, c.start, c.end, d.source \
               FROM items i \
               JOIN docs_chunk_rows c ON c.doc_id = i.doc_id \
               JOIN docs_documents d ON d.doc_id = i.doc_id \
               WHERE i.item_id = 10";
    let stmt = Stmt::prepare(db.db, sql).unwrap();
    assert!(stmt.step().unwrap());
    assert_eq!(stmt.column_text(0).as_deref(), Some("wiki"));
    assert_eq!(stmt.column_i64(1), 1);
    assert_eq!(stmt.column_i64(2), 0);
    assert_eq!(stmt.column_i64(3), 5);
    assert_eq!(stmt.column_text(4).as_deref(), Some("a.txt"));
}

#[test]
fn tc_305_replace_and_delete_are_atomic_and_ids_are_stable() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let first = [
        chunk("alpha", 0, 5, &[1.0, 0.0]),
        chunk("beta", 6, 10, &[0.0, 1.0]),
    ];
    let doc_id = insert_document(&conn, &table, &doc("a", "alpha beta"), &first).unwrap();
    let old_ids: Vec<i64> = db
        .chunk_positions("docs")
        .into_iter()
        .map(|(chunk_id, ..)| chunk_id)
        .collect();
    assert_eq!(old_ids, vec![1, 2]);

    replace_document(
        &conn,
        &table,
        doc_id,
        &doc("a", "gamma"),
        &[chunk("gamma", 0, 5, &[1.0, 0.0])],
    )
    .unwrap();
    let new_ids: Vec<i64> = db
        .chunk_positions("docs")
        .into_iter()
        .map(|(chunk_id, ..)| chunk_id)
        .collect();
    assert_eq!(new_ids, vec![3], "replaced chunk ids are new, not reused");
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 1);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_vec"), 1);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_fts"), 1);

    delete_document(&conn, &table, doc_id).unwrap();
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_vec"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_fts"), 0);

    let second = insert_document(
        &conn,
        &table,
        &doc("b", "delta"),
        &[chunk("delta", 0, 5, &[1.0, 0.0])],
    )
    .unwrap();
    assert!(
        second > doc_id,
        "a deleted doc_id is not reused: {second} > {doc_id}"
    );
}

#[test]
fn tc_305_host_rollback_of_a_stored_document_leaves_no_rows() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    db.exec("BEGIN");
    let chunks = [
        chunk("alpha", 0, 5, &[1.0, 0.0]),
        chunk("beta", 6, 10, &[0.0, 1.0]),
    ];
    insert_document(&conn, &table, &doc("a", "alpha beta"), &chunks).unwrap();
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 1);
    db.exec("ROLLBACK");
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_documents"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_vec"), 0);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_fts"), 0);
}

#[test]
fn tc_311_failed_replace_leaves_rollback_to_the_host_and_previous_content_intact() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let original = [chunk("alpha", 0, 5, &[1.0, 0.0])];
    let doc_id = insert_document(&conn, &table, &doc("a", "alpha"), &original).unwrap();
    db.exec(
        "CREATE TRIGGER reject_boom BEFORE INSERT ON docs_chunk_rows \
         WHEN NEW.text = 'boom' \
         BEGIN SELECT RAISE(ABORT, 'boom rejected'); END",
    );

    db.exec("BEGIN");
    let replacement = [chunk("boom", 0, 4, &[0.0, 1.0])];
    let err = replace_document(&conn, &table, doc_id, &doc("a", "boom"), &replacement).unwrap_err();
    assert!(matches!(err, Error::Sql(_)), "{err:?}");
    // Ragite did not roll back on its own: the partial replace is still in
    // the host's open transaction until the host rolls back.
    assert_eq!(
        db.scalar_text("SELECT text FROM docs_documents WHERE doc_id = 1"),
        Some("boom".to_string())
    );
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 0);
    db.exec("ROLLBACK");

    // The host rollback restores the previous Document and its storage intact.
    assert_eq!(
        db.scalar_text("SELECT text FROM docs_documents WHERE doc_id = 1"),
        Some("alpha".to_string())
    );
    assert_eq!(db.chunk_positions("docs"), vec![(1, doc_id, 0, 5)]);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_vec"), 1);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_fts"), 1);
}

#[test]
fn tc_322_search_inputs_are_validated() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    let no_query = SearchRequest {
        query_text: None,
        query_embedding: None,
        limit: None,
    };
    assert_eq!(
        search_chunks(&conn, &table, &no_query).unwrap_err(),
        Error::NoQuery
    );

    let text_only = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
    };
    assert_eq!(
        search_chunks(&conn, &table, &text_only).unwrap_err(),
        Error::EmbeddingRequired
    );

    let wrong_model = query("other@rev", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: None,
        query_embedding: Some(&wrong_model),
        limit: None,
    };
    assert!(matches!(
        search_chunks(&conn, &table, &request).unwrap_err(),
        Error::ModelMismatch { .. }
    ));

    let wrong_dimension = query("test-model@rev1", vec![1.0]);
    let request = SearchRequest {
        query_text: None,
        query_embedding: Some(&wrong_dimension),
        limit: None,
    };
    assert!(matches!(
        search_chunks(&conn, &table, &request).unwrap_err(),
        Error::DimensionMismatch { .. }
    ));
}

#[test]
fn tc_302_tc_317_tc_129_hybrid_search_orders_limits_and_applies_cutoff() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    // c1 is close and matches the query text; c2 is close but does not match;
    // c3 matches neither the vector cutoff nor stays in the vector ranking.
    let chunks = [
        chunk("apple", 0, 5, &[1.0, 0.0]),
        chunk("banana", 6, 12, &[0.9, 0.1]),
    ];
    let doc1 = insert_document(&conn, &table, &doc("s1", "apple banana"), &chunks).unwrap();
    let chunks3 = [chunk("alpha", 0, 5, &[0.0, 1.0])];
    let doc2 = insert_document(&conn, &table, &doc("s2", "alpha"), &chunks3).unwrap();
    assert_ne!(doc1, doc2);

    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&embedding),
        limit: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 2, "c3 is farther than the cutoff");

    let first = &hits[0];
    assert_eq!(first.chunk_id, 1);
    assert_eq!(first.doc_id, doc1);
    assert_eq!(first.source, "s1");
    assert_eq!(first.chunk, "apple");
    assert_eq!((first.start, first.end), (0, 5));
    assert_eq!(first.heading_path, "[]");
    assert_eq!(first.meta_json, None);
    assert_eq!(first.score, 2.0 / 61.0);

    let second = &hits[1];
    assert_eq!(second.chunk_id, 2);
    assert_eq!(second.score, 1.0 / 62.0);

    let limited = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&embedding),
        limit: Some(1),
    };
    let hits = search_chunks(&conn, &table, &limited).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk_id, 1);

    // A stricter cutoff from the descriptor drops the nearer neighbor.
    let strict = ModelDescriptor::new("test-model@rev1", 2, 0.001);
    let strict_table = create_table(&conn, "strict", &strict).unwrap();
    let strict_chunks = [
        chunk("apple", 0, 5, &[1.0, 0.0]),
        chunk("banana", 6, 12, &[0.9, 0.1]),
    ];
    insert_document(
        &conn,
        &strict_table,
        &doc("s1", "apple banana"),
        &strict_chunks,
    )
    .unwrap();
    let hits = search_chunks(&conn, &strict_table, &request).unwrap();
    assert_eq!(hits.len(), 1, "the descriptor cutoff is applied");
    assert_eq!(hits[0].chunk_id, 1);
}

#[test]
fn tc_322_vector_only_search_is_allowed() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let chunks = [chunk("apple", 0, 5, &[1.0, 0.0])];
    insert_document(&conn, &table, &doc("s1", "apple"), &chunks).unwrap();
    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: None,
        query_embedding: Some(&embedding),
        limit: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].score, 1.0 / 61.0);
}

#[test]
fn tc_324_drop_table_removes_metadata_and_storage() {
    let db = TestDb::open();
    let conn = db.conn();
    create_table(&conn, "docs", &descriptor()).unwrap();
    drop_table(&conn, "docs").unwrap();
    for name in [
        "docs_documents",
        "docs_chunk_rows",
        "docs_vec",
        "docs_fts",
        "docs_meta",
    ] {
        assert!(!db.table_exists(name), "{name} still exists");
    }
    assert!(matches!(
        open_table(&conn, "docs"),
        Err(Error::TableMissing(_))
    ));
}

#[test]
fn tc_304_tc_329_grouped_search_returns_one_hit_per_document_with_best_score_and_passages() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    // Four Chunks of one Document, progressively farther from the query.
    let chunks = [
        chunk("alpha", 0, 5, &[1.0, 0.0]),
        chunk("beta", 6, 10, &[1.0, 0.1]),
        chunk("gamma", 11, 16, &[1.0, 0.2]),
        chunk("delta", 17, 22, &[1.0, 0.3]),
    ];
    let doc1 = insert_document(
        &conn,
        &table,
        &doc("long.txt", "alpha beta gamma delta"),
        &chunks,
    )
    .unwrap();
    let doc2 = insert_document(
        &conn,
        &table,
        &doc("short.txt", "epsilon"),
        &[chunk("epsilon", 0, 7, &[0.8, 0.6])],
    )
    .unwrap();

    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: None,
        query_embedding: Some(&embedding),
        limit: None,
    };

    // Chunk-level hits expose every Chunk, ordered by Score then ids.
    let chunk_hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(chunk_hits.len(), 5);
    assert_eq!(chunk_hits[0].doc_id, doc1);
    assert_eq!(chunk_hits[0].chunk_id, 1);
    assert_eq!(chunk_hits[0].source, "long.txt");
    assert_eq!(chunk_hits[0].chunk, "alpha");
    assert_eq!((chunk_hits[0].start, chunk_hits[0].end), (0, 5));
    assert_eq!(chunk_hits[0].score, 1.0 / 61.0);
    assert_eq!(chunk_hits[1].score, 1.0 / 62.0);
    assert_eq!(chunk_hits[2].score, 1.0 / 63.0);
    assert_eq!(chunk_hits[3].score, 1.0 / 64.0);
    assert_eq!(chunk_hits[3].chunk_id, 4);

    // Grouped hits: one per Document, best score, up to three best passages.
    let documents = search_documents(&conn, &table, &request).unwrap();
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].doc_id, doc1);
    assert_eq!(documents[0].score, 1.0 / 61.0);
    assert_eq!(documents[0].chunk_id, 1);
    assert_eq!(documents[0].source, "long.txt");
    assert_eq!(documents[0].passages.len(), 3);
    assert_eq!(
        documents[0]
            .passages
            .iter()
            .map(|passage| passage.chunk_id)
            .collect::<Vec<_>>(),
        vec![1, 2, 3],
        "the fourth Chunk is outside the three best passages"
    );
    assert_eq!(documents[0].passages[0].score, 1.0 / 61.0);
    assert_eq!(documents[0].passages[1].score, 1.0 / 62.0);
    assert_eq!(documents[0].passages[2].score, 1.0 / 63.0);
    assert_eq!(documents[1].doc_id, doc2);
    assert_eq!(documents[1].chunk_id, 5);
    assert_eq!(documents[1].passages.len(), 1);

    // The limit counts Documents, not Chunks.
    let limited = SearchRequest {
        query_text: None,
        query_embedding: Some(&embedding),
        limit: Some(1),
    };
    let documents = search_documents(&conn, &table, &limited).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].doc_id, doc1);
    assert_eq!(documents[0].passages.len(), 3);
}

#[test]
fn tc_304_tc_329_grouped_search_orders_equal_scores_by_doc_id() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    // doc1 matches the full-text ranking only; doc2 matches the vector ranking
    // only. Both get the same fused Score, so ordering falls back to doc_id.
    let doc1 = insert_document(
        &conn,
        &table,
        &doc("text.txt", "apple"),
        &[chunk("apple", 0, 5, &[0.0, 1.0])],
    )
    .unwrap();
    let doc2 = insert_document(
        &conn,
        &table,
        &doc("vector.txt", "banana"),
        &[chunk("banana", 0, 6, &[1.0, 0.0])],
    )
    .unwrap();

    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&embedding),
        limit: None,
    };

    let chunk_hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(chunk_hits.len(), 2);
    assert_eq!(chunk_hits[0].score, chunk_hits[1].score);
    assert_eq!(
        chunk_hits
            .iter()
            .map(|hit| (hit.doc_id, hit.chunk_id))
            .collect::<Vec<_>>(),
        vec![(doc1, 1), (doc2, 2)]
    );

    let documents = search_documents(&conn, &table, &request).unwrap();
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].score, documents[1].score);
    assert_eq!(
        documents.iter().map(|hit| hit.doc_id).collect::<Vec<_>>(),
        vec![doc1, doc2]
    );
    assert_eq!(documents[0].passages.len(), 1);
    assert_eq!(documents[1].passages.len(), 1);
}

#[test]
fn tc_324_failed_create_table_cleans_up_partial_storage() {
    let db = TestDb::open();
    let conn = db.conn();
    db.exec("CREATE TABLE host_items(id INTEGER PRIMARY KEY)");
    db.exec(
        "CREATE TRIGGER docs_meta_immutable_update AFTER INSERT ON host_items \
         BEGIN SELECT 1; END",
    );

    // Fail while creating the metadata triggers, after the tables and the
    // metadata row exist.
    assert!(create_table(&conn, "docs", &descriptor()).is_err());
    for name in [
        "docs_documents",
        "docs_chunk_rows",
        "docs_vec",
        "docs_fts",
        "docs_meta",
    ] {
        assert!(!db.table_exists(name), "{name} was left behind");
    }
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM main.sqlite_master \
             WHERE type = 'trigger' AND name = 'docs_meta_immutable_update'"
        ),
        1,
        "a pre-existing trigger with the same name must not be dropped"
    );
    assert!(matches!(
        open_table(&conn, "docs"),
        Err(Error::TableMissing(_))
    ));

    // Fail on the final step (the FTS table name collides with an index),
    // after the vec table has been created.
    db.exec("DROP TRIGGER docs_meta_immutable_update");
    db.exec("CREATE INDEX docs_fts ON host_items(id)");
    assert!(create_table(&conn, "docs", &descriptor()).is_err());
    for name in [
        "docs_documents",
        "docs_chunk_rows",
        "docs_vec",
        "docs_fts",
        "docs_meta",
    ] {
        assert!(!db.table_exists(name), "{name} was left behind");
    }
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM main.sqlite_master \
             WHERE type = 'table' AND substr(name, 1, 5) = 'docs_'"
        ),
        0,
        "storage or vec shadow tables were left behind"
    );
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM main.sqlite_master \
             WHERE type = 'trigger' AND substr(name, 1, 20) = 'docs_meta_immutable'"
        ),
        0,
        "triggers created by the failed call were left behind"
    );
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM main.sqlite_master WHERE type = 'index' AND name = 'docs_fts'"
        ),
        1,
        "the host index must not be dropped"
    );
}
