//! Library tests. Cases are numbered in TESTSPEC.md.
//!
//! These tests open their own in-memory SQLite connection to stand in for the
//! host; Ragite itself never opens a database (REQ-126).

use core::ffi::c_void;
use std::cell::RefCell;
use std::ffi::CString;
use std::ptr;

use ragite_embedding::{EmbedError, Embedder, Role};

use crate::error::Error;
use crate::ffi::{self, SQLITE_OK, sqlite3};
use crate::sql::Stmt;
use crate::{
    CandidateFilter, Chunk, ChunkContext, ChunkInput, Chunker, Connection, Context, Document,
    FUSION_DEPTH, ModelDescriptor, QueryEmbedding, Restriction, SearchRequest, SqlParam,
    chunk_doc_ids, create_table, create_table_in, delete_document, drop_table, drop_table_in,
    fts_ids, insert_document, open_table, open_table_in, replace_document, search_chunks,
    search_chunks_with_embedder, search_documents, search_documents_with_embedder, vector_ids,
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

    /// A second host connection to the same database file, for WAL tests.
    fn open_file(path: &std::path::Path) -> Self {
        let name = CString::new(path.to_str().expect("utf-8 path")).unwrap();
        let mut db = ptr::null_mut();
        let rc = unsafe {
            ffi::sqlite3_open_v2(
                name.as_ptr(),
                &mut db,
                ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE,
                ptr::null(),
            )
        };
        assert_eq!(rc, SQLITE_OK, "open {}", path.display());
        Self { db }
    }

    fn conn(&self) -> Connection {
        unsafe { Connection::from_raw(self.db.cast::<c_void>()) }
    }

    fn exec(&self, sql: &str) {
        unsafe { crate::sql::exec(self.db, sql) }.unwrap_or_else(|err| panic!("{sql}: {err}"));
    }

    fn try_exec(&self, sql: &str) -> Result<(), Error> {
        unsafe { crate::sql::exec(self.db, sql) }
    }

    fn scalar_i64(&self, sql: &str) -> i64 {
        let stmt = unsafe { Stmt::prepare(self.db, sql) }.unwrap();
        assert!(stmt.step().unwrap(), "no row for {sql}");
        stmt.column_i64(0)
    }

    fn scalar_text(&self, sql: &str) -> Option<String> {
        let stmt = unsafe { Stmt::prepare(self.db, sql) }.unwrap();
        assert!(stmt.step().unwrap(), "no row for {sql}");
        stmt.column_text(0)
    }

    /// `(chunk_id, doc_id, start, end)` rows for one Table, ordered by chunk id.
    fn chunk_positions(&self, table_name: &str) -> Vec<(i64, i64, i64, i64)> {
        let sql = format!(
            "SELECT chunk_id, doc_id, start, end FROM {table_name}_chunk_rows ORDER BY chunk_id"
        );
        let stmt = unsafe { Stmt::prepare(self.db, &sql) }.unwrap();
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
        unsafe { crate::sql::table_exists_in(self.db, None, name) }.unwrap()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_close_v2(self.db);
        }
    }
}

/// A database file for one WAL test, removed together with its WAL files.
///
/// Each test uses its own name, so the suite can run more than one test at a
/// time without sharing a database.
struct TempDbFile {
    path: std::path::PathBuf,
}

impl TempDbFile {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ragite-wal-{label}-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let file = Self { path };
        file.remove_files();
        file
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn remove_files(&self) {
        let _ = std::fs::remove_file(&self.path);
        for suffix in ["-wal", "-shm"] {
            let mut sibling = self.path.clone().into_os_string();
            sibling.push(suffix);
            let _ = std::fs::remove_file(std::path::PathBuf::from(sibling));
        }
    }
}

impl Drop for TempDbFile {
    fn drop(&mut self) {
        self.remove_files();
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
fn chunk_for_model<'a>(
    model_id: &'a str,
    text: &'a str,
    start: usize,
    end: usize,
    embedding: &'a [f32],
) -> ChunkInput<'a> {
    ChunkInput {
        text,
        start,
        end,
        heading_path: &[],
        meta_json: None,
        model_id,
        embedding,
    }
}

fn chunk<'a>(text: &'a str, start: usize, end: usize, embedding: &'a [f32]) -> ChunkInput<'a> {
    chunk_for_model("test-model@rev1", text, start, end, embedding)
}

fn query(model_id: &str, vector: Vec<f32>) -> QueryEmbedding {
    QueryEmbedding {
        model_id: model_id.to_string(),
        vector,
    }
}

#[test]
fn tc_291_tc_324_create_table_writes_ordinary_tables_and_meta() {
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
fn tc_292_tc_311_host_table_joins_to_storage_and_returns_positions() {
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
    let stmt = unsafe { Stmt::prepare(db.db, sql) }.unwrap();
    assert!(stmt.step().unwrap());
    assert_eq!(stmt.column_text(0).as_deref(), Some("wiki"));
    assert_eq!(stmt.column_i64(1), 1);
    assert_eq!(stmt.column_i64(2), 0);
    assert_eq!(stmt.column_i64(3), 5);
    assert_eq!(stmt.column_text(4).as_deref(), Some("a.txt"));
}

#[test]
fn tc_291_tc_293_tc_305_replace_and_delete_are_atomic_and_ids_are_stable() {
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
fn tc_306_a_second_writer_is_told_about_contention_and_retries_after_commit() {
    let file = TempDbFile::new("busy");
    let first = TestDb::open_file(file.path());
    let second = TestDb::open_file(file.path());
    // The documented setup: WAL, and a zero busy timeout so a host sees the
    // contention instead of waiting inside SQLite (REQ-121).
    first.exec("PRAGMA journal_mode=WAL");
    first.exec("PRAGMA busy_timeout=0");
    second.exec("PRAGMA busy_timeout=0");
    assert_eq!(
        first.scalar_text("PRAGMA journal_mode"),
        Some("wal".to_string())
    );
    let conn = first.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let chunks = [chunk("alpha", 0, 5, &[1.0, 0.0])];

    first.exec("BEGIN IMMEDIATE");
    let first_id = insert_document(&conn, &table, &doc("one.txt", "alpha"), &chunks).unwrap();

    let other = second.conn();
    let err = insert_document(&other, &table, &doc("two.txt", "alpha"), &chunks).unwrap_err();
    assert!(matches!(err, Error::Busy(_)), "{err:?}");
    assert!(err.to_string().contains("locked"), "{err}");
    // The failed write left nothing behind on the second connection.
    assert_eq!(second.scalar_i64("SELECT count(*) FROM docs_documents"), 0);
    assert_eq!(second.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 0);

    first.exec("COMMIT");
    let second_id = insert_document(&other, &table, &doc("two.txt", "alpha"), &chunks).unwrap();
    assert!(second_id > first_id, "{second_id} > {first_id}");
    assert_eq!(second.scalar_i64("SELECT count(*) FROM docs_documents"), 2);
}

#[test]
fn tc_306_searches_see_committed_documents_only_while_a_write_is_open() {
    let file = TempDbFile::new("committed-only");
    let writer = TestDb::open_file(file.path());
    let reader = TestDb::open_file(file.path());
    writer.exec("PRAGMA journal_mode=WAL");
    reader.exec("PRAGMA busy_timeout=0");
    let writer_conn = writer.conn();
    let table = create_table(&writer_conn, "docs", &descriptor()).unwrap();
    let committed = [chunk("gazelle alpha", 0, 13, &[1.0, 0.0])];
    insert_document(
        &writer_conn,
        &table,
        &doc("committed.txt", "gazelle alpha"),
        &committed,
    )
    .unwrap();

    writer.exec("BEGIN IMMEDIATE");
    let pending = [chunk("gazelle pending", 0, 15, &[1.0, 0.0])];
    insert_document(
        &writer_conn,
        &table,
        &doc("pending.txt", "gazelle pending"),
        &pending,
    )
    .unwrap();

    // The reader is a separate connection: the open write transaction hides
    // its uncommitted Document, and the search does not fail because it runs.
    let reader_conn = reader.conn();
    let reader_table = open_table(&reader_conn, "docs").unwrap();
    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("gazelle"),
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&reader_conn, &reader_table, &request).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].source, "committed.txt");
    assert_eq!(hits[0].chunk, "gazelle alpha");
    assert_eq!(reader.scalar_i64("SELECT count(*) FROM docs_documents"), 1);
    assert_eq!(reader.scalar_i64("SELECT count(*) FROM docs_chunk_rows"), 1);
    assert_eq!(reader.scalar_i64("SELECT count(*) FROM docs_vec"), 1);
    assert_eq!(reader.scalar_i64("SELECT count(*) FROM docs_fts"), 1);

    writer.exec("COMMIT");
    let hits = search_chunks(&reader_conn, &reader_table, &request).unwrap();
    assert_eq!(hits.len(), 2, "{hits:?}");
    let sources: Vec<&str> = hits.iter().map(|hit| hit.source.as_str()).collect();
    assert!(sources.contains(&"pending.txt"), "{sources:?}");
}

