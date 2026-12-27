//! RAGite 1.1 databases can be dropped and then created again (REQ-145, TC-330).
//!
//! The host is the system `sqlite3` CLI. A 2.0 table is created, then its
//! `docs_meta` row is replaced by the 1.1 `docs_model` table. The next
//! connection is what a real 1.1 file sees.

#[allow(dead_code)]
mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{Out, cell, extension_path, parse_json};

const UPGRADE: &str = "table docs uses the old schema and must be recreated and re-indexed for 2.0";

fn sqlite_on(path: &Path, script: &str) -> Out {
    let mut child = Command::new("sqlite3")
        .args(["-json", "-batch"])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sqlite3");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!(".load {}\n{script}", extension_path().display()).as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Out {
        status: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn fresh(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "ragite-legacy-{label}-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&path);
    let setup = "CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text, source) VALUES ('kept row', 'a.txt');
         CREATE TABLE widgets(name TEXT NOT NULL);
         INSERT INTO widgets(name) VALUES ('other');
         DROP TABLE docs_meta;
         CREATE TABLE docs_model(technical_id TEXT NOT NULL);
         INSERT INTO docs_model(technical_id) VALUES ('old-model');";
    let out = sqlite_on(&path, setup);
    assert!(
        out.status,
        "setup failed\nstderr: {}\nstdout: {}",
        out.stderr, out.stdout
    );
    path
}

fn assert_upgrade_keeps_rows(path: &Path, statement: &str) {
    let failed = sqlite_on(path, statement);
    assert!(!failed.status, "expected failure, got {}", failed.stdout);
    assert!(
        failed.stderr.contains(UPGRADE),
        "stderr: {}\nstdout: {}",
        failed.stderr,
        failed.stdout
    );
    let rows = sqlite_on(
        path,
        "SELECT text FROM docs_documents;
         SELECT technical_id FROM docs_model;
         SELECT name FROM widgets;",
    );
    assert!(
        rows.status,
        "rows changed\nstderr: {}\nstdout: {}",
        rows.stderr, rows.stdout
    );
    let parsed = parse_json(&rows.stdout);
    assert_eq!(cell(&parsed, 0, "text"), "kept row");
    assert_eq!(cell(&parsed, 1, "technical_id"), "old-model");
    assert_eq!(cell(&parsed, 2, "name"), "other");
}

fn assert_drop_then_create(path: &Path, drop_sql: &str) {
    let out = sqlite_on(
        path,
        &format!(
            "{drop_sql};
             SELECT group_concat(name, ',') AS left FROM (
               SELECT name FROM sqlite_master WHERE name GLOB 'docs*' ORDER BY name
             );
             SELECT name FROM widgets;
             CREATE VIRTUAL TABLE docs USING ragite;
             SELECT count(*) AS n FROM docs;"
        ),
    );
    assert!(
        out.status,
        "drop failed\nstderr: {}\nstdout: {}",
        out.stderr, out.stdout
    );
    let rows = parse_json(&out.stdout);
    let left = &rows.as_array().unwrap()[0]["left"];
    assert!(left.is_null(), "docs objects remained: {left}");
    assert_eq!(cell(&rows, 1, "name"), "other");
    assert_eq!(cell(&rows, 2, "n"), "0");
    let _ = std::fs::remove_file(path);
}

#[test]
fn tc_330_select_and_insert_report_the_old_schema_and_keep_rows() {
    let path = fresh("read");
    assert_upgrade_keeps_rows(&path, "SELECT text FROM docs;");
    assert_upgrade_keeps_rows(&path, "SELECT chunk FROM docs_chunks;");
    assert_upgrade_keeps_rows(&path, "INSERT INTO docs(text) VALUES ('no');");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn tc_330_drop_table_removes_the_legacy_table() {
    let path = fresh("drop-docs");
    assert_drop_then_create(&path, "DROP TABLE docs");
}

#[test]
fn tc_330_drop_companion_removes_the_legacy_table() {
    let path = fresh("drop-chunks");
    assert_drop_then_create(&path, "DROP TABLE docs_chunks");
}
