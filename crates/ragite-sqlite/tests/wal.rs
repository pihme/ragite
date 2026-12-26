//! Writer connections and concurrent searches under WAL (TC-306).
//!
//! These tests drive several `sqlite3` processes against one database file.
//! The writer that holds a transaction signals with a file and waits for the
//! test to release it, so the reader and the second writer run while the write
//! lock is definitely held. `.shell` is a POSIX shell, so the file is unix-only;
//! the behaviour does not depend on the platform, only the test harness does.
//!
//! The third test opens SQLite through the C API to read the result code of a
//! refused write, which the `sqlite3` shell does not print.

#![cfg(unix)]

mod common;

use std::ffi::{CString, c_char, c_int, c_void};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::time::{Duration, Instant};

use common::{Out, cell, extension_path, parse_json};

const SQLITE_OK: c_int = 0;
const SQLITE_BUSY: c_int = 5;
const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;

/// Each WAL test spawns several `sqlite3` processes that load the ~500 MB
/// model. Running them concurrently (default test threads) stacks those
/// processes and can exhaust memory or starve a writer's busy timeout. This
/// guard serializes them within the binary; keep heavy extension tests behind
/// it rather than relying on a busy timeout.
static HEAVY_SERIAL: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

fn heavy_guard() -> std::sync::MutexGuard<'static, ()> {
    HEAVY_SERIAL
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .expect("heavy-test lock poisoned")
}

#[link(name = "sqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
    fn sqlite3_enable_load_extension(db: *mut c_void, on_off: c_int) -> c_int;
    fn sqlite3_load_extension(
        db: *mut c_void,
        file: *const c_char,
        proc_name: *const c_char,
        err_msg: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: *mut c_void,
        arg: *mut c_void,
        err_msg: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_free(ptr: *mut c_void);
}

/// A host connection owned by this C-API test.
struct Host {
    db: *mut c_void,
}

impl Host {
    fn open(database: &Path) -> Self {
        let name = CString::new(database.to_str().unwrap()).unwrap();
        let mut db = ptr::null_mut();
        let rc = unsafe {
            sqlite3_open_v2(
                name.as_ptr(),
                &mut db,
                SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE,
                ptr::null(),
            )
        };
        assert_eq!(rc, SQLITE_OK, "open {}", database.display());
        let host = Self { db };
        assert_eq!(
            unsafe { sqlite3_enable_load_extension(host.db, 1) },
            SQLITE_OK
        );
        let extension = CString::new(extension_path().to_str().unwrap()).unwrap();
        let mut err = ptr::null_mut();
        let rc =
            unsafe { sqlite3_load_extension(host.db, extension.as_ptr(), ptr::null(), &mut err) };
        if rc != SQLITE_OK {
            let message = if err.is_null() {
                "load_extension failed".to_string()
            } else {
                let message = unsafe { std::ffi::CStr::from_ptr(err) }
                    .to_string_lossy()
                    .into_owned();
                unsafe { sqlite3_free(err.cast()) };
                message
            };
            panic!("load extension: {message}");
        }
        host
    }

    fn try_exec(&self, sql: &str) -> c_int {
        let text = CString::new(sql).unwrap();
        unsafe {
            sqlite3_exec(
                self.db,
                text.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        }
    }

    fn exec(&self, sql: &str) {
        let rc = self.try_exec(sql);
        assert_eq!(rc, SQLITE_OK, "{sql}");
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            sqlite3_close_v2(self.db);
        }
    }
}

fn load_line() -> String {
    format!(
        ".load {}\n",
        extension_path().display().to_string().replace('\\', "/")
    )
}