#[test]
fn tc_306_several_writer_connections_and_readers_run_under_wal() {
    const WRITERS: usize = 3;
    const PER_WRITER: usize = 4;
    const READERS: usize = 2;
    const READS: usize = 10;

    let file = TempDbFile::new("writers");
    let setup = TestDb::open_file(file.path());
    setup.exec("PRAGMA journal_mode=WAL");
    let setup_conn = setup.conn();
    let table = create_table(&setup_conn, "docs", &descriptor()).unwrap();
    let seed = [chunk("seed gazelle", 0, 12, &[0.0, 1.0])];
    insert_document(&setup_conn, &table, &doc("seed.txt", "seed gazelle"), &seed).unwrap();
    drop(setup);

    let path = file.path().to_path_buf();
    let mut threads = Vec::new();
    for writer in 0..WRITERS {
        let path = path.clone();
        threads.push(std::thread::spawn(move || {
            let db = TestDb::open_file(&path);
            db.exec("PRAGMA busy_timeout=5000");
            let conn = db.conn();
            let table = open_table(&conn, "docs").unwrap();
            let embedding = [1.0_f32, 0.0];
            for item in 0..PER_WRITER {
                let text = format!("writer {writer} item {item}");
                let source = format!("w{writer}-{item}");
                let chunks = [chunk(&text, 0, text.chars().count(), &embedding)];
                let mut attempts = 0;
                loop {
                    match db.try_exec("BEGIN IMMEDIATE") {
                        Ok(()) => {}
                        Err(Error::Busy(_)) if attempts < 1000 => {
                            attempts += 1;
                            std::thread::yield_now();
                            continue;
                        }
                        Err(err) => panic!("writer {writer} begin: {err}"),
                    }
                    match insert_document(&conn, &table, &doc(&source, &text), &chunks) {
                        Ok(_) => {
                            db.exec("COMMIT");
                            break;
                        }
                        Err(Error::Busy(_)) if attempts < 1000 => {
                            attempts += 1;
                            let _ = db.try_exec("ROLLBACK");
                            std::thread::yield_now();
                        }
                        Err(err) => panic!("writer {writer} insert: {err}"),
                    }
                }
            }
        }));
    }
    for reader in 0..READERS {
        let path = path.clone();
        threads.push(std::thread::spawn(move || {
            let db = TestDb::open_file(&path);
            db.exec("PRAGMA busy_timeout=5000");
            let conn = db.conn();
            let table = open_table(&conn, "docs").unwrap();
            let embedding = query("test-model@rev1", vec![1.0, 0.0]);
            let request = SearchRequest {
                query_text: Some("writer"),
                query_embedding: Some(&embedding),
                limit: None,
                candidate_filter: None,
            };
            for _ in 0..READS {
                let hits = search_chunks(&conn, &table, &request)
                    .unwrap_or_else(|err| panic!("reader {reader} search: {err:?}"));
                for hit in hits {
                    // Every hit is a whole committed Document: its Chunk text
                    // and Source carry the same writer/item pair.
                    let pair = hit
                        .source
                        .strip_prefix('w')
                        .unwrap_or_else(|| panic!("reader {reader}: {}", hit.source));
                    let (writer, item) = pair
                        .split_once('-')
                        .unwrap_or_else(|| panic!("reader {reader}: {}", hit.source));
                    assert_eq!(
                        hit.chunk,
                        format!("writer {writer} item {item}"),
                        "reader {reader}: partial Document {hit:?}"
                    );
                    assert_eq!(hit.end - hit.start, hit.chunk.chars().count() as i64);
                }
                std::thread::yield_now();
            }
        }));
    }
    for thread in threads {
        thread.join().expect("thread panicked");
    }

    let db = TestDb::open_file(&path);
    let conn = db.conn();
    let table = open_table(&conn, "docs").unwrap();
    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    // A library call registers sqlite-vec on this host connection (REQ-126)
    // before the integrity queries read the vector storage.
    search_chunks(
        &conn,
        &table,
        &SearchRequest {
            query_text: Some("writer"),
            query_embedding: Some(&embedding),
            limit: None,
            candidate_filter: None,
        },
    )
    .unwrap();
    let expected = (1 + WRITERS * PER_WRITER) as i64;
    assert_eq!(
        db.scalar_i64("SELECT count(*) FROM docs_documents"),
        expected
    );
    assert_eq!(
        db.scalar_i64("SELECT count(*) FROM docs_chunk_rows"),
        expected
    );
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_vec"), expected);
    assert_eq!(db.scalar_i64("SELECT count(*) FROM docs_fts"), expected);
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM docs_documents d \
             WHERE NOT EXISTS (SELECT 1 FROM docs_chunk_rows c WHERE c.doc_id = d.doc_id)"
        ),
        0,
        "every Document keeps its Chunk"
    );
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM docs_chunk_rows c \
             WHERE NOT EXISTS (SELECT 1 FROM docs_documents d WHERE d.doc_id = c.doc_id)"
        ),
        0,
        "no Chunk outlives its Document"
    );
    assert_eq!(
        db.scalar_i64(
            "SELECT count(*) FROM docs_chunk_rows c \
             WHERE NOT EXISTS (SELECT 1 FROM docs_vec v WHERE v.rowid = c.chunk_id) \
                OR NOT EXISTS (SELECT 1 FROM docs_fts f WHERE f.rowid = c.chunk_id)"
        ),
        0,
        "every Chunk keeps its vector and full-text row"
    );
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
        candidate_filter: None,
    };
    assert_eq!(
        search_chunks(&conn, &table, &no_query).unwrap_err(),
        Error::NoQuery
    );

    let text_only = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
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
        candidate_filter: None,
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
        candidate_filter: None,
    };
    assert!(matches!(
        search_chunks(&conn, &table, &request).unwrap_err(),
        Error::DimensionMismatch { .. }
    ));
}

