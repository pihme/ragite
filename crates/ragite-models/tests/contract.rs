//! Contract tests for the built-in models crate. Cases are numbered in TESTSPEC.md.

use std::path::PathBuf;
use std::process::Command;

fn workspace_metadata() -> serde_json::Value {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--manifest-path",
        ])
        .arg(root.join("Cargo.toml"))
        .output()
        .expect("cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata --offline failed; run `cargo fetch --locked` once first\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn dependencies(meta: &serde_json::Value, name: &str) -> Vec<String> {
    let package = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("{name} is not a workspace package"));
    let mut deps: Vec<String> = package["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|dep| dep["name"].as_str().unwrap().to_string())
        .collect();
    deps.sort();
    deps
}

#[test]
fn tc_327_ragite_models_depends_on_ragite_embedding_only() {
    let meta = workspace_metadata();
    let deps = dependencies(&meta, "ragite-models");
    assert!(deps.contains(&"ragite-embedding".to_string()), "{deps:?}");
    assert!(!deps.contains(&"ragite".to_string()), "{deps:?}");
}

#[test]
fn tc_327_ragite_depends_on_ragite_embedding_not_ragite_models() {
    let meta = workspace_metadata();
    let deps = dependencies(&meta, "ragite");
    assert!(deps.contains(&"ragite-embedding".to_string()), "{deps:?}");
    assert!(!deps.contains(&"ragite-models".to_string()), "{deps:?}");
}

#[test]
fn tc_143_ragite_models_has_no_default_model_feature() {
    let meta = workspace_metadata();
    let package = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"].as_str() == Some("ragite-models"))
        .expect("ragite-models is a workspace package");
    let default: Vec<&str> = package["features"]["default"]
        .as_array()
        .unwrap()
        .iter()
        .map(|feature| feature.as_str().unwrap())
        .collect();
    assert!(default.is_empty(), "default features: {default:?}");
}

