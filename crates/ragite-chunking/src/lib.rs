//! Chunk types, the chunker contract and built-in cutters for RAGite.
//!
//! A Chunker cuts a Document's text into Chunks for a Format. The format
//! registry lives in a host-created `ragite` context object, not in the
//! database (REQ-127, REQ-140). A chunker returns heading paths without the
//! item title: the engine prepends the item title as the outermost heading-path
//! entry centrally (REQ-140).

mod docling;
mod html;
mod markdown;
mod plain;
mod split;

pub use docling::DoclingDocument;

#[cfg(any(test, feature = "fuzz-invariants"))]
mod invariants;
#[cfg(any(test, feature = "fuzz-invariants"))]
pub use invariants::{check_docling, check_html, check_markdown, check_plain};

pub mod unicode61;

/// Unicode scalars copied onto the next piece when a unit is split (REQ-70).
pub const OVERLAP: usize = 64;

/// Maximum Unicode scalars in a piece that the length limit is allowed to split.
pub const CHUNK_LIMIT: usize = 512;

/// One contiguous passage cut from one Document.
///
/// `start` and `end` count Unicode scalar values, the same units as a Rust
/// `char` (REQ-129). A caller-supplied Chunk keeps its own boundaries, offsets,
/// heading path and metadata (REQ-128).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// The Chunk text.
    pub text: String,
    /// Inclusive Unicode-scalar index in the stored Document.
    pub start: usize,
    /// Exclusive Unicode-scalar index in the stored Document.
    pub end: usize,
    /// The titles above the Chunk, outermost first. The item title is not
    /// included; the engine prepends it (REQ-140).
    pub heading_path: Vec<String>,
    /// A JSON object supplied by the caller's chunker, or the Docling object.
    pub meta_json: Option<String>,
}

impl Chunk {
    /// The text embedded and full-text indexed for this Chunk: each
    /// heading-path entry, one per line, followed by the Chunk text (REQ-131,
    /// REQ-133). `meta_json` is never included.
    pub fn embedding_text(&self) -> String {
        embedding_text(&self.heading_path, &self.text)
    }
}

/// The text embedded and full-text indexed for a heading path and Chunk text:
/// each heading-path entry, one per line, followed by the Chunk text (REQ-131,
/// REQ-133). An empty heading path gives back the Chunk text unchanged.
pub fn embedding_text(heading_path: &[String], text: &str) -> String {
    if heading_path.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    for heading in heading_path {
        out.push_str(heading);
        out.push('\n');
    }
    out.push_str(text);
    out
}

/// Everything a Chunker needs to cut one Document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkContext {
    /// The item title, the outermost heading-path entry when present.
    pub title: Option<String>,
    /// The opaque Source the application attached to the Document.
    pub source: String,
    /// The Document's canonical media type.
    pub format: String,
    /// The stored Document text.
    pub text: String,
}

/// A component that cuts a Document's text into Chunks for a Format.
pub trait Chunker {
    /// Cut the text in `context` into Chunks. The heading paths it returns do
    /// not include the item title.
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String>;
}

impl<T: Chunker + ?Sized> Chunker for Box<T> {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        (**self).chunk(context)
    }
}

/// Cut plain text (`text/plain`, SPEC section 5.2).
pub fn chunk_plain(text: &str) -> Vec<Chunk> {
    plain::cut(text)
}

/// Cut Markdown (`text/markdown`, SPEC section 5.3).
pub fn chunk_markdown(text: &str) -> Vec<Chunk> {
    markdown::cut(text)
}

/// Cut stored HTML (`text/html`, SPEC section 5.4).
pub fn chunk_html(text: &str) -> Vec<Chunk> {
    html::cut(text)
}

/// Cut a DoclingDocument (`application/vnd.docling.document+json`, SPEC
/// section 5.5). The error names the failed check.
///
/// This returns the Chunks only. [`read_docling`] also records the schema
/// version and reports an unknown version as a warning (REQ-134).
pub fn chunk_docling(text: &str) -> Result<Vec<Chunk>, String> {
    docling::chunk_docling(text)
}

/// Read a DoclingDocument and record its schema version (REQ-134).
///
/// The returned [`DoclingDocument`] keeps the `version` string exactly as it is
/// stored, the warnings RAGite noticed, and the Chunks. An unknown version is a
/// warning; it never fails the call. The Chunks are the same ones
/// [`chunk_docling`] returns.
pub fn read_docling(text: &str) -> Result<DoclingDocument, String> {
    docling::read_docling(text)
}

/// Built-in cutter for `text/plain`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlainChunker;

impl Chunker for PlainChunker {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        Ok(chunk_plain(&context.text))
    }
}

/// Built-in cutter for `text/markdown`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarkdownChunker;

impl Chunker for MarkdownChunker {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        Ok(chunk_markdown(&context.text))
    }
}

/// Built-in cutter for `text/html`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HtmlChunker;

impl Chunker for HtmlChunker {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        Ok(chunk_html(&context.text))
    }
}

/// Built-in cutter for `application/vnd.docling.document+json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoclingChunker;

impl Chunker for DoclingChunker {
    fn chunk(&self, context: &ChunkContext) -> Result<Vec<Chunk>, String> {
        chunk_docling(&context.text)
    }
}
