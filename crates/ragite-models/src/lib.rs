//! Opt-in built-in embedding models for RAGite.
//!
//! Each built-in model sits behind its own Cargo feature, so no model code or
//! weights are compiled or linked unless the feature is selected (REQ-130).
//! There is no default model feature. A built-in model implements
//! [`ragite_embedding::Embedder`] and knows its own query and passage prefixes;
//! the `ragite` library consumes it through that trait without depending on
//! this crate (REQ-142).
#![deny(missing_docs)]

use ragite_embedding::{EmbedError, Embedder, ModelDescriptor};

#[cfg(feature = "potion-multilingual-128M")]
pub mod potion_multilingual_128m;

/// Descriptors of the built-in models compiled into this build.
///
/// This reports metadata only; it does not load weights.
pub fn available_models() -> Vec<ModelDescriptor> {
    #[cfg(feature = "potion-multilingual-128M")]
    {
        vec![potion_multilingual_128m::descriptor()]
    }
    #[cfg(not(feature = "potion-multilingual-128M"))]
    {
        Vec::new()
    }
}

/// The descriptor of the build's default built-in model, if any.
///
/// A build with one or more model features uses the first available model.
/// A build without a model feature returns `None`.
pub fn default_model() -> Option<ModelDescriptor> {
    available_models().into_iter().next()
}

/// Look up a built-in model embedder by its technical identifier.
///
/// Returns `None` when this build has no model with that identifier, and
/// `Some(Err(_))` when the model is compiled in but its weights could not be
/// loaded. A Table whose descriptor has a matching model id and dimension can
/// use the returned embedder for `passage` and `query` embeddings.
pub fn embedder_for(model_id: &str) -> Option<Result<&'static dyn Embedder, EmbedError>> {
    #[cfg(feature = "potion-multilingual-128M")]
    if model_id == potion_multilingual_128m::TECHNICAL_ID {
        return Some(potion_multilingual_128m::model().map(|model| model as &'static dyn Embedder));
    }
    let _ = model_id;
    None
}
