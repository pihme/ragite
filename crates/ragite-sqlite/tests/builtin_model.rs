//! Feature-selected build: the extension embeds `potion-multilingual-128M`.

#[allow(dead_code)]
mod common;

use std::path::PathBuf;

use common::{cell, extension_path, ok};

// The multilingual model's config differs from the other bundled fixtures.
const CONFIG_MARKER: &[u8] = b"\"hidden_dim\": 256";

#[test]
fn tc_6_tc_52_tc_328_selected_feature_embeds_model2vec_weights() {
    let bytes = std::fs::read(extension_path()).expect("extension");
    assert!(
        bytes
            .windows(CONFIG_MARKER.len())
            .any(|window| window == CONFIG_MARKER),
        "the selected model's config.json is not embedded in the extension"
    );

    let rows = ok("SELECT name, technical_id FROM ragite_list_models();
         SELECT ragite_default_model() AS default_id;
         SELECT length(ragite_embed_model(ragite_default_model(), 'hello', 'passage')) AS n;");
    assert_eq!(cell(&rows, 0, "name"), "potion-multilingual-128M");
    assert!(
        cell(&rows, 0, "technical_id").starts_with("potion-multilingual-128M@"),
        "{}",
        cell(&rows, 0, "technical_id")
    );
    assert_eq!(cell(&rows, 1, "default_id"), cell(&rows, 0, "technical_id"));
    assert_eq!(cell(&rows, 2, "n"), (256 * 4).to_string());

    let manifest =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
            .unwrap();
    assert!(manifest.contains("default = []"), "{manifest}");
    assert!(
        manifest
            .contains("potion-multilingual-128M = [\"ragite-models/potion-multilingual-128M\"]"),
        "{manifest}"
    );
    assert!(
        manifest.contains("ragite-models") && !manifest.contains("ragite-core"),
        "{manifest}"
    );

    let models = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../ragite-models/src/potion_multilingual_128m.rs"),
    )
    .unwrap();
    assert!(models.contains("StaticModel::from_bytes"), "{models}");
    assert!(!models.contains("from_pretrained"), "{models}");
}
