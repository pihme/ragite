//! Chunk types, the chunker contract and built-in cutters for RAGite.
//!
//! A Chunker cuts a Document's text into Chunks for a Format. The format
//! registry lives in a host-created `ragite` context object, not in the
//! database (REQ-127, REQ-140). A chunker returns heading paths without the
//! item title: the engine prepends the item title as the outermost heading-path
//! entry centrally (REQ-140).

pub mod unicode61;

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
