//! DoclingDocument writes. Cases are numbered in TESTSPEC.md.

mod common;

use common::{cell, err, ok};
use serde_json::{Value, json};

/// Real `docling-serve` v1.43.0 output; see the fixture README.
const TEXT_PDF: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/docling-v1.43.0/text-pdf.docling.json"
));
const SCANNED_PDF: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/docling-v1.43.0/scanned-pdf.docling.json"
));
const DOCX: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/docling-v1.43.0/docx-headings-table.docling.json"
));

fn insert(text: &str, source: &str) -> String {
    let text = text.replace('\'', "''");
    format!(
        "INSERT INTO docs(text, source, format) VALUES ('{text}', '{source}', 'application/vnd.docling.document+json');\n"
    )
}

fn rows_for<'a>(rows: &'a Value, source: &str) -> Vec<&'a Value> {
    rows.as_array()
        .unwrap()
        .iter()
        .filter(|row| row["source"] == source)
        .collect()
}

#[test]
fn tc_151_to_154_bad_docling_names_the_check() {
    let cases = [
        ("not json", "the text is not JSON", "not json"),
        ("[]", "the JSON value is not an object", "[]"),
        (
            "\"DoclingDocument\"",
            "the JSON value is not an object",
            "DoclingDocument",
        ),
        ("{}", "schema_name is missing", "{}"),
        (
            "{\"schema_name\":\"Other\"}",
            "schema_name is not DoclingDocument: Other",
            "{\"schema_name\":\"Other\"}",
        ),
    ];
    for (text, must, absent) in cases {
        let message = err(&format!(
            "CREATE VIRTUAL TABLE docs USING ragite;\n{}",
            insert(text, "bad")
        ));
        assert!(message.contains(must), "{text} -> {message}");
        assert!(!message.contains(absent), "{text} -> {message}");
    }
}

#[test]
fn tc_151_bad_docling_leaves_no_row() {
    let out = common::sql(
        ".bail off
         CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text) VALUES ('hello');
         INSERT INTO docs(text, format) VALUES ('not json', 'application/vnd.docling.document+json');
         INSERT INTO docs(text, format) VALUES ('[]', 'application/vnd.docling.document+json');
         INSERT INTO docs(text, format) VALUES ('\"DoclingDocument\"', 'application/vnd.docling.document+json');
         INSERT INTO docs(text, format) VALUES ('{}', 'application/vnd.docling.document+json');
         INSERT INTO docs(text, format) VALUES ('{\"schema_name\":\"Other\"}', 'application/vnd.docling.document+json');
         UPDATE docs SET text = 'not json', format = 'application/vnd.docling.document+json' WHERE doc_id = 1;
         SELECT text, format FROM docs;
         SELECT count(*) AS n FROM docs;
         SELECT count(*) AS chunks FROM docs_chunk_rows;
         SELECT count(*) AS vecs FROM docs_vec;
         SELECT count(*) AS fts FROM docs_fts;",
    );
    assert!(!out.status, "{}", out.stderr);
    assert!(
        out.stderr.contains("the text is not JSON"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("the JSON value is not an object"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("schema_name is missing"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("schema_name is not DoclingDocument: Other"),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("not json"), "{}", out.stderr);
    let rows = common::parse_json(&out.stdout);
    assert_eq!(cell(&rows, 0, "text"), "hello");
    assert_eq!(cell(&rows, 0, "format"), "text/plain");
    assert_eq!(cell(&rows, 1, "n"), "1");
    assert_eq!(cell(&rows, 2, "chunks"), "1");
    assert_eq!(cell(&rows, 3, "vecs"), "1");
    assert_eq!(cell(&rows, 4, "fts"), "1");
}

#[test]
fn tc_77_tc_96_tc_155_tc_156_empty_docling_is_stored() {
    let bare = r#"{"schema_name":"DoclingDocument"}"#;
    let extra = r#"{"schema_name":"DoclingDocument","version":"9.9.9","extra":true}"#;
    let empty_items = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {"self_ref": "#/texts/0", "label": "text", "text": ""},
            {"self_ref": "#/texts/1", "label": "text", "text": ""}
        ],
        "body": {"children": [{"$ref": "#/texts/0"}]},
        "furniture": {"children": [{"$ref": "#/texts/1"}]}
    })
    .to_string();
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;\n{}{}{}
         SELECT text, source FROM docs ORDER BY doc_id;
         SELECT count(*) AS chunks FROM docs_chunk_rows;
         SELECT count(*) AS vecs FROM docs_vec;
         SELECT count(*) AS fts FROM docs_fts;",
        insert(bare, "bare"),
        insert(extra, "extra"),
        insert(&empty_items, "empty-items"),
    ));
    assert_eq!(cell(&rows, 0, "text"), bare);
    assert_eq!(cell(&rows, 0, "source"), "bare");
    assert_eq!(cell(&rows, 1, "text"), extra);
    assert_eq!(cell(&rows, 1, "source"), "extra");
    assert_eq!(cell(&rows, 2, "text"), empty_items);
    assert_eq!(cell(&rows, 2, "source"), "empty-items");
    assert_eq!(cell(&rows, 3, "chunks"), "0");
    assert_eq!(cell(&rows, 4, "vecs"), "0");
    assert_eq!(cell(&rows, 5, "fts"), "0");
}

