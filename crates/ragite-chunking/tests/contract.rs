//! Contract tests for the chunking crate. Cases are numbered in TESTSPEC.md.

use ragite_chunking::{Chunk, ChunkContext, Chunker};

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
