//! The built-in `potion-multilingual-128M` Model2Vec model.
//!
//! Weights are Hugging Face `minishlab/potion-multilingual-128M` at commit
//! `73908c3438cf03b6a01bcb9611d62b23d0726f08` (MIT, 101 languages), fetched
//! and SHA-256-verified by `build.rs` at build time. The model card at that
//! revision declares no query or passage prefix, so both prefixes are empty.
//! The descriptor records dimension 256 and cosine cutoff 1.0 (REQ-114,
//! REQ-115).

use std::sync::OnceLock;

use model2vec_rs::model::StaticModel;
use ragite_embedding::{EmbedError, Embedder, ModelDescriptor, Role};

/// Human-readable model name.
pub const MODEL_NAME: &str = "potion-multilingual-128M";

/// Technical identifier: the model name and the full Hugging Face revision.
pub const TECHNICAL_ID: &str = "potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08";

/// Number of values in an embedding.
pub const DIMENSION: usize = 256;

/// Maximum cosine distance kept by vector search until calibrated privately.
pub const COSINE_CUTOFF: f64 = 1.0;

/// Query prefix. The model card declares none.
pub const QUERY_PREFIX: &str = "";

/// Passage prefix. The model card declares none.
pub const PASSAGE_PREFIX: &str = "";

/// The model descriptor for this built-in model.
pub fn descriptor() -> ModelDescriptor {
    ModelDescriptor::new(TECHNICAL_ID, DIMENSION, COSINE_CUTOFF)
}

/// A loaded `potion-multilingual-128M` static Model2Vec model.
pub struct PotionMultilingual128M {
    model: StaticModel,
    descriptor: ModelDescriptor,
    query_prefix: &'static str,
    passage_prefix: &'static str,
}

static BUILTIN: OnceLock<Result<PotionMultilingual128M, EmbedError>> = OnceLock::new();

/// Load the built-in model once and return the shared instance.
pub fn model() -> Result<&'static PotionMultilingual128M, EmbedError> {
    BUILTIN
        .get_or_init(PotionMultilingual128M::load)
        .as_ref()
        .map_err(Clone::clone)
}

impl PotionMultilingual128M {
    fn load() -> Result<Self, EmbedError> {
        let model = StaticModel::from_bytes(
            include_bytes!(concat!(env!("OUT_DIR"), "/tokenizer.json")),
            linked_weights(),
            include_bytes!(concat!(env!("OUT_DIR"), "/config.json")),
            None,
        )
        .map_err(|err| EmbedError::new(format!("{MODEL_NAME} failed to load: {err}")))?;
        let probe = model.encode_single("ragite");
        if probe.len() != DIMENSION {
            return Err(EmbedError::new(format!(
                "{MODEL_NAME} dimension is {}, expected {DIMENSION}",
                probe.len()
            )));
        }
        Ok(Self {
            model,
            descriptor: descriptor(),
            query_prefix: QUERY_PREFIX,
            passage_prefix: PASSAGE_PREFIX,
        })
    }

    /// Human-readable model name.
    pub fn name(&self) -> &'static str {
        MODEL_NAME
    }

    /// Technical identifier `name@revision`.
    pub fn technical_id(&self) -> &'static str {
        TECHNICAL_ID
    }

    /// Number of values in an embedding.
    pub fn dimension(&self) -> usize {
        DIMENSION
    }

    /// The query prefix applied before embedding.
    pub fn query_prefix(&self) -> &'static str {
        self.query_prefix
    }

    /// The passage prefix applied before embedding.
    pub fn passage_prefix(&self) -> &'static str {
        self.passage_prefix
    }

    fn embed_prefixed(&self, text: &str, role: Role) -> Vec<f32> {
        let prefix = match role {
            Role::Query => self.query_prefix,
            Role::Passage => self.passage_prefix,
        };
        self.model.encode_single(&prefixed_text(prefix, text))
    }
}

impl Embedder for PotionMultilingual128M {
    fn descriptor(&self) -> &ModelDescriptor {
        &self.descriptor
    }

    fn embed(&self, text: &str, role: Role) -> Result<Vec<f32>, EmbedError> {
        Ok(self.embed_prefixed(text, role))
    }
}

/// Prefix `text` for the role, keeping the text unchanged when the prefix is
/// empty.
fn prefixed_text(prefix: &str, text: &str) -> String {
    if prefix.is_empty() {
        text.to_string()
    } else {
        format!("{prefix}{text}")
    }
}

// The weights are linked with the assembler's `.incbin` instead of
// `include_bytes!` (see build.rs). The symbol names match the assembly.
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
std::arch::global_asm!(
    include_str!(concat!(
        env!("OUT_DIR"),
        "/ragite_potion_multilingual_128m_weights.s"
    )),
    options(raw)
);

// x86_64 Windows parses global_asm as Intel syntax unless asked for AT&T.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
std::arch::global_asm!(
    include_str!(concat!(
        env!("OUT_DIR"),
        "/ragite_potion_multilingual_128m_weights.s"
    )),
    options(att_syntax, raw)
);

fn linked_weights() -> &'static [u8] {
    unsafe extern "C" {
        static ragite_potion_multilingual_128m_weights_start: u8;
        static ragite_potion_multilingual_128m_weights_end: u8;
    }
    // SAFETY: both symbols bound one contiguous read-only blob emitted above.
    unsafe {
        let start = &raw const ragite_potion_multilingual_128m_weights_start;
        let end = &raw const ragite_potion_multilingual_128m_weights_end;
        std::slice::from_raw_parts(start, end.offset_from(start) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tc_316_prefixes_are_applied_without_changing_unprefixed_text() {
        assert_eq!(prefixed_text("", "hello"), "hello");
        assert_eq!(prefixed_text("query: ", "hello"), "query: hello");
        assert_eq!(prefixed_text("passage: ", "hello"), "passage: hello");
    }
}
