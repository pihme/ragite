//! Host-created context that holds the Format registry (REQ-127, REQ-140).
//!
//! The registry lives in this object, never in the database. Built-in cutters
//! are registered on creation; a host may register a custom [`Chunker`] for a
//! new MIME type. Format matching ignores ASCII letter case and rejects
//! parameters (REQ-72). [`Context::prepare`] cuts a Document and centrally
//! prepends the item title as the outermost heading-path entry (REQ-133,
//! REQ-140).

use std::collections::HashMap;

use ragite_chunking::{
    Chunk, ChunkContext, Chunker, DoclingChunker, HtmlChunker, MarkdownChunker, PlainChunker,
};

use crate::error::Error;

/// The host-created `ragite` context: a format registry plus the Document
/// preparation path (REQ-127, REQ-140).
///
/// Built-in cutters for `text/plain`, `text/markdown`, `text/html` and
/// `application/vnd.docling.document+json` are registered when the context is
/// created. A host can register a custom chunker for a new MIME type.
pub struct Context {
    chunkers: HashMap<String, Box<dyn Chunker>>,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    /// Create a context with the four built-in cutters registered (REQ-127).
    pub fn new() -> Self {
        let mut chunkers: HashMap<String, Box<dyn Chunker>> = HashMap::new();
        chunkers.insert("text/plain".to_string(), Box::new(PlainChunker));
        chunkers.insert("text/markdown".to_string(), Box::new(MarkdownChunker));
        chunkers.insert("text/html".to_string(), Box::new(HtmlChunker));
        chunkers.insert(
            "application/vnd.docling.document+json".to_string(),
            Box::new(DoclingChunker),
        );
        Self { chunkers }
    }

    /// Register a chunker for a Format. Matching ignores ASCII letter case and
    /// stores the canonical lowercase type (REQ-72). A parameter or an empty
    /// type fails with [`Error::UnsupportedFormat`]. Registering an existing
    /// Format replaces its chunker.
    pub fn register_chunker<C>(&mut self, format: &str, chunker: C) -> Result<(), Error>
    where
        C: Chunker + 'static,
    {
        let canonical = canonical_format(format)?;
        self.chunkers.insert(canonical, Box::new(chunker));
        Ok(())
    }

    /// Whether a chunker is registered for `format`. Matching follows REQ-72.
    pub fn has_format(&self, format: &str) -> bool {
        canonical_format(format).is_ok_and(|key| self.chunkers.contains_key(&key))
    }

    /// Prepare a Document's content into Chunks with its registered chunker.
    ///
    /// The chunker receives the canonical lowercase Format and returns heading
    /// paths without the item title. This method centrally prepends the item
    /// title as the outermost heading-path entry; without a title no entry is
    /// added (REQ-133, REQ-140). The Chunk text, offsets and metadata are kept
    /// as cut by the chunker. An unregistered Format, or one with parameters,
    /// fails with [`Error::UnsupportedFormat`]. A chunker failure fails with
    /// [`Error::Chunking`].
    ///
    /// A DoclingDocument's schema version and its warnings are recorded by
    /// [`crate::read_docling`]; an unknown version is a warning there and does
    /// not fail preparation (REQ-134).
    pub fn prepare(&self, context: &ChunkContext) -> Result<Vec<Chunk>, Error> {
        let canonical = canonical_format(&context.format)?;
        let Some(chunker) = self.chunkers.get(&canonical) else {
            return Err(Error::UnsupportedFormat(context.format.clone()));
        };
        let cut_context = ChunkContext {
            title: context.title.clone(),
            source: context.source.clone(),
            format: canonical,
            text: context.text.clone(),
        };
        let mut chunks = chunker.chunk(&cut_context).map_err(Error::Chunking)?;
        prepend_title(&mut chunks, context.title.as_deref());
        Ok(chunks)
    }
}

/// Check a Format for REQ-72 and return its canonical lowercase spelling.
fn canonical_format(format: &str) -> Result<String, Error> {
    if format.is_empty()
        || format.contains(';')
        || format
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(Error::UnsupportedFormat(format.to_string()));
    }
    Ok(format.to_ascii_lowercase())
}

fn prepend_title(chunks: &mut [Chunk], title: Option<&str>) {
    let Some(title) = title.filter(|title| !title.is_empty()) else {
        return;
    };
    for chunk in chunks {
        chunk.heading_path.insert(0, title.to_string());
    }
}