#[test]
fn tc_291_tc_293_tc_302_tc_317_tc_129_hybrid_search_orders_limits_and_applies_cutoff() {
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
        candidate_filter: None,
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
        candidate_filter: None,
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

/// A host-supplied embedding model that records every call and returns a
/// fixed vector. The vector search engine only sees the role and text passed
/// through the `Embedder` trait.
struct RecordingEmbedder {
    descriptor: ModelDescriptor,
    vector: Vec<f32>,
    calls: RefCell<Vec<(String, Role)>>,
    fail: Option<&'static str>,
}

impl RecordingEmbedder {
    fn new(descriptor: ModelDescriptor, vector: Vec<f32>) -> Self {
        Self {
            descriptor,
            vector,
            calls: RefCell::new(Vec::new()),
            fail: None,
        }
    }

    fn calls(&self) -> Vec<(String, Role)> {
        self.calls.borrow().clone()
    }
}

impl Embedder for RecordingEmbedder {
    fn descriptor(&self) -> &ModelDescriptor {
        &self.descriptor
    }

    fn embed(&self, text: &str, role: Role) -> Result<Vec<f32>, EmbedError> {
        self.calls.borrow_mut().push((text.to_string(), role));
        if let Some(message) = self.fail {
            return Err(EmbedError::new(message));
        }
        Ok(self.vector.clone())
    }
}

fn embedding_hex(values: &[f32]) -> String {
    let mut out = String::new();
    for value in values {
        for byte in value.to_le_bytes() {
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

#[test]
fn tc_299_tc_316_tc_322_builtin_embedder_computes_the_query_embedding() {
    let db = TestDb::open();
    let conn = db.conn();
    let builtin = ModelDescriptor::new("builtin-model@rev1", 2, 0.5);
    let table = create_table(&conn, "docs", &builtin).unwrap();
    assert_eq!(table.descriptor().id(), "builtin-model@rev1");

    // Caller-supplied passage embeddings are stored exactly as given: no
    // prefix and no rewrite by the built-in model path.
    let supplied = [1.0_f32, 0.0_f32];
    let chunks = [
        chunk_for_model("builtin-model@rev1", "apple", 0, 5, &supplied),
        chunk_for_model("builtin-model@rev1", "alpha", 6, 11, &[0.0, 1.0]),
    ];
    insert_document(&conn, &table, &doc("s1", "apple alpha"), &chunks).unwrap();
    assert_eq!(
        db.scalar_text("SELECT hex(embedding) FROM docs_vec WHERE rowid = 1"),
        Some(embedding_hex(&supplied))
    );

    let embedder = RecordingEmbedder::new(builtin.clone(), vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(hits.len(), 1, "the descriptor cutoff is applied");
    assert_eq!(hits[0].chunk, "apple");
    assert_eq!(hits[0].chunk_id, 1);
    assert_eq!(hits[0].score, 2.0 / 61.0);
    assert_eq!(
        embedder.calls(),
        vec![("apple".to_string(), Role::Query)],
        "query text is embedded with the query role"
    );

    // A caller-supplied query embedding still wins and is used prefix-free
    // without running the embedder.
    let supplied_query = query("builtin-model@rev1", vec![0.0, 1.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&supplied_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].chunk_id, 1, "full-text hit is still fused");
    assert_eq!(embedder.calls().len(), 1, "embedder was not called again");
}

#[test]
fn tc_299_tc_300_tc_322_embedder_descriptor_and_cutoff_are_validated() {
    let db = TestDb::open();
    let conn = db.conn();

    // The Table's recorded cutoff is applied, independent of the cutoff on
    // the embedder's descriptor.
    let builtin = ModelDescriptor::new("builtin-model@rev1", 2, 0.001);
    let table = create_table(&conn, "strict", &builtin).unwrap();
    let chunks = [
        chunk_for_model("builtin-model@rev1", "apple", 0, 5, &[1.0, 0.0]),
        chunk_for_model("builtin-model@rev1", "banana", 6, 12, &[0.9, 0.1]),
    ];
    insert_document(&conn, &table, &doc("s1", "apple banana"), &chunks).unwrap();
    let embedder = RecordingEmbedder::new(
        ModelDescriptor::new("builtin-model@rev1", 2, 1.0),
        vec![1.0, 0.0],
    );
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(hits.len(), 1, "the Table descriptor cutoff is applied");
    assert_eq!(hits[0].chunk_id, 1);

    // An embedder for another model does not embed for this Table.
    let wrong = RecordingEmbedder::new(
        ModelDescriptor::new("other-model@rev2", 2, 1.0),
        vec![1.0, 0.0],
    );
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    let err = search_chunks_with_embedder(&conn, &table, &wrong, &request).unwrap_err();
    assert_eq!(
        err,
        Error::ModelMismatch {
            expected: "builtin-model@rev1".to_string(),
            got: "other-model@rev2".to_string(),
        }
    );
    assert!(wrong.calls().is_empty());

    // An embedder whose vector does not have the Table's dimension fails.
    let short = RecordingEmbedder::new(builtin.clone(), vec![1.0]);
    let err = search_chunks_with_embedder(&conn, &table, &short, &request).unwrap_err();
    assert_eq!(
        err,
        Error::DimensionMismatch {
            expected: 2,
            got: 1,
        }
    );

    // A failing embedder reports its message.
    let mut failing = RecordingEmbedder::new(builtin, vec![1.0, 0.0]);
    failing.fail = Some("model could not embed");
    let err = search_chunks_with_embedder(&conn, &table, &failing, &request).unwrap_err();
    assert!(matches!(err, Error::Embedding(_)));
    assert!(err.to_string().contains("model could not embed"));

    // A query with neither text nor embedding still fails before the embedder.
    let request = SearchRequest {
        query_text: None,
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    assert_eq!(
        search_chunks_with_embedder(&conn, &table, &failing, &request).unwrap_err(),
        Error::NoQuery
    );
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
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].score, 1.0 / 61.0);
}

#[test]
fn tc_326_candidate_query_restricts_search() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    for (source, text, embedding) in [
        ("keep", "apple", [1.0f32, 0.0]),
        ("drop", "apple", [1.0, 0.0]),
        ("other", "banana", [0.0, 1.0]),
    ] {
        insert_document(
            &conn,
            &table,
            &doc(source, text),
            &[chunk(text, 0, text.len(), &embedding)],
        )
        .unwrap();
    }
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    db.exec("INSERT INTO items(doc_id, source) VALUES (1, 'keep'), (2, 'drop'), (3, 'other')");

    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let params = [SqlParam::Text("keep")];
    let filter = CandidateFilter::query("SELECT doc_id FROM items WHERE source = ?1", &params);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: Some(&filter),
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, 1);
    assert_eq!(hits[0].source, "keep");
    assert_eq!(hits[0].score, 2.0 / 61.0);
}

#[test]
fn tc_303_tc_320_six_hausteich_filters_narrow_candidates_before_ranking() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let text = "needle";
    let embedding = [1.0f32, 0.0];
    let mut doc_ids = Vec::new();
    for _ in 0..4 {
        let doc_id = insert_document(
            &conn,
            &table,
            &doc("s", text),
            &[chunk(text, 0, text.len(), &embedding)],
        )
        .unwrap();
        doc_ids.push(doc_id);
    }
    db.exec(
        "CREATE TABLE hausteich_items(
            item_id INTEGER PRIMARY KEY,
            doc_id INTEGER NOT NULL,
            source TEXT NOT NULL,
            kind TEXT NOT NULL,
            author TEXT NOT NULL,
            container TEXT NOT NULL,
            published_at TEXT NOT NULL
        )",
    );
    let rows = [
        (
            doc_ids[0],
            "wiki",
            "article",
            "ada",
            "folder-a",
            "2026-01-01T00:00:00Z",
        ),
        (
            doc_ids[1],
            "mail",
            "note",
            "ada",
            "folder-b",
            "2026-01-02T00:00:00Z",
        ),
        (
            doc_ids[2],
            "wiki",
            "note",
            "grace",
            "folder-a",
            "2026-01-03T00:00:00Z",
        ),
        (
            doc_ids[3],
            "chat",
            "message",
            "linus",
            "folder-c",
            "2026-01-04T00:00:00Z",
        ),
    ];
    for (doc_id, source, kind, author, container, published_at) in rows {
        db.exec(&format!(
            "INSERT INTO hausteich_items(doc_id, source, kind, author, container, published_at) \
             VALUES ({doc_id}, '{source}', '{kind}', '{author}', '{container}', '{published_at}')"
        ));
    }

    let query_embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let search = |filter: &CandidateFilter<'_>| -> Vec<i64> {
        let request = SearchRequest {
            query_text: Some("needle"),
            query_embedding: Some(&query_embedding),
            limit: None,
            candidate_filter: Some(filter),
        };
        let mut found: Vec<i64> = search_chunks(&conn, &table, &request)
            .unwrap()
            .into_iter()
            .map(|hit| hit.doc_id)
            .collect();
        found.sort_unstable();
        found
    };

    let params = [SqlParam::Text("wiki"), SqlParam::Text("chat")];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM hausteich_items WHERE source IN (?1, ?2);",
        &params,
    );
    assert_eq!(
        search(&filter),
        vec![doc_ids[0], doc_ids[2], doc_ids[3]],
        "sources"
    );

    let params = [SqlParam::Text("note")];
    let filter = CandidateFilter::predicate(
        "doc_id IN (SELECT doc_id FROM hausteich_items WHERE kind = :kind)",
        &params,
    );
    assert_eq!(search(&filter), vec![doc_ids[1], doc_ids[2]], "kinds");

    let params = [SqlParam::Text("ada")];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM hausteich_items WHERE author = ?",
        &params,
    );
    assert_eq!(search(&filter), vec![doc_ids[0], doc_ids[1]], "author");

    let params = [SqlParam::Text("folder-a"), SqlParam::Text("folder-c")];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM hausteich_items WHERE container IN (?, ?)",
        &params,
    );
    assert_eq!(
        search(&filter),
        vec![doc_ids[0], doc_ids[2], doc_ids[3]],
        "container"
    );

    let params = [SqlParam::Text("2026-01-03T00:00:00Z")];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM hausteich_items WHERE published_at >= ?1",
        &params,
    );
    assert_eq!(
        search(&filter),
        vec![doc_ids[2], doc_ids[3]],
        "after is inclusive"
    );

    let params = [SqlParam::Text("2026-01-03T00:00:00Z")];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM hausteich_items WHERE published_at < ?1",
        &params,
    );
    assert_eq!(
        search(&filter),
        vec![doc_ids[0], doc_ids[1]],
        "before is exclusive"
    );
}

#[test]
fn tc_326_vector_ranking_is_restricted_before_the_depth_cut() {
    let db = TestDb::open();
    let conn = db.conn();
    let wide = ModelDescriptor::new("test-model@rev1", 2, 2.0);
    let table = create_table(&conn, "docs", &wide).unwrap();
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    let count = FUSION_DEPTH + 5;
    let mut last_doc_id = 0;
    for index in 0..count {
        let text = format!("filler {index}");
        let is_candidate = index + 1 == count;
        let vector = if is_candidate {
            [-1.0f32, 0.0]
        } else {
            [1.0, 0.0]
        };
        let doc_id = insert_document(
            &conn,
            &table,
            &doc("s", &text),
            &[chunk(&text, 0, text.len(), &vector)],
        )
        .unwrap();
        db.exec(&format!(
            "INSERT INTO items(doc_id, source) VALUES ({doc_id}, 'item')"
        ));
        last_doc_id = doc_id;
    }
    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let unfiltered = SearchRequest {
        query_text: None,
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &unfiltered).unwrap();
    assert_eq!(hits.len(), FUSION_DEPTH);
    assert!(
        hits.iter().all(|hit| hit.doc_id != last_doc_id),
        "the far candidate is outside the unrestricted depth"
    );

    let params = [SqlParam::Integer(last_doc_id)];
    let filter = CandidateFilter::query("SELECT doc_id FROM items WHERE doc_id = ?1", &params);
    let filtered = SearchRequest {
        query_text: None,
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: Some(&filter),
    };
    let hits = search_chunks(&conn, &table, &filtered).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, last_doc_id);
    assert_eq!(hits[0].score, 1.0 / 61.0);
}

