//! Contract tests for the chunking crate. Cases are numbered in TESTSPEC.md.

use ragite_chunking::{
    Chunk, ChunkContext, Chunker, DoclingChunker, HtmlChunker, MarkdownChunker, PlainChunker,
    chunk_docling, chunk_html, chunk_markdown, chunk_plain,
};

struct Whole;

impl Chunker for Whole {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        Ok(vec![Chunk {
            text: context.text.clone(),
            start: 0,
            end: context.text.chars().count(),
            heading_path: Vec::new(),
            meta_json: None,
        }])
    }
}

#[test]
fn tc_325_chunk_context_carries_the_document_fields() {
    let context = ChunkContext {
        title: Some("Installation".to_string()),
        source: "manual.md".to_string(),
        format: "text/markdown".to_string(),
        text: "hello".to_string(),
    };
    assert_eq!(context.title.as_deref(), Some("Installation"));
    assert_eq!(context.source, "manual.md");
    assert_eq!(context.format, "text/markdown");
    assert_eq!(context.text, "hello");
}

#[test]
fn tc_325_chunker_returns_chunks_without_the_item_title() {
    let context = ChunkContext {
        title: Some("Installation".to_string()),
        source: String::new(),
        format: "text/markdown".to_string(),
        text: "hello".to_string(),
    };
    let chunks = Whole.chunk(&context).expect("chunk");
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].text, "hello");
    assert_eq!((chunks[0].start, chunks[0].end), (0, 5));
    assert!(
        chunks[0].heading_path.is_empty(),
        "the chunker does not prepend the item title"
    );
    assert!(chunks[0].meta_json.is_none());
}

#[test]
fn tc_295_tc_110_builtin_cutters_are_public_and_reusable() {
    let context = |format: &str, text: &str| ChunkContext {
        title: None,
        source: "source".to_string(),
        format: format.to_string(),
        text: text.to_string(),
    };

    let plain = chunk_plain("a\n\nb");
    assert_eq!(plain.len(), 2);
    assert_eq!(
        PlainChunker
            .chunk(&context("text/plain", "a\n\nb"))
            .unwrap(),
        plain
    );

    let markdown = chunk_markdown("# H\n\nBody");
    assert_eq!(markdown.len(), 2);
    assert_eq!(
        MarkdownChunker
            .chunk(&context("text/markdown", "# H\n\nBody"))
            .unwrap(),
        markdown
    );

    let html = chunk_html("<h1>H</h1><p>Body</p>");
    assert_eq!(html.len(), 2);
    assert_eq!(
        HtmlChunker
            .chunk(&context("text/html", "<h1>H</h1><p>Body</p>"))
            .unwrap(),
        html
    );

    let doc = r##"{"schema_name":"DoclingDocument","texts":[{"self_ref":"#/texts/0","label":"text","text":"Body"}],"body":{"children":[{"$ref":"#/texts/0"}]}}"##;
    let docling = chunk_docling(doc).unwrap();
    assert_eq!(docling.len(), 1);
    assert_eq!(
        DoclingChunker
            .chunk(&context("application/vnd.docling.document+json", doc))
            .unwrap(),
        docling
    );
    assert!(chunk_docling("not json").is_err());

    // A host can wrap a built-in cutter in its own chunker.
    struct Wrapper;
    impl Chunker for Wrapper {
        fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
            let mut chunks = MarkdownChunker.chunk(context)?;
            for chunk in &mut chunks {
                chunk.heading_path.insert(0, "Wrapped".to_string());
            }
            Ok(chunks)
        }
    }
    let wrapped = Wrapper.chunk(&context("text/markdown", "# H")).unwrap();
    assert_eq!(wrapped[0].heading_path, vec!["Wrapped".to_string()]);
}

#[test]
fn tc_133_embedding_text_lists_the_heading_path_then_the_chunk_text() {
    let chunk = Chunk {
        text: "body".to_string(),
        start: 0,
        end: 4,
        heading_path: vec!["Item".to_string(), "Section".to_string()],
        meta_json: Some(r#"{"page":1}"#.to_string()),
    };
    assert_eq!(chunk.embedding_text(), "Item\nSection\nbody");

    let plain = Chunk {
        text: "body".to_string(),
        start: 0,
        end: 4,
        heading_path: Vec::new(),
        meta_json: None,
    };
    assert_eq!(plain.embedding_text(), "body");
}
