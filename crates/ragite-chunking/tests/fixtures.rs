//! Fixtures from `docling-serve` v1.43.0. Cases are numbered in TESTSPEC.md.
//!
//! The files under `tests/fixtures/docling-v1.43.0/` are real v1.43.0 output;
//! see that directory's README for provenance.

use ragite_chunking::{Chunk, DoclingDocument, chunk_docling, read_docling};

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

fn read(text: &str) -> DoclingDocument {
    read_docling(text).unwrap_or_else(|err| panic!("read failed: {err}"))
}

fn meta(chunk: &Chunk) -> (Option<i64>, Option<String>, String) {
    let value: serde_json::Value =
        serde_json::from_str(chunk.meta_json.as_deref().expect("meta_json")).expect("meta JSON");
    let page = value["page"].as_i64();
    let section = value["section"].as_str().map(str::to_string);
    let element = value["element"]
        .as_str()
        .expect("element is a string")
        .to_string();
    (page, section, element)
}

fn shown(chunks: &[Chunk]) -> Vec<(&str, Vec<&str>)> {
    chunks
        .iter()
        .map(|chunk| {
            (
                chunk.text.as_str(),
                chunk.heading_path.iter().map(String::as_str).collect(),
            )
        })
        .collect()
}

#[test]
fn tc_308_text_pdf_has_pages_heading_paths_and_element_refs() {
    let document = read(TEXT_PDF);
    assert_eq!(document.version.as_deref(), Some("1.13.0"));
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);

    let chunks = document.chunks;
    assert_eq!(
        shown(&chunks),
        vec![
            ("Field Survey Report", vec![]),
            ("Overview", vec![]),
            (
                "The survey team inspected twelve sites along the northern ridge. Each site was \
                 photographed and catalogued for the winter archive. The work took three days and \
                 covered both banks of the river.",
                vec!["Overview"],
            ),
            ("Findings", vec![]),
            (
                "Soil moisture was lower than expected at six of the twelve sites. The remaining \
                 sites showed normal readings and healthy ground cover. Two markers were missing \
                 and were replaced during the visit.",
                vec!["Findings"],
            ),
            ("Recommendations", vec![]),
            (
                "Repeat the measurements in spring and compare them with the record.",
                vec!["Recommendations"],
            ),
            (
                "File the completed tables with the regional office before May.",
                vec!["Recommendations"],
            ),
            (
                "Send a copy of the site photographs to the mapping group.",
                vec!["Recommendations"],
            ),
        ]
    );

    let expected = [
        (Some(1), None, "#/texts/0"),
        (Some(1), None, "#/texts/1"),
        (Some(1), Some("Overview"), "#/texts/2"),
        (Some(1), None, "#/texts/3"),
        (Some(1), Some("Findings"), "#/texts/4"),
        (Some(2), None, "#/texts/5"),
        (Some(2), Some("Recommendations"), "#/texts/6"),
        (Some(2), Some("Recommendations"), "#/texts/7"),
        (Some(2), Some("Recommendations"), "#/texts/8"),
    ];
    for (chunk, (page, section, element)) in chunks.iter().zip(expected) {
        assert_eq!(
            meta(chunk),
            (page, section.map(str::to_string), element.to_string()),
            "{}",
            chunk.text
        );
    }
}

#[test]
fn tc_308_scanned_pdf_has_ocr_text_on_its_page() {
    let document = read(SCANNED_PDF);
    assert_eq!(document.version.as_deref(), Some("1.13.0"));
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);
    assert_eq!(document.chunks.len(), 1);
    let chunk = &document.chunks[0];
    assert_eq!(
        chunk.text,
        "SCANNED FIELD MEMO Water levels at the eastern station rose after the rain. Check the \
         gauge again on Monday morning."
    );
    assert_eq!((chunk.start, chunk.end), (0, 116));
    assert!(chunk.heading_path.is_empty());
    assert_eq!(
        meta(chunk),
        (Some(1), None, "#/texts/0".to_string()),
        "OCR keeps the page, the null section and the element ref"
    );
}