#[test]
fn tc_326_full_text_ranking_is_restricted_before_the_depth_cut() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    let count = FUSION_DEPTH + 5;
    let mut candidate_doc_id = 0;
    for index in 0..count {
        let is_candidate = index + 1 == count;
        let text = if is_candidate {
            format!("needle {}", "filler ".repeat(60))
        } else {
            "needle needle needle".to_string()
        };
        let vector = if is_candidate {
            [1.0f32, 0.0]
        } else {
            [0.0, 1.0]
        };
        let doc_id = insert_document(
            &conn,
            &table,
            &doc("s", &text),
            &[chunk(&text, 0, text.len(), &vector)],
        )
        .unwrap();
        db.exec(&format!(
            "INSERT INTO items(doc_id, source) VALUES ({doc_id}, 'item')"
        ));
        if is_candidate {
            candidate_doc_id = doc_id;
        }
    }
    let embedding = query("test-model@rev1", vec![0.0, 1.0]);
    let unfiltered = SearchRequest {
        query_text: Some("needle"),
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &unfiltered).unwrap();
    assert!(
        hits.iter().all(|hit| hit.doc_id != candidate_doc_id),
        "the worst full-text candidate is outside the unrestricted depth"
    );

    let params = [SqlParam::Integer(candidate_doc_id)];
    let filter = CandidateFilter::query("SELECT doc_id FROM items WHERE doc_id = ?1", &params);
    let filtered = SearchRequest {
        query_text: Some("needle"),
        query_embedding: Some(&embedding),
        limit: None,
        candidate_filter: Some(&filter),
    };
    let hits = search_chunks(&conn, &table, &filtered).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, candidate_doc_id);
    assert_eq!(hits[0].score, 1.0 / 61.0);
}

#[test]
fn tc_326_candidate_filter_handles_all_parameter_types_and_errors() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let text = "needle";
    let embedding = [1.0f32, 0.0];
    let doc_id = insert_document(
        &conn,
        &table,
        &doc("s", text),
        &[chunk(text, 0, text.len(), &embedding)],
    )
    .unwrap();
    db.exec(
        "CREATE TABLE items(
            doc_id INTEGER PRIMARY KEY,
            rank INTEGER,
            weight REAL,
            tag BLOB,
            note TEXT
        )",
    );
    db.exec(&format!(
        "INSERT INTO items(doc_id, rank, weight, tag, note) \
         VALUES ({doc_id}, 7, 1.5, X'6162', NULL)"
    ));
    let query_embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let run = |filter: &CandidateFilter<'_>| {
        let request = SearchRequest {
            query_text: Some("needle"),
            query_embedding: Some(&query_embedding),
            limit: None,
            candidate_filter: Some(filter),
        };
        search_chunks(&conn, &table, &request)
    };

    let params = [
        SqlParam::Integer(7),
        SqlParam::Real(1.5),
        SqlParam::Blob(b"ab"),
        SqlParam::Null,
    ];
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM items \
         WHERE rank = ?1 AND weight = ?2 AND tag = ?3 AND note IS ?4",
        &params,
    );
    let hits = run(&filter).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, doc_id);

    let params = [SqlParam::Text("missing")];
    let empty = CandidateFilter::query("SELECT doc_id FROM items WHERE note = ?1", &params);
    assert!(run(&empty).unwrap().is_empty());

    let broken = CandidateFilter::query("SELECT nope FROM", &[]);
    assert!(matches!(run(&broken), Err(Error::Sql(_))));
}

#[test]
fn tc_326_candidate_filter_rejects_engine_parameter_names() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    for (source, text, embedding) in [
        ("keep", "apple", [1.0f32, 0.0]),
        ("drop", "apple", [1.0, 0.0]),
        ("other", "banana", [0.0, 1.0]),
    ] {
        insert_document(
            &conn,
            &table,
            &doc(source, text),
            &[chunk(text, 0, text.len(), &embedding)],
        )
        .unwrap();
    }
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    db.exec("INSERT INTO items(doc_id, source) VALUES (1, 'keep'), (2, 'drop'), (3, 'other')");

    let embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let params = [SqlParam::Text("keep")];
    let run = |filter: &CandidateFilter<'_>| {
        let request = SearchRequest {
            query_text: Some("apple"),
            query_embedding: Some(&embedding),
            limit: None,
            candidate_filter: Some(filter),
        };
        search_chunks(&conn, &table, &request)
    };
    let reserved = |sql: &str| {
        let filter = CandidateFilter::query(sql, &params);
        match run(&filter) {
            Err(Error::Sql(message)) => message,
            other => panic!("expected a reserved-parameter error for {sql}, got {other:?}"),
        }
    };

    let hits = run(&CandidateFilter::query(
        "SELECT doc_id FROM items WHERE source = ?1",
        &params,
    ))
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, 1);
    assert_eq!(hits[0].source, "keep");
    assert_eq!(hits[0].score, 2.0 / 61.0);

    let message = reserved("SELECT doc_id FROM items WHERE source = :ragite_embedding");
    assert!(message.contains(":ragite_embedding"), "{message}");
    let message = reserved("SELECT doc_id FROM items WHERE source = :ragite_depth");
    assert!(message.contains(":ragite_depth"), "{message}");
    let message = reserved("SELECT doc_id FROM items WHERE source = :ragite_fts");
    assert!(message.contains(":ragite_fts"), "{message}");

    // The name is only reserved as a parameter token. A string or a comment
    // that mentions it is still the caller's SQL.
    let hits = run(&CandidateFilter::query(
        "SELECT doc_id FROM items WHERE source = ?1 \
         AND ':ragite_embedding' = ':ragite_embedding' /* :ragite_depth :ragite_fts */",
        &params,
    ))
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, 1);
    assert_eq!(hits[0].score, 2.0 / 61.0);

    // `@name` is a different parameter from `:name`.
    let hits = run(&CandidateFilter::query(
        "SELECT doc_id FROM items WHERE source = @ragite_embedding",
        &params,
    ))
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, 1);
    assert_eq!(hits[0].score, 2.0 / 61.0);

    let filter = CandidateFilter::predicate(
        "doc_id IN (SELECT doc_id FROM items WHERE source = :ragite_embedding)",
        &params,
    );
    let message = match run(&filter) {
        Err(Error::Sql(message)) => message,
        other => panic!("expected a reserved-parameter error, got {other:?}"),
    };
    assert!(message.contains(":ragite_embedding"), "{message}");

    // Vector-only search does not bind `:ragite_fts`, so that name still filters.
    let hits = search_chunks(
        &conn,
        &table,
        &SearchRequest {
            query_text: None,
            query_embedding: Some(&embedding),
            limit: None,
            candidate_filter: Some(&CandidateFilter::query(
                "SELECT doc_id FROM items WHERE source = :ragite_fts",
                &params,
            )),
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].doc_id, 1);
    assert_eq!(hits[0].score, 1.0 / 61.0);

    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let restriction = Restriction {
        sql: format!("SELECT chunk_id FROM {chunk_rows} WHERE doc_id = :ragite_depth"),
        params: &[],
    };
    let message = match vector_ids(&conn, &table, &[1.0, 0.0], FUSION_DEPTH, Some(&restriction)) {
        Err(Error::Sql(message)) => message,
        other => panic!("expected a reserved-parameter error, got {other:?}"),
    };
    assert!(message.contains(":ragite_depth"), "{message}");
    let message = match fts_ids(&conn, &table, "apple", FUSION_DEPTH, Some(&restriction)) {
        Err(Error::Sql(message)) => message,
        other => panic!("expected a reserved-parameter error, got {other:?}"),
    };
    assert!(message.contains(":ragite_depth"), "{message}");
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

/// A custom chunker that records its input in the returned metadata.
struct CustomChunker;

impl Chunker for CustomChunker {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        if context.format != "application/x-custom" {
            return Err(format!("unexpected format: {}", context.format));
        }
        if context.text == "fail" {
            return Err("custom chunker failure".to_string());
        }
        Ok(vec![Chunk {
            text: context.text.clone(),
            start: 0,
            end: context.text.chars().count(),
            heading_path: vec!["Inner".to_string()],
            meta_json: Some(r#"{"custom":true}"#.to_string()),
        }])
    }
}

fn chunk_context<'a>(format: &'a str, text: &'a str, title: Option<&str>) -> ChunkContext {
    ChunkContext {
        title: title.map(str::to_string),
        source: "item-source".to_string(),
        format: format.to_string(),
        text: text.to_string(),
    }
}

