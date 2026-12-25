//! Contract tests for the embedding crate. Cases are numbered in TESTSPEC.md.

use ragite_embedding::{EmbedError, Embedder, ModelDescriptor, Role};

struct Fake(Vec<f32>);

impl Embedder for Fake {
    fn descriptor(&self) -> &ModelDescriptor {
        unimplemented!()
    }

    fn embed(&self, _text: &str, _role: Role) -> Result<Vec<f32>, EmbedError> {
        Ok(self.0.clone())
    }
}

#[test]
fn tc_327_role_distinguishes_query_from_passage() {
    assert_ne!(Role::Query, Role::Passage);
}

#[test]
fn tc_327_descriptor_carries_id_dimension_and_cutoff() {
    let descriptor = ModelDescriptor::new("potion-retrieval-32M@abc", 512, 0.8879346251487732);
    assert_eq!(descriptor.id(), "potion-retrieval-32M@abc");
    assert_eq!(descriptor.dimension(), 512);
    assert_eq!(descriptor.cosine_cutoff(), 0.8879346251487732);
}

#[test]
fn tc_327_embedder_trait_is_object_safe() {
    let embedder: Box<dyn Embedder> = Box::new(Fake(vec![0.0, 1.0]));
    assert_eq!(
        embedder.embed("hello", Role::Passage).unwrap(),
        vec![0.0, 1.0]
    );
}