#[test]
fn tc_308_docx_has_nested_heading_paths_and_a_table() {
    let document = read(DOCX);
    assert_eq!(document.version.as_deref(), Some("1.13.0"));
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);

    let chunks = document.chunks;
    assert_eq!(
        shown(&chunks),
        vec![
            ("Field Operations Handbook", vec![]),
            ("Overview", vec!["Field Operations Handbook"]),
            (
                "This handbook describes the quarterly inspection procedure for regional stations.",
                vec!["Field Operations Handbook", "Overview"],
            ),
            ("Equipment", vec!["Field Operations Handbook", "Overview"]),
            (
                "Bring a calibrated gauge, a field notebook, and a camera.",
                vec!["Field Operations Handbook", "Overview", "Equipment"],
            ),
            ("Measurements", vec!["Field Operations Handbook"]),
            (
                "Record each reading in the log before leaving the station.",
                vec!["Field Operations Handbook", "Measurements"],
            ),
            (
                "Instrument\tUnit\nRain gauge\tmillimetres\nThermometer\tdegrees Celsius",
                vec!["Field Operations Handbook", "Measurements"],
            ),
            (
                "Report all anomalies to the regional office.",
                vec!["Field Operations Handbook", "Measurements"],
            ),
        ]
    );

    let table = &chunks[7];
    assert_eq!(
        meta(table),
        (
            None,
            Some("Measurements".to_string()),
            "#/tables/0".to_string()
        ),
        "the table keeps its element ref and has no page"
    );
    assert_eq!(
        (table.start, table.end),
        (0, table.text.chars().count()),
        "the table string is one item"
    );

    let expected = [
        (None, None, "#/texts/0"),
        (None, Some("Field Operations Handbook"), "#/texts/1"),
        (None, Some("Overview"), "#/texts/2"),
        (None, Some("Overview"), "#/texts/3"),
        (None, Some("Equipment"), "#/texts/4"),
        (None, Some("Field Operations Handbook"), "#/texts/5"),
        (None, Some("Measurements"), "#/texts/6"),
        (None, Some("Measurements"), "#/tables/0"),
        (None, Some("Measurements"), "#/texts/7"),
    ];
    for (chunk, (page, section, element)) in chunks.iter().zip(expected) {
        assert_eq!(
            meta(chunk),
            (page, section.map(str::to_string), element.to_string()),
            "{}",
            chunk.text
        );
    }
}

#[test]
fn tc_319_docling_version_is_recorded_and_unknown_versions_only_warn() {
    let known = read(TEXT_PDF);
    assert_eq!(known.version.as_deref(), Some("1.13.0"));
    assert!(known.warnings.is_empty());

    // A projected older schema is recorded as it is stored and is known.
    let older = TEXT_PDF.replacen("\"version\": \"1.13.0\"", "\"version\": \"1.10.0\"", 1);
    let older = read(&older);
    assert_eq!(older.version.as_deref(), Some("1.10.0"));
    assert!(older.warnings.is_empty());
    assert_eq!(older.chunks.len(), known.chunks.len());

    // A newer minor, a newer major and a non-version string warn and still
    // produce the same Chunks.
    for version in ["1.14.0", "2.0.0", "9.9.9", "v1.13.0"] {
        let text = TEXT_PDF.replacen(
            "\"version\": \"1.13.0\"",
            &format!("\"version\": \"{version}\""),
            1,
        );
        let document = read(&text);
        assert_eq!(document.version.as_deref(), Some(version));
        assert_eq!(document.chunks.len(), known.chunks.len(), "{version}");
        assert_eq!(
            document.warnings.len(),
            1,
            "{version}: {:?}",
            document.warnings
        );
        let warning = &document.warnings[0];
        assert!(warning.contains(version), "{warning}");
        assert!(warning.contains("1.13.0"), "{warning}");
        assert!(!warning.contains("The survey team"), "{warning}");
    }

    // The wrapper that returns only the Chunks also keeps working and does not
    // turn the warning into a failure.
    let unknown = TEXT_PDF.replacen("\"version\": \"1.13.0\"", "\"version\": \"9.9.9\"", 1);
    assert_eq!(chunk_docling(&unknown).unwrap().len(), known.chunks.len());

    // A missing version is not an unknown version.
    let missing = "{\"schema_name\":\"DoclingDocument\"}";
    let document = read(missing);
    assert_eq!(document.version, None);
    assert!(document.warnings.is_empty());
    assert!(document.chunks.is_empty());
}