#[test]
fn tc_309_tc_325_tc_312_context_registers_custom_chunkers_and_builtin_formats() {
    let mut context = Context::new();
    for format in [
        "text/plain",
        "text/markdown",
        "text/html",
        "application/vnd.docling.document+json",
    ] {
        assert!(context.has_format(format), "{format}");
    }
    context
        .register_chunker("Application/X-Custom", CustomChunker)
        .unwrap();
    assert!(context.has_format("application/x-custom"));

    let custom = context
        .prepare(&chunk_context(
            "APPLICATION/X-CUSTOM",
            "custom body",
            Some("Item"),
        ))
        .unwrap();
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].text, "custom body");
    assert_eq!((custom[0].start, custom[0].end), (0, 11));
    assert_eq!(
        custom[0].heading_path,
        vec!["Item".to_string(), "Inner".to_string()]
    );
    assert_eq!(custom[0].meta_json.as_deref(), Some(r#"{"custom":true}"#));

    // A built-in cutter still works, with letter-case matching and no title.
    let plain = context
        .prepare(&chunk_context("TEXT/PLAIN", "a\n\nb", None))
        .unwrap();
    assert_eq!(
        plain.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(plain.iter().all(|c| c.heading_path.is_empty()));

    let markdown = context
        .prepare(&chunk_context("text/markdown", "# Title\n\nBody", None))
        .unwrap();
    assert_eq!(markdown.len(), 2);
    assert_eq!(markdown[1].heading_path, vec!["Title".to_string()]);
    let html = context
        .prepare(&chunk_context("text/html", "<h1>T</h1><p>Body</p>", None))
        .unwrap();
    assert_eq!(html.len(), 2);
    assert_eq!(html[1].heading_path, vec!["T".to_string()]);
    let docling = context
        .prepare(&chunk_context(
            "application/vnd.docling.document+json",
            r##"{"schema_name":"DoclingDocument","texts":[{"self_ref":"#/texts/0","label":"text","text":"Body"}],"body":{"children":[{"$ref":"#/texts/0"}]}}"##,
            None,
        ))
        .unwrap();
    assert_eq!(docling.len(), 1);
    assert_eq!(docling[0].text, "Body");

    // An unregistered format, a format with parameters, and a registration
    // with parameters all fail.
    let unregistered = context
        .prepare(&chunk_context("application/x-unknown", "text", None))
        .unwrap_err();
    assert!(matches!(unregistered, Error::UnsupportedFormat(_)));
    assert!(unregistered.to_string().contains("application/x-unknown"));
    let parameter = context
        .prepare(&chunk_context("text/plain; charset=utf-8", "text", None))
        .unwrap_err();
    assert!(matches!(parameter, Error::UnsupportedFormat(_)));
    assert!(parameter.to_string().contains("charset=utf-8"));
    assert!(matches!(
        context
            .register_chunker("application/x-other; charset=utf-8", CustomChunker)
            .unwrap_err(),
        Error::UnsupportedFormat(_)
    ));

    let failed = context
        .prepare(&chunk_context("application/x-custom", "fail", None))
        .unwrap_err();
    assert!(matches!(failed, Error::Chunking(_)));
    assert!(failed.to_string().contains("custom chunker failure"));
}

#[test]
fn tc_312_tc_294_tc_325_registry_lives_in_the_context_not_the_database() {
    let mut context = Context::new();
    context
        .register_chunker("application/x-custom", CustomChunker)
        .unwrap();
    let custom_chunks = context
        .prepare(&chunk_context("application/x-custom", "custombody", None))
        .unwrap();

    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let custom_embedding = [1.0, 0.0];
    let mut inputs = Vec::new();
    for chunk in &custom_chunks {
        inputs.push(ChunkInput {
            text: &chunk.text,
            start: chunk.start,
            end: chunk.end,
            heading_path: &chunk.heading_path,
            meta_json: chunk.meta_json.as_deref(),
            model_id: "test-model@rev1",
            embedding: &custom_embedding,
        });
    }
    let custom_doc = Document {
        source: "custom.src",
        text: "custombody",
        format: "application/x-custom",
    };
    insert_document(&conn, &table, &custom_doc, &inputs).unwrap();

    let plain_chunks = context
        .prepare(&chunk_context("text/plain", "plainbody", None))
        .unwrap();
    let plain_embedding = [0.0, 1.0];
    let mut plain_inputs = Vec::new();
    for chunk in &plain_chunks {
        plain_inputs.push(ChunkInput {
            text: &chunk.text,
            start: chunk.start,
            end: chunk.end,
            heading_path: &chunk.heading_path,
            meta_json: chunk.meta_json.as_deref(),
            model_id: "test-model@rev1",
            embedding: &plain_embedding,
        });
    }
    let plain_doc = Document {
        source: "plain.src",
        text: "plainbody",
        format: "text/plain",
    };
    insert_document(&conn, &table, &plain_doc, &plain_inputs).unwrap();

    let custom_query = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("custombody"),
        query_embedding: Some(&custom_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "custom.src");
    assert_eq!(hits[0].chunk, "custombody");

    let plain_query = query("test-model@rev1", vec![0.0, 1.0]);
    let request = SearchRequest {
        query_text: Some("plainbody"),
        query_embedding: Some(&plain_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "plain.src");
    assert_eq!(hits[0].chunk, "plainbody");

    // The registry is not in the database: a fresh context does not know the
    // custom format even though the database has a Document of that format.
    let fresh = Context::new();
    let err = fresh
        .prepare(&chunk_context("application/x-custom", "custombody", None))
        .unwrap_err();
    assert!(matches!(err, Error::UnsupportedFormat(_)));
}

#[test]
fn tc_296_tc_309_tc_313_tc_314_pre_cut_chunks_keep_boundaries_offsets_paths_and_metadata() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    let first_text = format!("zebra {}", "a".repeat(520));
    let second_text = format!("omega {}", "b".repeat(520));
    let doc_text = "x".repeat(1200);
    let first_end = first_text.chars().count();
    let second_start = first_end - 13;
    let second_end = second_start + second_text.chars().count();
    let first_path = vec!["Supplied".to_string(), "Path".to_string()];
    let second_path = vec!["Other".to_string()];
    let chunks = [
        ChunkInput {
            text: &first_text,
            start: 0,
            end: first_end,
            heading_path: &first_path,
            meta_json: Some(r#"{"page":7,"note":"metaword"}"#),
            model_id: "test-model@rev1",
            embedding: &[1.0, 0.0],
        },
        ChunkInput {
            text: &second_text,
            start: second_start,
            end: second_end,
            heading_path: &second_path,
            meta_json: None,
            model_id: "test-model@rev1",
            embedding: &[1.0, 0.0],
        },
    ];
    let document = Document {
        source: "supplied.src",
        text: &doc_text,
        format: "text/plain",
    };
    insert_document(&conn, &table, &document, &chunks).unwrap();

    // A word only in the first Chunk finds it with the supplied fields intact.
    // The query vector is far from both stored vectors, so only full-text finds it.
    let first_query = query("test-model@rev1", vec![-1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("zebra"),
        query_embedding: Some(&first_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk, first_text);
    assert_eq!(hits[0].chunk.chars().count(), first_end);
    assert!(hits[0].chunk.chars().count() > 512);
    assert_eq!((hits[0].start, hits[0].end), (0, first_end as i64));
    assert_eq!(hits[0].heading_path, r#"["Supplied","Path"]"#);
    assert_eq!(
        hits[0].meta_json.as_deref(),
        Some(r#"{"page":7,"note":"metaword"}"#)
    );

    let second_query = query("test-model@rev1", vec![-1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("omega"),
        query_embedding: Some(&second_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk, second_text);
    assert_eq!(
        (hits[0].start, hits[0].end),
        (second_start as i64, second_end as i64)
    );
    assert_eq!(hits[0].heading_path, r#"["Other"]"#);
    assert_eq!(hits[0].meta_json, None);

    // meta_json is not part of the full-text index (REQ-133).
    let meta_query = query("test-model@rev1", vec![-1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("metaword"),
        query_embedding: Some(&meta_query),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert!(hits.is_empty(), "meta_json must not be full-text indexed");
}

/// The DOCX fixture from `docling-serve` v1.43.0; see the fixture README.
const DOCLING_DOCX: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/docling-v1.43.0/docx-headings-table.docling.json"
));

#[test]
fn tc_133_tc_319_docling_item_title_sits_above_the_document_headings() {
    let context = Context::new();
    let titled = context
        .prepare(&chunk_context(
            "application/vnd.docling.document+json",
            DOCLING_DOCX,
            Some("Quarterly Procedure"),
        ))
        .unwrap();
    assert_eq!(titled.len(), 9);
    assert_eq!(
        titled[0].heading_path,
        vec!["Quarterly Procedure".to_string()],
        "the title item itself has only the item title above it"
    );
    assert_eq!(
        titled[1].heading_path,
        vec![
            "Quarterly Procedure".to_string(),
            "Field Operations Handbook".to_string()
        ],
        "the item title is outermost, above Docling's own title"
    );
    assert_eq!(
        titled[4].heading_path,
        vec![
            "Quarterly Procedure".to_string(),
            "Field Operations Handbook".to_string(),
            "Overview".to_string(),
            "Equipment".to_string()
        ]
    );
    assert_eq!(
        titled[7].heading_path,
        vec![
            "Quarterly Procedure".to_string(),
            "Field Operations Handbook".to_string(),
            "Measurements".to_string()
        ]
    );
    assert_eq!(
        titled[7].embedding_text(),
        "Quarterly Procedure\nField Operations Handbook\nMeasurements\n\
         Instrument\tUnit\nRain gauge\tmillimetres\nThermometer\tdegrees Celsius"
    );

    // Without an item title the Docling headings stay outermost.
    let untitled = context
        .prepare(&chunk_context(
            "application/vnd.docling.document+json",
            DOCLING_DOCX,
            None,
        ))
        .unwrap();
    assert_eq!(
        untitled[4].heading_path,
        vec![
            "Field Operations Handbook".to_string(),
            "Overview".to_string(),
            "Equipment".to_string()
        ]
    );
    assert_eq!(
        untitled[7].heading_path,
        vec![
            "Field Operations Handbook".to_string(),
            "Measurements".to_string()
        ]
    );
}

#[test]
fn tc_297_tc_318_tc_325_title_is_prepended_and_indexed_with_the_chunk() {
    let context = Context::new();
    let prepared = context
        .prepare(&chunk_context(
            "text/plain",
            "body text",
            Some("titleonlyword"),
        ))
        .unwrap();
    assert_eq!(prepared.len(), 1);
    assert_eq!(prepared[0].text, "body text");
    assert_eq!((prepared[0].start, prepared[0].end), (0, 9));
    assert_eq!(prepared[0].heading_path, vec!["titleonlyword".to_string()]);
    assert_eq!(prepared[0].embedding_text(), "titleonlyword\nbody text");

    // Without a title, no heading-path entry is added.
    let no_title = context
        .prepare(&chunk_context("text/plain", "body text", None))
        .unwrap();
    assert!(no_title[0].heading_path.is_empty());
    assert_eq!(no_title[0].embedding_text(), "body text");

    // For Markdown, the item title sits above the document's own heading path.
    let markdown = context
        .prepare(&chunk_context(
            "text/markdown",
            "# Intro\n\nBody",
            Some("Manual"),
        ))
        .unwrap();
    assert_eq!(markdown.len(), 2);
    assert_eq!(markdown[0].heading_path, vec!["Manual".to_string()]);
    assert_eq!(
        markdown[1].heading_path,
        vec!["Manual".to_string(), "Intro".to_string()]
    );
    assert_eq!(markdown[1].text, "Body");
    assert_eq!(markdown[1].embedding_text(), "Manual\nIntro\nBody");

    // Store the plain Chunk with an embedding far from the query, so only the
    // full-text ranking can find the title-only word.
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let embedding = [0.0, 1.0];
    let input = ChunkInput {
        text: &prepared[0].text,
        start: prepared[0].start,
        end: prepared[0].end,
        heading_path: &prepared[0].heading_path,
        meta_json: prepared[0].meta_json.as_deref(),
        model_id: "test-model@rev1",
        embedding: &embedding,
    };
    let document = Document {
        source: "item.src",
        text: "body text",
        format: "text/plain",
    };
    insert_document(&conn, &table, &document, &[input]).unwrap();

    let query_embedding = query("test-model@rev1", vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("titleonlyword"),
        query_embedding: Some(&query_embedding),
        limit: None,
        candidate_filter: None,
    };
    let hits = search_chunks(&conn, &table, &request).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk, "body text");
    assert_eq!((hits[0].start, hits[0].end), (0, 9));
    assert_eq!(hits[0].heading_path, r#"["titleonlyword"]"#);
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
        candidate_filter: None,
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
        candidate_filter: None,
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
        candidate_filter: None,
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
fn tc_304_tc_317_tc_322_tc_329_document_embedder_groups_limits_and_applies_cutoff() {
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

    // The query text matches no Chunk, so only the vector ranking contributes.
    // The embedder's own cutoff is wider than the Table's and must not be used.
    let embedder = RecordingEmbedder::new(
        ModelDescriptor::new("test-model@rev1", 2, 2.0),
        vec![1.0, 0.0],
    );
    let request = SearchRequest {
        query_text: Some("nomatch"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(
        embedder.calls(),
        vec![("nomatch".to_string(), Role::Query)],
        "query text is embedded with the query role"
    );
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
        query_text: Some("nomatch"),
        query_embedding: None,
        limit: Some(1),
        candidate_filter: None,
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &limited).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].doc_id, doc1);
    assert_eq!(documents[0].passages.len(), 3);
    assert_eq!(embedder.calls().len(), 2);

    // A stricter cutoff recorded on the Table drops the farther Document.
    let strict = ModelDescriptor::new("test-model@rev1", 2, 0.001);
    let strict_table = create_table(&conn, "strict", &strict).unwrap();
    insert_document(
        &conn,
        &strict_table,
        &doc("s1", "apple banana"),
        &[
            chunk("apple", 0, 5, &[1.0, 0.0]),
            chunk("banana", 6, 12, &[0.9, 0.1]),
        ],
    )
    .unwrap();
    let documents =
        search_documents_with_embedder(&conn, &strict_table, &embedder, &request).unwrap();
    assert_eq!(documents.len(), 1, "the Table descriptor cutoff is applied");
    assert_eq!(documents[0].passages[0].chunk, "apple");
    assert_eq!(documents[0].passages.len(), 1);
}

#[test]
fn tc_304_tc_322_tc_329_document_embedder_orders_equal_full_text_scores_by_doc_id() {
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

    let embedder = RecordingEmbedder::new(descriptor(), vec![1.0, 0.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: None,
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(embedder.calls(), vec![("apple".to_string(), Role::Query)]);
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].score, documents[1].score);
    assert_eq!(documents[0].score, 1.0 / 61.0);
    assert_eq!(
        documents.iter().map(|hit| hit.doc_id).collect::<Vec<_>>(),
        vec![doc1, doc2]
    );
    assert_eq!(documents[0].passages.len(), 1);
    assert_eq!(documents[0].passages[0].chunk, "apple");
    assert_eq!(documents[1].passages.len(), 1);
    assert_eq!(documents[1].passages[0].chunk, "banana");
}

#[test]
fn tc_322_tc_326_document_embedder_applies_candidate_filters() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    for (source, text, embedding) in [
        ("keep", "apple", [1.0f32, 0.0]),
        ("drop", "apple", [1.0, 0.0]),
        ("other", "banana", [0.0, 1.0]),
    ] {
        insert_document(
            &conn,
            &table,
            &doc(source, text),
            &[chunk(text, 0, text.len(), &embedding)],
        )
        .unwrap();
    }
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    db.exec("INSERT INTO items(doc_id, source) VALUES (1, 'keep'), (2, 'drop'), (3, 'other')");

    let embedder = RecordingEmbedder::new(descriptor(), vec![1.0, 0.0]);
    let params = [SqlParam::Text("keep")];
    let filter = CandidateFilter::query("SELECT doc_id FROM items WHERE source = ?1", &params);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: Some(&filter),
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].doc_id, 1);
    assert_eq!(documents[0].source, "keep");
    assert_eq!(documents[0].score, 2.0 / 61.0);
    assert_eq!(documents[0].passages.len(), 1);
    assert_eq!(embedder.calls(), vec![("apple".to_string(), Role::Query)]);

    let predicate = CandidateFilter::predicate(
        "doc_id IN (SELECT doc_id FROM items WHERE source = ?)",
        &params,
    );
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: Some(&predicate),
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].source, "keep");
    assert_eq!(documents[0].score, 2.0 / 61.0);

    // The ranking statements still own these names, so a filter that uses one
    // fails instead of sharing the engine's parameter.
    let reserved = |sql: &str| {
        let filter = CandidateFilter::query(sql, &params);
        let request = SearchRequest {
            query_text: Some("apple"),
            query_embedding: None,
            limit: None,
            candidate_filter: Some(&filter),
        };
        match search_documents_with_embedder(&conn, &table, &embedder, &request) {
            Err(Error::Sql(message)) => message,
            other => panic!("expected a reserved-parameter error for {sql}, got {other:?}"),
        }
    };
    for name in [":ragite_embedding", ":ragite_depth", ":ragite_fts"] {
        let message = reserved(&format!("SELECT doc_id FROM items WHERE source = {name}"));
        assert!(message.contains(name), "{message}");
    }

    // A reserved name inside a string or a comment is not a parameter.
    let filter = CandidateFilter::query(
        "SELECT doc_id FROM items WHERE source = ?1 \
         AND ':ragite_embedding' = ':ragite_embedding' /* :ragite_depth :ragite_fts */",
        &params,
    );
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: None,
        limit: None,
        candidate_filter: Some(&filter),
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].doc_id, 1);
    assert_eq!(documents[0].score, 2.0 / 61.0);
}

#[test]
fn tc_322_document_embedder_uses_a_supplied_query_embedding_without_calling() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let doc1 = insert_document(
        &conn,
        &table,
        &doc("text.txt", "apple"),
        &[chunk("apple", 0, 5, &[1.0, 0.0])],
    )
    .unwrap();
    let doc2 = insert_document(
        &conn,
        &table,
        &doc("vector.txt", "banana"),
        &[chunk("banana", 0, 6, &[0.0, 1.0])],
    )
    .unwrap();

    // The embedder would return the apple vector. The supplied embedding is
    // the banana vector, so apple is a full-text hit only.
    let embedder = RecordingEmbedder::new(descriptor(), vec![1.0, 0.0]);
    let supplied = query("test-model@rev1", vec![0.0, 1.0]);
    let request = SearchRequest {
        query_text: Some("apple"),
        query_embedding: Some(&supplied),
        limit: None,
        candidate_filter: None,
    };
    let documents = search_documents_with_embedder(&conn, &table, &embedder, &request).unwrap();
    assert!(embedder.calls().is_empty(), "embedder was not called");
    assert_eq!(documents.len(), 2);
    assert_eq!(documents[0].doc_id, doc1);
    assert_eq!(
        documents[0].score,
        1.0 / 61.0,
        "full-text hit is still fused"
    );
    assert_eq!(documents[0].passages[0].chunk, "apple");
    assert_eq!(documents[1].doc_id, doc2);
    assert_eq!(documents[1].score, 1.0 / 61.0);
    assert_eq!(documents[1].passages[0].chunk, "banana");

    // Vector-only search with a supplied embedding still does not call the
    // embedder. `:ragite_fts` is not bound, so that name still filters.
    db.exec("CREATE TABLE items(doc_id INTEGER PRIMARY KEY, source TEXT NOT NULL)");
    db.exec("INSERT INTO items(doc_id, source) VALUES (1, 'text.txt'), (2, 'vector.txt')");
    let params = [SqlParam::Text("vector.txt")];
    let documents = search_documents_with_embedder(
        &conn,
        &table,
        &embedder,
        &SearchRequest {
            query_text: None,
            query_embedding: Some(&supplied),
            limit: None,
            candidate_filter: Some(&CandidateFilter::query(
                "SELECT doc_id FROM items WHERE source = :ragite_fts",
                &params,
            )),
        },
    )
    .unwrap();
    assert!(embedder.calls().is_empty(), "embedder was not called");
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].doc_id, doc2);
    assert_eq!(documents[0].score, 1.0 / 61.0);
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

#[test]
fn tc_26_tc_223_rank_terms_are_one_over_sixty_plus_rank() {
    use crate::reciprocal_rank_fusion;

    let both = reciprocal_rank_fusion(&[10, 20], &[10, 30]);
    let score = |id: i64| {
        both.iter()
            .find(|(chunk, _)| *chunk == id)
            .map(|(_, score)| *score)
            .unwrap_or_else(|| panic!("missing chunk {id} in {both:?}"))
    };
    assert_eq!(score(10), 2.0 / 61.0);
    assert_eq!(score(20), 1.0 / 62.0);
    assert_eq!(score(30), 1.0 / 62.0);
    assert_eq!(reciprocal_rank_fusion(&[5], &[]), vec![(5, 1.0 / 61.0)]);
    assert_eq!(reciprocal_rank_fusion(&[], &[8]), vec![(8, 1.0 / 61.0)]);
}

#[test]
fn tc_111_tc_224_tc_256_fused_order_and_document_scores() {
    use crate::{FusedChunk, best_document_scores, order_fused_chunks};

    let mut chunks = vec![
        FusedChunk {
            chunk_id: 2,
            doc_id: 4,
            score: 1.0 / 61.0,
        },
        FusedChunk {
            chunk_id: 1,
            doc_id: 4,
            score: 2.0 / 61.0,
        },
        FusedChunk {
            chunk_id: 9,
            doc_id: 2,
            score: 1.0 / 61.0,
        },
        FusedChunk {
            chunk_id: 4,
            doc_id: 2,
            score: 1.0 / 61.0,
        },
        FusedChunk {
            chunk_id: 8,
            doc_id: 1,
            score: 1.0 / 61.0,
        },
    ];
    order_fused_chunks(&mut chunks);
    let order: Vec<(i64, i64)> = chunks
        .iter()
        .map(|chunk| (chunk.doc_id, chunk.chunk_id))
        .collect();
    assert_eq!(order, vec![(4, 1), (1, 8), (2, 4), (2, 9), (4, 2)]);
    assert_eq!(
        best_document_scores(&chunks),
        vec![(4, 2.0 / 61.0), (1, 1.0 / 61.0), (2, 1.0 / 61.0)]
    );
}

#[test]
fn tc_324_a_table_can_live_in_an_attached_schema() {
    let db = TestDb::open();
    db.exec("ATTACH ':memory:' AS archive");
    let conn = db.conn();
    let table = create_table_in(&conn, Some("archive"), "docs", &descriptor()).unwrap();
    assert_eq!(table.schema(), Some("archive"));
    for name in [
        "docs_documents",
        "docs_chunk_rows",
        "docs_vec",
        "docs_fts",
        "docs_meta",
    ] {
        let attached = format!("archive.{name}");
        assert!(
            unsafe { crate::sql::table_exists_in(db.db, Some("archive"), name) }.unwrap(),
            "{attached} is missing"
        );
        assert!(
            !unsafe { crate::sql::table_exists_in(db.db, None, name) }.unwrap(),
            "{name} leaked into main"
        );
    }
    let embedding = [0.25_f32, 0.75];
    let chunks = [chunk("hello", 0, 5, &embedding)];
    let doc_id = insert_document(&conn, &table, &doc("a", "hello"), &chunks).unwrap();
    assert_eq!(doc_id, 1);
    assert_eq!(
        db.scalar_i64("SELECT count(*) FROM archive.docs_documents"),
        1
    );
    assert_eq!(db.scalar_i64("SELECT count(*) FROM archive.docs_vec"), 1);
    assert_eq!(
        open_table_in(&conn, Some("archive"), "docs")
            .unwrap()
            .descriptor(),
        &descriptor()
    );

    let hits = search_chunks(
        &conn,
        &table,
        &SearchRequest {
            query_text: Some("hello"),
            query_embedding: Some(&query("test-model@rev1", vec![0.25, 0.75])),
            limit: None,
            candidate_filter: None,
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].chunk, "hello");

    drop_table_in(&conn, Some("archive"), "docs").unwrap();
    for name in ["docs_documents", "docs_meta", "docs_vec", "docs_fts"] {
        assert!(
            !unsafe { crate::sql::table_exists_in(db.db, Some("archive"), name) }.unwrap(),
            "archive.{name} was left behind"
        );
    }
}

#[test]
fn tc_shared_ranking_helpers_take_a_chunk_id_restriction() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();
    let text = "needle";
    let embedding = [1.0f32, 0.0];
    for source in ["keep", "drop"] {
        insert_document(
            &conn,
            &table,
            &doc(source, text),
            &[chunk(text, 0, text.len(), &embedding)],
        )
        .unwrap();
    }

    // A restriction like the one the SQLite extension's pushed equalities build:
    // only the first Document's Chunk.
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let restriction = Restriction {
        sql: format!("SELECT chunk_id FROM {chunk_rows} WHERE doc_id = ?1"),
        params: &[SqlParam::Integer(1)],
    };

    let vector = vector_ids(&conn, &table, &[1.0, 0.0], FUSION_DEPTH, Some(&restriction)).unwrap();
    assert_eq!(vector, vec![1]);

    let full_text = fts_ids(&conn, &table, "needle", FUSION_DEPTH, Some(&restriction)).unwrap();
    assert_eq!(full_text, vec![1]);

    let doc_of = chunk_doc_ids(&conn, &table, &[1, 2]).unwrap();
    assert_eq!(doc_of[&1], 1);
    assert_eq!(doc_of[&2], 2);
}