#[test]
fn tc_47_tc_132_tc_150_tc_307_stored_chunks_follow_the_walk() {
    let blanks = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {"self_ref": "#/texts/0", "label": "text", "text": ""},
            {"self_ref": "#/texts/1", "label": "text", "text": "Hello", "orig": "ORIG"},
            {"self_ref": "#/texts/2", "label": "text", "text": " "}
        ],
        "body": {"children": [
            {"$ref": "#/texts/0"},
            {"$ref": "#/texts/1"},
            {"$ref": "#/texts/2"}
        ]}
    });
    let meta = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {
                "self_ref": "#/texts/0",
                "label": "title",
                "text": "  A # ",
                "prov": [{"page_no": 1}],
                "children": [{"$ref": "#/texts/1"}]
            },
            {
                "self_ref": "#/texts/1",
                "label": "section_header",
                "text": "Details",
                "children": [{"$ref": "#/texts/2"}]
            },
            {
                "self_ref": "#/texts/2",
                "label": "text",
                "text": "a😀b",
                "prov": [{"page_no": 3}, {"page_no": 9}]
            },
            {
                "self_ref": "#/texts/3",
                "label": "page_header",
                "text": "Head",
                "prov": [{"page_no": 4}]
            }
        ],
        "body": {"children": [{"$ref": "#/texts/0"}]},
        "furniture": {"children": [{"$ref": "#/texts/3"}]}
    });
    let table = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {"self_ref": "#/texts/0", "label": "caption", "text": "Caption"},
            {"self_ref": "#/texts/1", "label": "caption", "text": "NotInTree"}
        ],
        "tables": [{
            "self_ref": "#/tables/0",
            "prov": [{"page_no": 2}],
            "captions": [{"$ref": "#/texts/0"}, {"$ref": "#/texts/1"}],
            "children": [{"$ref": "#/texts/0"}],
            "data": {
                "num_rows": 2,
                "num_cols": 2,
                "table_cells": [
                    {"text": "D", "start_row_offset_idx": 1, "start_col_offset_idx": 1},
                    {"text": "A", "start_row_offset_idx": 0, "start_col_offset_idx": 0},
                    {"text": "", "start_row_offset_idx": 0, "start_col_offset_idx": 1},
                    {"text": "C", "start_row_offset_idx": 1, "start_col_offset_idx": 0}
                ]
            }
        }],
        "body": {"children": [{"$ref": "#/tables/0"}]}
    });
    let pairs = json!({
        "schema_name": "DoclingDocument",
        "key_value_items": [{
            "self_ref": "#/key_value_items/0",
            "graph": {
                "cells": [
                    {"cell_id": 0, "label": "key", "text": "role"},
                    {"cell_id": 1, "label": "value", "text": "admin"},
                    {"cell_id": 2, "label": "key", "text": "name"},
                    {"cell_id": 3, "label": "value", "text": "ada"}
                ],
                "links": [
                    {"label": "to_value", "source_cell_id": 2, "target_cell_id": 3},
                    {"label": "to_value", "source_cell_id": 0, "target_cell_id": 1}
                ]
            }
        }],
        "body": {"children": [{"$ref": "#/key_value_items/0"}]}
    });
    let picture = json!({
        "schema_name": "DoclingDocument",
        "texts": [{"self_ref": "#/texts/0", "label": "caption", "text": "Caption"}],
        "pictures": [{
            "self_ref": "#/pictures/0",
            "image": {"uri": "file:///sentinel.png"},
            "children": [{"$ref": "#/texts/0"}]
        }],
        "body": {"children": [{"$ref": "#/pictures/0"}]}
    });
    let order = json!({
        "schema_name": "DoclingDocument",
        "groups": [{
            "self_ref": "#/groups/0",
            "name": "NotAHeading",
            "children": [
                {"$ref": "#/texts/2"},
                {"$ref": "#/texts/3"},
                {"$ref": "#/texts/2"}
            ]
        }],
        "texts": [
            {"self_ref": "#/texts/0", "label": "text", "text": "parent", "children": [{"$ref": "#/texts/1"}]},
            {"self_ref": "#/texts/1", "label": "text", "text": "child"},
            {"self_ref": "#/texts/2", "label": "text", "text": "a"},
            {"self_ref": "#/texts/3", "label": "text", "text": "b"},
            {"self_ref": "#/texts/4", "label": "text", "text": "foot"},
            {"self_ref": "#/texts/5", "label": "text", "text": "orphan"}
        ],
        "body": {"children": [
            {"$ref": "#/texts/0"},
            {"$ref": "#/groups/0"},
            {"$ref": "#/texts/0"}
        ]},
        "furniture": {"children": [{"$ref": "#/texts/4"}]}
    });
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;\n{}{}{}{}{}{}
         SELECT d.source AS source, d.text AS doc, c.chunk AS chunk, c.start AS start, c.\"end\" AS end_at, c.heading_path AS heading_path, c.meta_json AS meta_json
         FROM docs_chunks c JOIN docs d ON d.doc_id = c.doc_id
         ORDER BY d.doc_id, c.rowid;",
        insert(&blanks.to_string(), "blanks"),
        insert(&meta.to_string(), "meta"),
        insert(&table.to_string(), "table"),
        insert(&pairs.to_string(), "pairs"),
        insert(&picture.to_string(), "picture"),
        insert(&order.to_string(), "order"),
    ));

    let blanks_rows = rows_for(&rows, "blanks");
    assert_eq!(blanks_rows.len(), 2);
    assert_eq!(blanks_rows[0]["chunk"], "Hello");
    assert_eq!(blanks_rows[1]["chunk"], " ");
    assert_eq!(blanks_rows[0]["doc"], blanks.to_string());

    let meta_rows = rows_for(&rows, "meta");
    assert_eq!(meta_rows[0]["chunk"], "  A # ");
    assert_eq!(meta_rows[0]["heading_path"], "[]");
    assert_eq!(
        meta_rows[0]["meta_json"],
        r##"{"page":1,"section":null,"element":"#/texts/0"}"##
    );
    assert_eq!(meta_rows[1]["chunk"], "Details");
    assert_eq!(meta_rows[1]["heading_path"], r#"["  A # "]"#);
    assert_eq!(
        meta_rows[1]["meta_json"],
        r##"{"page":null,"section":"  A # ","element":"#/texts/1"}"##
    );
    assert_eq!(meta_rows[2]["chunk"], "a😀b");
    assert_eq!(meta_rows[2]["start"], 0);
    assert_eq!(meta_rows[2]["end_at"], 3);
    assert_eq!(meta_rows[2]["heading_path"], r#"["  A # ","Details"]"#);
    assert_eq!(
        meta_rows[2]["meta_json"],
        r##"{"page":3,"section":"Details","element":"#/texts/2"}"##
    );
    assert_eq!(meta_rows[3]["chunk"], "Head");
    assert_eq!(meta_rows[3]["heading_path"], "[]");
    assert_eq!(
        meta_rows[3]["meta_json"],
        r##"{"page":4,"section":null,"element":"#/texts/3"}"##
    );

    let table_rows = rows_for(&rows, "table");
    assert_eq!(table_rows.len(), 2);
    assert_eq!(table_rows[0]["chunk"], "A\t\nC\tD");
    assert_eq!(table_rows[0]["start"], 0);
    assert_eq!(table_rows[0]["end_at"], 6);
    assert_eq!(
        table_rows[0]["meta_json"],
        r##"{"page":2,"section":null,"element":"#/tables/0"}"##
    );
    assert_eq!(table_rows[1]["chunk"], "Caption");

    let pair_rows = rows_for(&rows, "pairs");
    assert_eq!(pair_rows.len(), 1);
    assert_eq!(pair_rows[0]["chunk"], "name\tada\nrole\tadmin");
    assert_eq!(pair_rows[0]["start"], 0);
    assert_eq!(pair_rows[0]["end_at"], 19);
    assert_eq!(
        pair_rows[0]["meta_json"],
        r##"{"page":null,"section":null,"element":"#/key_value_items/0"}"##
    );

    let picture_rows = rows_for(&rows, "picture");
    assert_eq!(picture_rows.len(), 1);
    assert_eq!(picture_rows[0]["chunk"], "Caption");
    assert_ne!(picture_rows[0]["chunk"], "file:///sentinel.png");

    let order_rows = rows_for(&rows, "order");
    let order_text: Vec<&str> = order_rows
        .iter()
        .map(|row| row["chunk"].as_str().unwrap())
        .collect();
    assert_eq!(order_text, vec!["parent", "child", "a", "b", "foot"]);
    assert_eq!(order_rows[2]["heading_path"], "[]");
    assert_eq!(
        order_rows[4]["meta_json"],
        r##"{"page":null,"section":null,"element":"#/texts/4"}"##
    );
}

#[test]
fn tc_183_element_ref_is_not_an_fts_hit() {
    let doc = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {
                "self_ref": "#/texts/0",
                "label": "title",
                "text": "Onlyheading",
                "children": [{"$ref": "#/texts/1"}]
            },
            {"self_ref": "#/texts/1", "label": "text", "text": "Hello"}
        ],
        "body": {"children": [{"$ref": "#/texts/0"}]}
    });
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;\n{}
         SELECT c.text AS text FROM docs_chunk_rows c
         WHERE c.chunk_id IN (SELECT rowid FROM docs_fts WHERE docs_fts MATCH 'Onlyheading');
         SELECT count(*) AS n FROM docs_fts WHERE docs_fts MATCH 'texts';
         SELECT count(*) AS n FROM docs_fts WHERE docs_fts MATCH 'Hello';",
        insert(&doc.to_string(), "s")
    ));
    let hits: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row.get("text").is_some())
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    // The heading path is part of the full-text index (REQ-133), so the body
    // Chunk under the title also matches. The element reference does not.
    assert_eq!(hits, vec!["Onlyheading", "Hello"]);
    let counts: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row.get("n").is_some())
        .map(|row| row["n"].to_string())
        .collect();
    assert_eq!(counts, vec!["0".to_string(), "1".to_string()]);
}

