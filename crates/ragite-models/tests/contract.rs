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