/// One text column, in row order. Used to show a failed open changed nothing.
fn text_column(db: &TestDb, sql: &str) -> Vec<String> {
    let stmt = unsafe { Stmt::prepare(db.db, sql) }.unwrap_or_else(|err| panic!("{sql}: {err}"));
    let mut rows = Vec::new();
    while stmt.step().unwrap() {
        rows.push(stmt.column_text(0).unwrap_or_default());
    }
    rows
}

const LEGACY_UPGRADE: &str =
    "table docs uses the old schema and must be recreated and re-indexed for 2.0";

/// Shadow tables from `ragite/v1.1.10` `create_shadows`. Version 2.0 looks up
/// `docs_meta` (`main.docs_meta` when the schema is main) and that table does
/// not exist. The model id lives in `docs_model.technical_id` instead.
fn create_v1_shadows(db: &TestDb, schema_prefix: &str) {
    let qualify = |name: &str| {
        if schema_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{schema_prefix}{name}")
        }
    };
    db.exec(&format!(
        "CREATE TABLE {} (
            doc_id INTEGER PRIMARY KEY AUTOINCREMENT,
            source TEXT NOT NULL,
            text TEXT NOT NULL,
            format TEXT NOT NULL,
            hash TEXT NOT NULL
        )",
        qualify("docs_documents")
    ));
    db.exec(&format!(
        "CREATE TABLE {} (
            chunk_id INTEGER PRIMARY KEY AUTOINCREMENT,
            doc_id INTEGER NOT NULL,
            start INTEGER NOT NULL,
            end INTEGER NOT NULL,
            heading_path TEXT NOT NULL,
            text TEXT NOT NULL,
            meta_json TEXT
        )",
        qualify("docs_chunk_rows")
    ));
    db.exec(&format!(
        "CREATE TABLE {} (technical_id TEXT NOT NULL)",
        qualify("docs_model")
    ));
    db.exec(&format!(
        "CREATE VIRTUAL TABLE {} USING vec0(embedding float[2] distance_metric=cosine)",
        qualify("docs_vec")
    ));
    db.exec(&format!(
        "CREATE VIRTUAL TABLE {} USING fts5(text, tokenize = 'unicode61', content='', contentless_delete=1)",
        qualify("docs_fts")
    ));
    db.exec(&format!(
        "INSERT INTO {} (technical_id) VALUES ('potion-retrieval-32M@v1')",
        qualify("docs_model")
    ));
    db.exec(&format!(
        "INSERT INTO {} (source, text, format, hash) VALUES ('a.txt', 'hello', 'text/plain', 'abc')",
        qualify("docs_documents")
    ));
    db.exec(&format!(
        "INSERT INTO {} (doc_id, start, end, heading_path, text, meta_json) \
         VALUES (1, 0, 5, '[]', 'hello', NULL)",
        qualify("docs_chunk_rows")
    ));
    db.exec(&format!(
        "INSERT INTO {} (rowid, embedding) VALUES (1, X'0000803f00000040')",
        qualify("docs_vec")
    ));
}