#[test]
fn tc_241_sibling_section_header_is_stored_on_the_following_chunk() {
    let doc = json!({
        "schema_name": "DoclingDocument",
        "texts": [
            {"self_ref": "#/texts/0", "label": "section_header", "text": "ABSTRACT", "level": 1, "children": []},
            {"self_ref": "#/texts/1", "label": "text", "text": "Summary", "children": []}
        ],
        "body": {"children": [
            {"$ref": "#/texts/0"},
            {"$ref": "#/texts/1"}
        ]}
    });
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;\n{}
         SELECT chunk, heading_path, meta_json FROM docs_chunks ORDER BY rowid;",
        insert(&doc.to_string(), "pdf")
    ));
    assert_eq!(cell(&rows, 0, "chunk"), "ABSTRACT");
    assert_eq!(cell(&rows, 0, "heading_path"), "[]");
    assert_eq!(cell(&rows, 1, "chunk"), "Summary");
    assert_eq!(cell(&rows, 1, "heading_path"), r#"["ABSTRACT"]"#);
    assert_eq!(
        cell(&rows, 1, "meta_json"),
        r##"{"page":null,"section":"ABSTRACT","element":"#/texts/1"}"##
    );
}

#[test]
fn tc_298_tc_308_v143_fixtures_store_pages_paths_and_element_refs() {
    let rows = ok(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;
         {}{}{}
         SELECT d.source AS source, c.chunk AS chunk, c.start AS start, c.\"end\" AS end_at,
                c.heading_path AS heading_path, c.meta_json AS meta_json
         FROM docs_chunks c JOIN docs d ON d.doc_id = c.doc_id
         ORDER BY d.doc_id, c.rowid;",
        insert(TEXT_PDF, "text-pdf"),
        insert(SCANNED_PDF, "scanned-pdf"),
        insert(DOCX, "docx"),
    ));

    let text = rows_for(&rows, "text-pdf");
    assert_eq!(text.len(), 9);
    assert_eq!(text[0]["chunk"], "Field Survey Report");
    assert_eq!(text[0]["heading_path"], "[]");
    assert_eq!(
        text[0]["meta_json"],
        r##"{"page":1,"section":null,"element":"#/texts/0"}"##
    );
    assert_eq!(text[1]["chunk"], "Overview");
    assert_eq!(text[1]["heading_path"], "[]");
    assert_eq!(
        text[1]["meta_json"],
        r##"{"page":1,"section":null,"element":"#/texts/1"}"##
    );
    assert_eq!(
        text[2]["heading_path"], r#"["Overview"]"#,
        "a flat level-1 PDF header fills only the Chunks below it"
    );
    assert_eq!(
        text[2]["meta_json"],
        r##"{"page":1,"section":"Overview","element":"#/texts/2"}"##
    );
    assert_eq!(text[4]["heading_path"], r#"["Findings"]"#);
    assert_eq!(
        text[5]["meta_json"],
        r##"{"page":2,"section":null,"element":"#/texts/5"}"##
    );
    assert_eq!(
        text[8]["chunk"],
        "Send a copy of the site photographs to the mapping group."
    );
    assert_eq!(text[8]["heading_path"], r#"["Recommendations"]"#);
    assert_eq!(
        text[8]["meta_json"],
        r##"{"page":2,"section":"Recommendations","element":"#/texts/8"}"##
    );

    let scanned = rows_for(&rows, "scanned-pdf");
    assert_eq!(scanned.len(), 1);
    assert_eq!(
        scanned[0]["chunk"],
        "SCANNED FIELD MEMO Water levels at the eastern station rose after the rain. Check the \
         gauge again on Monday morning."
    );
    assert_eq!(scanned[0]["start"], 0);
    assert_eq!(scanned[0]["end_at"], 116);
    assert_eq!(scanned[0]["heading_path"], "[]");
    assert_eq!(
        scanned[0]["meta_json"],
        r##"{"page":1,"section":null,"element":"#/texts/0"}"##
    );

    let docx = rows_for(&rows, "docx");
    assert_eq!(docx.len(), 9);
    assert_eq!(docx[0]["chunk"], "Field Operations Handbook");
    assert_eq!(docx[0]["heading_path"], "[]");
    assert_eq!(
        docx[0]["meta_json"],
        r##"{"page":null,"section":null,"element":"#/texts/0"}"##
    );
    assert_eq!(
        docx[4]["heading_path"],
        r#"["Field Operations Handbook","Overview","Equipment"]"#
    );
    assert_eq!(
        docx[4]["meta_json"],
        r##"{"page":null,"section":"Equipment","element":"#/texts/4"}"##
    );
    assert_eq!(
        docx[7]["chunk"],
        "Instrument\tUnit\nRain gauge\tmillimetres\nThermometer\tdegrees Celsius"
    );
    assert_eq!(docx[7]["start"], 0);
    assert_eq!(docx[7]["end_at"], 66);
    assert_eq!(
        docx[7]["heading_path"],
        r#"["Field Operations Handbook","Measurements"]"#
    );
    assert_eq!(
        docx[7]["meta_json"],
        r##"{"page":null,"section":"Measurements","element":"#/tables/0"}"##
    );
    assert_eq!(
        docx[8]["meta_json"],
        r##"{"page":null,"section":"Measurements","element":"#/texts/7"}"##
    );
}

#[test]
fn tc_308_known_v143_fixtures_do_not_warn() {
    let out = common::sql(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;
         {}
         SELECT count(*) AS n FROM docs_chunk_rows;",
        insert(SCANNED_PDF, "scanned")
    ));
    assert!(out.status, "{}", out.stderr);
    assert!(
        !out.stderr.contains("unknown Docling schema version"),
        "{}",
        out.stderr
    );
    assert_eq!(cell(&common::parse_json(&out.stdout), 0, "n"), "1");
}

