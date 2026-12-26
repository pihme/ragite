//! The extension on the shared engine: ordinary tables plus `<name>_meta`,
//! model descriptors, built-in-only formats/chunkers/models and title context.
//! Cases are numbered in TESTSPEC.md.

mod common;

use std::path::PathBuf;

use common::{cell, err, ok};

fn catalog_id() -> String {
    let rows = ok("SELECT technical_id FROM ragite_default_model();");
    cell(&rows, 0, "technical_id")
}

#[test]
fn tc_324_meta_descriptor_lives_with_the_ordinary_tables() {
    let rows = ok(
        "CREATE VIRTUAL TABLE docs USING ragite;
         SELECT (SELECT technical_id FROM ragite_default_model()) AS catalog,
                ragite_table_model('docs') AS stored,
                (SELECT model_id FROM docs_meta) AS meta_id,
                (SELECT dimension FROM docs_meta) AS dimension,
                (SELECT cosine_cutoff FROM docs_meta) AS cutoff;
         SELECT group_concat(name, ',') AS cols FROM pragma_table_info('docs_documents');
         SELECT group_concat(name, ',') AS cols FROM pragma_table_info('docs_chunk_rows');
         DROP TABLE docs;
         SELECT count(*) AS left_behind FROM sqlite_master
         WHERE name IN ('docs_documents', 'docs_chunk_rows', 'docs_meta', 'docs_vec', 'docs_fts');",
    );
    assert_eq!(cell(&rows, 0, "catalog"), cell(&rows, 0, "stored"));
    assert_eq!(cell(&rows, 0, "catalog"), cell(&rows, 0, "meta_id"));
    assert_eq!(
        cell(&rows, 0, "dimension"),
        "256",
        "the selected potion-multilingual-128M model has 256 values"
    );
    // SQLite's REAL rendering of the stored 1.0 is "1" or "1.0" depending
    // on the connection, so the recorded cutoff is compared numerically.
    assert_eq!(
        cell(&rows, 0, "cutoff").parse::<f64>().ok(),
        Some(1.0),
        "stored cosine cutoff"
    );
    for column in ["doc_id", "source", "text", "format", "hash"] {
        assert!(
            cell(&rows, 1, "cols").split(',').any(|name| name == column),
            "documents: {}",
            cell(&rows, 1, "cols")
        );
    }
    for column in [
        "chunk_id",
        "doc_id",
        "start",
        "end",
        "heading_path",
        "text",
        "meta_json",
    ] {
        assert!(
            cell(&rows, 2, "cols").split(',').any(|name| name == column),
            "chunks: {}",
            cell(&rows, 2, "cols")
        );
    }
    assert_eq!(cell(&rows, 3, "left_behind"), "0");

    let message = err("CREATE VIRTUAL TABLE docs USING ragite;
         UPDATE docs_meta SET dimension = 1;");
    assert!(message.contains("immutable"), "{message}");
    let message = err("CREATE VIRTUAL TABLE docs USING ragite;
         DELETE FROM docs_meta;");
    assert!(message.contains("immutable"), "{message}");

    let rows = ok("CREATE VIRTUAL TABLE temp.scratch USING ragite;
         SELECT count(*) AS n FROM temp.sqlite_master WHERE name = 'scratch_meta';");
    assert_eq!(cell(&rows, 0, "n"), "1");
}

#[test]
fn tc_315_extension_reports_builtin_models_and_the_stored_id() {
    let id = catalog_id();
    let rows = ok(&format!(
        "SELECT name, technical_id FROM ragite_list_models();
         SELECT name, technical_id FROM ragite_default_model();
         CREATE VIRTUAL TABLE implicit USING ragite;
         CREATE VIRTUAL TABLE explicit USING ragite(model='{id}');
         SELECT ragite_table_model('implicit') AS implicit,
                ragite_table_model('explicit') AS explicit;",
    ));
    assert_eq!(cell(&rows, 0, "technical_id"), id);
    assert_eq!(cell(&rows, 0, "name"), "potion-multilingual-128M");
    assert_eq!(cell(&rows, 1, "technical_id"), id);
    assert_eq!(cell(&rows, 2, "implicit"), id);
    assert_eq!(cell(&rows, 2, "explicit"), id);
}

#[test]
fn tc_323_extension_accepts_only_builtins() {
    let id = catalog_id();
    let message = err(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite(model='{id}', chunker='custom');"
    ));
    assert!(
        message.contains("argument is not accepted: chunker"),
        "{message}"
    );
    let message = err(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite(model='{id}', embedding='x');"
    ));
    assert!(
        message.contains("argument is not accepted: embedding"),
        "{message}"
    );
    let message = err("CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text, format) VALUES ('x', 'application/x-custom');");
    assert!(
        message.contains("format is not accepted: application/x-custom"),
        "{message}"
    );
    // There is no SQL surface that accepts pre-cut chunks or caller vectors.
    let message = err("CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs_chunks(chunk, start, \"end\") VALUES ('x', 0, 1);");
    assert!(!message.is_empty(), "{message}");
    let message = err("SELECT ragite_embed_model('unknown@rev', 'hello', 'passage');");
    assert!(message.contains("model cannot be loaded"), "{message}");
}

#[test]
fn tc_318_heading_path_is_indexed_and_the_chunk_text_is_not_changed() {
    let rows = ok(
        "CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text, format) VALUES ('# Zebra' || char(10) || char(10) || 'apple body', 'text/markdown');
         SELECT 'title' AS query, chunk, heading_path FROM docs_chunks WHERE docs_chunks MATCH 'zebra';
         SELECT 'body' AS query, chunk, heading_path FROM docs_chunks WHERE docs_chunks MATCH 'apple';",
    );
    let matching = |query: &str| -> Vec<(String, String)> {
        rows.as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, row)| row["query"] == query)
            .map(|(index, _)| {
                (
                    cell(&rows, index, "chunk"),
                    cell(&rows, index, "heading_path"),
                )
            })
            .collect()
    };
    // A title-only word finds the body Chunk under the heading. The heading's
    // own Chunk still matches through its own text. The body text and offsets
    // stay unchanged; the heading path carries the title.
    let title = matching("title");
    assert!(
        title.contains(&("apple body".to_string(), "[\"Zebra\"]".to_string())),
        "{title:?}"
    );
    assert!(
        title.contains(&("# Zebra".to_string(), "[]".to_string())),
        "{title:?}"
    );
    assert_eq!(
        matching("body"),
        vec![("apple body".to_string(), "[\"Zebra\"]".to_string())]
    );

    let id = catalog_id();
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text, format) VALUES ('# Zebra' || char(10) || char(10) || 'apple body', 'text/markdown');
         SELECT hex(ragite_embed('docs', 'apple body', 'passage')) AS table_text,
                hex(ragite_embed_model('{id}', 'apple body', 'passage')) AS model_text,
                hex((SELECT embedding FROM docs_vec LIMIT 1)) AS stored,
                count(*) AS n FROM docs_chunk_rows;",
    ));
    assert_eq!(cell(&rows, 0, "table_text"), cell(&rows, 0, "model_text"));
    assert_ne!(cell(&rows, 0, "table_text"), cell(&rows, 0, "stored"));
    assert_eq!(cell(&rows, 0, "n"), "2", "heading and body Chunks");
}

#[test]
fn tc_310_workspace_has_the_shared_engine_crates() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--manifest-path",
        ])
        .arg(root.join("Cargo.toml"))
        .output()
        .expect("cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata --offline failed; run `cargo fetch --locked` first\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = meta["packages"].as_array().unwrap();
    let by_name = |name: &str| {
        packages
            .iter()
            .find(|package| package["name"] == name)
            .unwrap_or_else(|| panic!("missing package {name}"))
    };
    for name in [
        "ragite",
        "ragite-chunking",
        "ragite-embedding",
        "ragite-models",
        "ragite-sqlite",
    ] {
        by_name(name);
    }
    let deps: Vec<String> = by_name("ragite-sqlite")["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|dep| dep["name"].as_str().unwrap().to_string())
        .collect();
    for name in [
        "ragite",
        "ragite-chunking",
        "ragite-embedding",
        "ragite-models",
    ] {
        assert!(deps.iter().any(|dep| dep == name), "{deps:?}");
    }
    assert!(!deps.iter().any(|dep| dep == "ragite-core"), "{deps:?}");
}