fn v1_snapshot(db: &TestDb, schema: &str) -> Vec<Vec<String>> {
    let master = if schema.is_empty() {
        "sqlite_master".to_string()
    } else {
        format!("{schema}.sqlite_master")
    };
    let q = |name: &str| {
        if schema.is_empty() {
            name.to_string()
        } else {
            format!("{schema}.{name}")
        }
    };
    vec![
        text_column(
            db,
            &format!(
                "SELECT type || ' ' || name || ' ' || ifnull(sql, '') FROM {master} \
                 WHERE name LIKE 'docs%' ORDER BY 1"
            ),
        ),
        text_column(
            db,
            &format!(
                "SELECT technical_id FROM {} ORDER BY technical_id",
                q("docs_model")
            ),
        ),
        text_column(
            db,
            &format!(
                "SELECT doc_id || ' ' || source || ' ' || text || ' ' || format || ' ' || hash \
                 FROM {} ORDER BY doc_id",
                q("docs_documents")
            ),
        ),
        text_column(
            db,
            &format!(
                "SELECT chunk_id || ' ' || doc_id || ' ' || start || ' ' || \"end\" || ' ' || \
                 heading_path || ' ' || text || ' ' || ifnull(meta_json, '') \
                 FROM {} ORDER BY chunk_id",
                q("docs_chunk_rows")
            ),
        ),
        text_column(
            db,
            &format!(
                "SELECT rowid || ' ' || hex(embedding) FROM {} ORDER BY rowid",
                q("docs_vec")
            ),
        ),
    ]
}