#[test]
fn tc_130_tc_143_model_feature_is_opt_in() {
    let meta = workspace_metadata();
    let package = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"].as_str() == Some("ragite-models"))
        .expect("ragite-models is a workspace package");
    let feature = package["features"]["potion-multilingual-128M"]
        .as_array()
        .unwrap_or_else(|| {
            panic!(
                "missing potion-multilingual-128M feature: {}",
                package["features"]
            )
        });
    assert!(
        feature
            .iter()
            .any(|item| item.as_str() == Some("dep:model2vec-rs")),
        "feature must enable the optional model2vec-rs dependency: {feature:?}"
    );
    let model2vec = package["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dep| dep["name"].as_str() == Some("model2vec-rs"))
        .expect("model2vec-rs dependency");
    assert_eq!(model2vec["optional"], true);
    assert!(
        package["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .all(|dep| !matches!(dep["name"].as_str(), Some("ragite"))),
        "ragite-models must not depend on ragite"
    );
}

#[cfg(not(feature = "potion-multilingual-128M"))]
#[test]
fn tc_130_no_builtin_model_is_compiled_without_a_feature() {
    assert!(ragite_models::available_models().is_empty());
    assert!(ragite_models::default_model().is_none());
    assert!(
        ragite_models::embedder_for(
            "potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08"
        )
        .is_none()
    );
}

#[cfg(feature = "potion-multilingual-128M")]
mod builtin {
    use ragite_embedding::{Embedder, ModelDescriptor, Role};
    use ragite_models::potion_multilingual_128m;

    const TECHNICAL_ID: &str = "potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08";

    fn cosine(left: &[f32], right: &[f32]) -> f64 {
        let (mut dot, mut left_norm, mut right_norm) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (a, b) in left.iter().zip(right) {
            let a = f64::from(*a);
            let b = f64::from(*b);
            dot += a * b;
            left_norm += a * a;
            right_norm += b * b;
        }
        dot / (left_norm.sqrt() * right_norm.sqrt())
    }

    #[test]
    fn tc_299_tc_315_catalog_and_table_descriptor() {
        assert_eq!(
            potion_multilingual_128m::MODEL_NAME,
            "potion-multilingual-128M"
        );
        assert_eq!(potion_multilingual_128m::TECHNICAL_ID, TECHNICAL_ID);
        assert_eq!(
            TECHNICAL_ID.split_once('@').unwrap().1.len(),
            40,
            "technical id carries the full Hugging Face revision"
        );
        assert_eq!(potion_multilingual_128m::DIMENSION, 256);
        assert_eq!(potion_multilingual_128m::COSINE_CUTOFF, 1.0);
        // The model card at that revision declares no query or passage prefix.
        assert_eq!(potion_multilingual_128m::QUERY_PREFIX, "");
        assert_eq!(potion_multilingual_128m::PASSAGE_PREFIX, "");

        let descriptor: ModelDescriptor = potion_multilingual_128m::descriptor();
        assert_eq!(descriptor.id(), TECHNICAL_ID);
        assert_eq!(descriptor.dimension(), 256);
        assert_eq!(descriptor.cosine_cutoff(), 1.0);
        assert_eq!(ragite_models::available_models(), vec![descriptor.clone()]);
        assert_eq!(ragite_models::default_model(), Some(descriptor.clone()));

        let model = potion_multilingual_128m::model().expect("built-in model loads");
        assert_eq!(model.descriptor(), &descriptor);
        assert_eq!(model.technical_id(), TECHNICAL_ID);
        let embedder = ragite_models::embedder_for(TECHNICAL_ID)
            .expect("built-in model id is catalogued")
            .expect("built-in model loads");
        assert_eq!(embedder.descriptor(), &descriptor);
        assert!(ragite_models::embedder_for("unknown@rev").is_none());
    }

    #[test]
    fn tc_299_tc_316_builtin_model_embeds_query_and_passage() {
        let model = potion_multilingual_128m::model().expect("built-in model loads");
        let query = model.embed("hello", Role::Query).unwrap();
        let passage = model.embed("hello", Role::Passage).unwrap();
        assert_eq!(query.len(), 256);
        assert_eq!(passage.len(), 256);
        assert!(query.iter().all(|value| value.is_finite()));
        assert_eq!(query, model.embed("hello", Role::Query).unwrap());
        assert_eq!(query, passage, "this model's prefixes are empty");
    }

    #[test]
    fn tc_299_tc_301_multilingual_embeddings_rank_matching_passage() {
        let model = potion_multilingual_128m::model().expect("built-in model loads");
        let cases = [
            (
                "English",
                "How do I reset my account password?",
                "Reset your password from the account settings page.",
                "The weather is sunny and warm today.",
            ),
            (
                "German",
                "Wie kann ich mein Passwort zurücksetzen?",
                "Setzen Sie Ihr Passwort in den Kontoeinstellungen zurück.",
                "Das Wetter ist heute sonnig und warm.",
            ),
            (
                "Spanish",
                "¿Cómo puedo restablecer la contraseña de mi cuenta?",
                "Restablece la contraseña desde la configuración de tu cuenta.",
                "Hoy hace sol y calor en la ciudad.",
            ),
            (
                "Portuguese",
                "Como posso redefinir a senha da minha conta?",
                "Redefina a senha nas configurações da conta.",
                "O tempo está ensolarado e quente hoje.",
            ),
        ];
        for (language, query, matching, unrelated) in cases {
            let query_vector = model.embed(query, Role::Query).unwrap();
            let matching_vector = model.embed(matching, Role::Passage).unwrap();
            let unrelated_vector = model.embed(unrelated, Role::Passage).unwrap();
            assert_eq!(query_vector.len(), 256, "{language}");
            let matching_score = cosine(&query_vector, &matching_vector);
            let unrelated_score = cosine(&query_vector, &unrelated_vector);
            assert!(
                matching_score > unrelated_score,
                "{language}: matching cosine {matching_score} is not above unrelated cosine {unrelated_score}"
            );
        }
    }
}
