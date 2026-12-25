//! Embedder trait, role and model descriptor types for RAGite.
//!
//! A Table is bound to one model descriptor: a model id, a dimension and a
//! cosine cutoff (REQ-130). The storage engine validates embeddings against the
//! descriptor and needs no model code to store or search caller-supplied
//! embeddings. Built-in models in `ragite-models` and the `ragite` library both
//! depend on this crate and not on each other (REQ-142).

/// The role a text is embedded in. A built-in Model adds the matching query or
/// passage prefix; caller-supplied embeddings have no prefix (REQ-131).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The role of a search query.
    Query,
    /// The role of a stored Chunk.
    Passage,
}

/// The model id, dimension and cosine cutoff stored with a Table.
///
/// The descriptor is immutable after the Table is created and carries no
/// prefixes (REQ-130, REQ-131). The cosine distance metric is fixed for now.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDescriptor {
    id: String,
    dimension: usize,
    cosine_cutoff: f64,
}

impl ModelDescriptor {
    /// Build a descriptor from a model id, a dimension and a cosine cutoff.
    pub fn new(id: impl Into<String>, dimension: usize, cosine_cutoff: f64) -> Self {
        Self {
            id: id.into(),
            dimension,
            cosine_cutoff,
        }
    }

    /// The technical identifier `name@revision` of the model (REQ-130).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The number of values in an embedding for this model.
    pub fn dimension(&self) -> usize {
        self.dimension
    }

    /// The maximum cosine distance kept on the vector ranking (REQ-132).
    pub fn cosine_cutoff(&self) -> f64 {
        self.cosine_cutoff
    }
}

/// A failure while computing an embedding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbedError(String);

impl EmbedError {
    /// Build an error with a message. The message names the failed check.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The message.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for EmbedError {}

/// A component that computes embedding vectors for text using a Model
/// descriptor. Caller-supplied embedding logic and built-in models both
/// implement it; the engine can store and search without model code.
pub trait Embedder {
    /// The descriptor this embedder computes embeddings for.
    fn descriptor(&self) -> &ModelDescriptor;

    /// Embed `text` for `role`. A built-in model adds its query or passage
    /// prefix; a caller-supplied embedder applies none.
    fn embed(&self, text: &str, role: Role) -> Result<Vec<f32>, EmbedError>;
}