#[test]
fn opening_a_1_1_table_explains_that_it_must_be_recreated() {
    let db = TestDb::open();
    let conn = db.conn();
    crate::vec::ensure(db.db).unwrap();

    let missing = open_table(&conn, "docs").unwrap_err();
    assert_eq!(missing, Error::TableMissing("docs".to_string()));
    assert!(!missing.to_string().contains("old schema"));

    db.exec("CREATE TABLE widgets(id INTEGER PRIMARY KEY, name TEXT NOT NULL)");
    db.exec("INSERT INTO widgets(name) VALUES ('kept')");
    db.exec("CREATE TABLE notes_model(technical_id TEXT NOT NULL)");
    db.exec("INSERT INTO notes_model(technical_id) VALUES ('unrelated')");
    db.exec("CREATE TABLE plain_documents(id INTEGER PRIMARY KEY)");
    db.exec("CREATE TABLE plain_chunk_rows(id INTEGER PRIMARY KEY)");
    db.exec("CREATE TABLE plain_model(id INTEGER PRIMARY KEY, label TEXT NOT NULL)");
    db.exec("INSERT INTO plain_model(label) VALUES ('not-ragite')");
    for name in ["docs", "widgets", "notes", "plain"] {
        let err = open_table(&conn, name).unwrap_err();
        assert_eq!(err, Error::TableMissing(name.to_string()), "{err}");
    }

    create_v1_shadows(&db, "");
    let before = v1_snapshot(&db, "");
    let unrelated_before = text_column(&db, "SELECT name FROM widgets ORDER BY name");

    let err = open_table(&conn, "docs").unwrap_err();
    assert_eq!(err, Error::LegacySchema("docs".to_string()));
    assert_eq!(err.to_string(), LEGACY_UPGRADE);
    assert_eq!(v1_snapshot(&db, ""), before);
    assert!(!db.table_exists("docs_meta"));

    // The extension opens with an explicit schema name (`main.docs_meta`).
    let qualified = open_table_in(&conn, Some("main"), "docs").unwrap_err();
    assert_eq!(qualified.to_string(), LEGACY_UPGRADE);
    assert_eq!(v1_snapshot(&db, ""), before);

    let created = create_table(&conn, "docs", &descriptor()).unwrap_err();
    assert!(created.to_string().contains("already exists"), "{created}");
    assert_eq!(v1_snapshot(&db, ""), before);
    assert_eq!(
        text_column(&db, "SELECT name FROM widgets ORDER BY name"),
        unrelated_before
    );
    assert_eq!(
        text_column(&db, "SELECT technical_id FROM notes_model"),
        vec!["unrelated".to_string()]
    );
    assert_eq!(
        text_column(&db, "SELECT label FROM plain_model"),
        vec!["not-ragite".to_string()]
    );

    let pages = create_table(&conn, "pages", &descriptor()).unwrap();
    assert_eq!(
        open_table(&conn, "pages").unwrap().descriptor(),
        pages.descriptor()
    );
    assert_eq!(
        open_table(&conn, "docs").unwrap_err().to_string(),
        LEGACY_UPGRADE
    );
    assert_eq!(v1_snapshot(&db, ""), before);
}

#[test]
fn opening_a_1_1_table_in_an_attached_schema_leaves_its_rows() {
    let db = TestDb::open();
    let conn = db.conn();
    crate::vec::ensure(db.db).unwrap();
    db.exec("ATTACH ':memory:' AS archive");
    create_v1_shadows(&db, "archive.");
    let before = v1_snapshot(&db, "archive");

    let err = open_table_in(&conn, Some("archive"), "docs").unwrap_err();
    assert_eq!(err, Error::LegacySchema("docs".to_string()));
    assert_eq!(
        err.to_string(),
        "table docs uses the old schema and must be recreated and re-indexed for 2.0"
    );
    assert_eq!(
        open_table(&conn, "docs").unwrap_err(),
        Error::TableMissing("docs".to_string())
    );
    assert_eq!(v1_snapshot(&db, "archive"), before);
    assert!(!db.table_exists("docs_documents"));
    assert!(!db.table_exists("docs_meta"));
}

#[test]
fn dropping_a_1_1_table_removes_the_model_and_leaves_other_tables() {
    let db = TestDb::open();
    let conn = db.conn();
    crate::vec::ensure(db.db).unwrap();
    db.exec("CREATE TABLE widgets(name TEXT NOT NULL)");
    db.exec("INSERT INTO widgets(name) VALUES ('kept')");
    create_v1_shadows(&db, "");
    drop_table(&conn, "docs").unwrap();
    let left = text_column(
        &db,
        "SELECT name FROM sqlite_master WHERE name LIKE 'docs%' ORDER BY name",
    );
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        open_table(&conn, "docs").unwrap_err(),
        Error::TableMissing("docs".to_string())
    );
    assert_eq!(
        text_column(&db, "SELECT name FROM widgets"),
        vec!["kept".to_string()]
    );

    db.exec("ATTACH ':memory:' AS archive");
    create_v1_shadows(&db, "archive.");
    drop_table_in(&conn, Some("archive"), "docs").unwrap();
    let left = text_column(
        &db,
        "SELECT name FROM archive.sqlite_master WHERE name LIKE 'docs%' ORDER BY name",
    );
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(
        open_table_in(&conn, Some("archive"), "docs").unwrap_err(),
        Error::TableMissing("docs".to_string())
    );
    assert_eq!(
        text_column(&db, "SELECT name FROM widgets"),
        vec!["kept".to_string()]
    );
}

#[test]
fn tc_301_full_text_search_folds_case_and_diacritics_in_four_languages() {
    let db = TestDb::open();
    let conn = db.conn();
    let table = create_table(&conn, "docs", &descriptor()).unwrap();

    // (language, stored text, queries that must find it). The stored vectors
    // point away from the query vector, so only the full-text ranking can
    // return a hit and the vector ranking cannot mask a tokenizer miss.
    let cases: [(&str, &str, &[&str]); 4] = [
        (
            "English",
            "The CAF\u{c9} serves a na\u{ef}ve R\u{e9}sum\u{e9}.",
            &["cafe", "CAFE", "naive", "resume", "cafe naive"],
        ),
        (
            "German",
            "Die \u{dc}bung f\u{fc}r den \u{c4}pfelbaum und das \u{d6}l.",
            &[
                "ubung",
                "UBUNG",
                "\u{fc}bung",
                "apfelbaum",
                "ol",
                "Ubung Apfelbaum",
            ],
        ),
        (
            "Spanish",
            "La CANCI\u{d3}N del ni\u{f1}o y el ping\u{fc}ino.",
            &[
                "cancion",
                "Canci\u{f3}n",
                "nino",
                "pinguino",
                "cancion nino",
            ],
        ),
        (
            "Portuguese",
            "A a\u{e7}\u{e3}o do cora\u{e7}\u{e3}o em S\u{e3}o Paulo.",
            &["acao", "A\u{c7}\u{c3}O", "coracao", "sao", "acao coracao"],
        ),
    ];
    let mut ids = Vec::new();
    for (language, text, _) in cases {
        let end = text.chars().count();
        let id = insert_document(
            &conn,
            &table,
            &doc(language, text),
            &[chunk(text, 0, end, &[1.0, 0.0])],
        )
        .unwrap();
        ids.push(id);
    }

    let far = query("test-model@rev1", vec![-1.0, 0.0]);
    for ((language, text, queries), id) in cases.iter().zip(&ids) {
        for q in *queries {
            let request = SearchRequest {
                query_text: Some(q),
                query_embedding: Some(&far),
                limit: None,
                candidate_filter: None,
            };
            let hits = search_chunks(&conn, &table, &request).unwrap();
            assert_eq!(
                hits.iter().map(|hit| hit.doc_id).collect::<Vec<_>>(),
                vec![*id],
                "{language}: {q:?} should find only {text:?}"
            );
            assert_eq!(hits[0].chunk, *text, "{language}: {q:?}");
        }
    }

    // No stemming: a prefix of a token is not a hit.
    let request = SearchRequest {
        query_text: Some("canci"),
        query_embedding: Some(&far),
        limit: None,
        candidate_filter: None,
    };
    assert!(search_chunks(&conn, &table, &request).unwrap().is_empty());
}