#[test]
fn tc_319_unknown_docling_version_warns_and_the_statement_succeeds() {
    let unknown = SCANNED_PDF.replacen("\"version\": \"1.13.0\"", "\"version\": \"9.9.9\"", 1);
    let out = common::sql(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;
         {}
         SELECT c.chunk AS chunk, c.meta_json AS meta_json FROM docs_chunks c ORDER BY c.rowid;",
        insert(&unknown, "unknown-version")
    ));
    assert!(out.status, "{}", out.stderr);
    assert!(
        out.stderr
            .contains("warning: unknown Docling schema version 9.9.9"),
        "{}",
        out.stderr
    );
    assert_eq!(
        out.stderr
            .matches("warning: unknown Docling schema version")
            .count(),
        1,
        "one warning for one insert: {}",
        out.stderr
    );
    let rows = common::parse_json(&out.stdout);
    assert_eq!(
        cell(&rows, 0, "chunk"),
        "SCANNED FIELD MEMO Water levels at the eastern station rose after the rain. Check the \
         gauge again on Monday morning."
    );
    assert_eq!(
        cell(&rows, 0, "meta_json"),
        r##"{"page":1,"section":null,"element":"#/texts/0"}"##
    );

    // A newer schema is still accepted and stored.
    let newer = SCANNED_PDF.replacen("\"version\": \"1.13.0\"", "\"version\": \"2.0.0\"", 1);
    let out = common::sql(&format!(
        "CREATE VIRTUAL TABLE docs USING ragite;
         {}
         SELECT count(*) AS n FROM docs_chunk_rows;",
        insert(&newer, "newer")
    ));
    assert!(out.status, "{}", out.stderr);
    assert!(
        out.stderr.contains("unknown Docling schema version 2.0.0"),
        "{}",
        out.stderr
    );
    assert_eq!(cell(&common::parse_json(&out.stdout), 0, "n"), "1");
}