/// Run one script through the `sqlite3` shell on a database file.
fn run_file(database: &Path, script: &str) -> Out {
    let mut child = Command::new("sqlite3")
        .args(["-json", "-batch"])
        .arg(database)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sqlite3");
    let full = format!("{}{script}", load_line());
    child
        .stdin
        .take()
        .unwrap()
        .write_all(full.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Out {
        status: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn ok_file(database: &Path, script: &str) -> Out {
    let out = run_file(database, script);
    assert!(
        out.status,
        "sqlite failed\nstderr: {}\nstdout: {}",
        out.stderr, out.stdout
    );
    out
}

/// A per-test database directory, removed on drop.
struct Dir {
    path: PathBuf,
}

impl Dir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ragite-wal-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn wait_for_file(mut child: Child, path: &Path, label: &str) -> Child {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if path.is_file() {
            return child;
        }
        if child.try_wait().unwrap().is_some() {
            let output = child.wait_with_output().unwrap();
            panic!(
                "{label} exited before {} appeared\nstderr: {}\nstdout: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout)
            );
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {label} at {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_child(mut child: Child, label: &str) -> std::process::Output {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("{label} did not finish");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

fn setup(database: &Path) {
    ok_file(
        database,
        "PRAGMA journal_mode=WAL;
         CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text, source) VALUES ('gazelle alpha', 'committed.txt');",
    );
    let out = ok_file(database, "PRAGMA journal_mode;");
    let rows = parse_json(&out.stdout);
    assert_eq!(cell(&rows, 0, "journal_mode"), "wal");
}

#[test]
fn tc_306_wal_held_write_hides_the_pending_document_and_reports_contention() {
    let _guard = heavy_guard();
    let dir = Dir::new("held-write");
    let database = dir.file("docs.db");
    let held = dir.file("held");
    let release = dir.file("release");
    setup(&database);

    // Writer A inserts a Document and keeps the write transaction open. The
    // marker is touched only after the INSERT statement has run, and the
    // shell waits here until the test releases it.
    let mut writer = Command::new("sqlite3")
        .args(["-json", "-batch"])
        .arg(&database)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sqlite3");
    // A dot command is only recognised at the start of a line, so the held
    // lines carry no indentation.
    let script = format!(
        "{}.timeout 0\nBEGIN IMMEDIATE;\n\
         INSERT INTO docs(text, source) VALUES ('gazelle pending', 'pending.txt');\n\
         .shell touch {}\n\
         .shell while [ ! -f {} ]; do sleep 0.05; done\n\
         COMMIT;\n",
        load_line(),
        held.display(),
        release.display()
    );
    writer
        .stdin
        .as_mut()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    writer.stdin.as_mut().unwrap().flush().unwrap();
    let mut writer = wait_for_file(writer, &held, "the held write");

    // A reader on its own connection sees only the committed Document, and
    // the open write does not fail it.
    let out = ok_file(
        &database,
        ".timeout 0
         SELECT count(*) AS documents FROM docs;
         SELECT count(*) AS pending FROM docs_chunks WHERE docs_chunks MATCH 'pending';
         SELECT count(*) AS committed FROM docs_chunks WHERE docs_chunks MATCH 'gazelle';
         SELECT chunk, source FROM docs_chunks WHERE docs_chunks MATCH 'gazelle';",
    );
    let rows = parse_json(&out.stdout);
    assert_eq!(cell(&rows, 0, "documents"), "1");
    assert_eq!(cell(&rows, 1, "pending"), "0");
    assert_eq!(cell(&rows, 2, "committed"), "1");
    assert_eq!(cell(&rows, 3, "chunk"), "gazelle alpha");
    assert_eq!(cell(&rows, 3, "source"), "committed.txt");

    // A second writer is told about the contention instead of corrupting the
    // database, and its statement leaves nothing behind.
    let out = run_file(
        &database,
        ".timeout 0
         INSERT INTO docs(text) VALUES ('contender');",
    );
    assert!(!out.status, "the second writer should be refused");
    assert!(
        out.stderr.contains("database is locked"),
        "contention is reported for retry: {}\n{}",
        out.stderr,
        out.stdout
    );
    let out = ok_file(&database, "SELECT count(*) AS documents FROM docs;");
    assert_eq!(cell(&parse_json(&out.stdout), 0, "documents"), "1");

    // Releasing A commits the pending Document, which is then complete.
    std::fs::write(&release, b"go").unwrap();
    drop(writer.stdin.take());
    let output = wait_for_child(writer, "the held writer");
    assert!(
        output.status.success(),
        "held writer failed\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    // The committed Document is complete, and the refused writer retries on a
    // new connection and succeeds.
    let out = ok_file(
        &database,
        ".timeout 0
         SELECT count(*) AS documents FROM docs;
         SELECT count(*) AS pending FROM docs_chunks WHERE docs_chunks MATCH 'pending';
         SELECT chunk, source FROM docs_chunks WHERE docs_chunks MATCH 'pending';
         INSERT INTO docs(text) VALUES ('contender');
         SELECT count(*) AS documents FROM docs;",
    );
    let rows = parse_json(&out.stdout);
    assert_eq!(cell(&rows, 0, "documents"), "2");
    assert_eq!(cell(&rows, 1, "pending"), "1");
    assert_eq!(cell(&rows, 2, "chunk"), "gazelle pending");
    assert_eq!(cell(&rows, 2, "source"), "pending.txt");
    assert_eq!(cell(&rows, 3, "documents"), "3");
}

#[test]
fn tc_306_wal_several_writers_and_readers_run_together() {
    const WRITERS: usize = 2;
    const PER_WRITER: usize = 3;

    let _guard = heavy_guard();
    let dir = Dir::new("writers-and-readers");
    let database = dir.file("docs.db");
    setup(&database);
    ok_file(&database, "DELETE FROM docs;");

    let mut writers = Vec::new();
    for writer in 0..WRITERS {
        let mut child = Command::new("sqlite3")
            .args(["-json", "-batch"])
            .arg(&database)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("sqlite3");
        // A generous busy timeout: on a loaded CI runner the other writer's
        // embedding and writes can take seconds, and the writers must serialize
        // (wait) rather than give up and fail the whole test.
        let mut script = format!("{}.timeout 60000\n", load_line());
        for item in 0..PER_WRITER {
            script.push_str(&format!(
                "INSERT INTO docs(text, source) VALUES ('walwriter {writer} item {item}', 'w{writer}-{item}');\n\
                 .shell sleep 0.05\n"
            ));
        }
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        writers.push(child);
    }

    // Readers run while the writers take and release the write lock.
    for _ in 0..3 {
        // One statement: all three counts share one committed snapshot.
        let out = run_file(
            &database,
            ".timeout 10000
             SELECT (SELECT count(*) FROM docs) AS documents,
                    (SELECT count(*) FROM docs_chunks WHERE docs_chunks MATCH 'walwriter') AS chunks,
                    (SELECT count(*) FROM docs_chunks
                       WHERE docs_chunks MATCH 'walwriter'
                         AND (chunk IS NULL OR chunk = '')) AS empty;",
        );
        assert!(
            out.status,
            "a reader must not fail while a write is in progress\nstderr: {}\nstdout: {}",
            out.stderr, out.stdout
        );
        let rows = parse_json(&out.stdout);
        let documents = cell(&rows, 0, "documents").parse::<i64>().unwrap();
        assert_eq!(cell(&rows, 0, "chunks"), documents.to_string());
        assert_eq!(cell(&rows, 0, "empty"), "0", "a partial Document appeared");
        assert!(
            (0..=(WRITERS * PER_WRITER) as i64).contains(&documents),
            "{documents} Documents"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    for writer in writers {
        let output = writer.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "writer failed\nstderr: {}\nstdout: {}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }

    let out = ok_file(
        &database,
        "SELECT count(*) AS documents FROM docs;
         SELECT count(*) AS chunks FROM docs_chunk_rows;
         SELECT count(*) AS vectors FROM docs_vec;
         SELECT count(*) AS full_text FROM docs_fts;
         SELECT count(*) AS documents_without_chunks FROM docs_documents d
           WHERE NOT EXISTS (SELECT 1 FROM docs_chunk_rows c WHERE c.doc_id = d.doc_id);
         SELECT count(*) AS chunks_without_documents FROM docs_chunk_rows c
           WHERE NOT EXISTS (SELECT 1 FROM docs_documents d WHERE d.doc_id = c.doc_id);
         SELECT count(*) AS changed_text FROM docs_chunk_rows c
           JOIN docs_documents d ON d.doc_id = c.doc_id WHERE c.text <> d.text;
         SELECT count(*) AS unmatched FROM docs_chunks WHERE docs_chunks MATCH 'walwriter';",
    );
    let rows = parse_json(&out.stdout);
    let expected = (WRITERS * PER_WRITER).to_string();
    assert_eq!(cell(&rows, 0, "documents"), expected);
    assert_eq!(cell(&rows, 1, "chunks"), expected);
    assert_eq!(cell(&rows, 2, "vectors"), expected);
    assert_eq!(cell(&rows, 3, "full_text"), expected);
    assert_eq!(cell(&rows, 4, "documents_without_chunks"), "0");
    assert_eq!(cell(&rows, 5, "chunks_without_documents"), "0");
    assert_eq!(cell(&rows, 6, "changed_text"), "0");
    assert_eq!(cell(&rows, 7, "unmatched"), expected);
}

#[test]
fn tc_306_extension_reports_write_contention_as_sqlite_busy() {
    let _guard = heavy_guard();
    let dir = Dir::new("busy-code");
    let database = dir.file("docs.db");
    let first = Host::open(&database);
    first.exec("PRAGMA journal_mode=WAL");
    first.exec("PRAGMA busy_timeout=0");
    first.exec("CREATE VIRTUAL TABLE docs USING ragite");
    first.exec("BEGIN IMMEDIATE");
    first.exec("INSERT INTO docs(text) VALUES ('pending')");

    // A host recognises write contention by the result code, not the message.
    let second = Host::open(&database);
    second.exec("PRAGMA busy_timeout=0");
    assert_eq!(
        second.try_exec("INSERT INTO docs(text) VALUES ('contender')"),
        SQLITE_BUSY,
        "a refused write is reported as SQLITE_BUSY so the host can retry"
    );

    // The refused statement committed nothing; the retry after the commit
    // succeeds.
    first.exec("COMMIT");
    assert_eq!(
        second.try_exec("INSERT INTO docs(text) VALUES ('contender')"),
        SQLITE_OK
    );
}
