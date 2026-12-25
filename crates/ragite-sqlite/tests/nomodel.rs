//! Extension built with `--no-default-features`: no built-in model.
//! `make test` builds that extension and runs the ignored test against it.

#[allow(dead_code)]
mod common;

use common::{err, extension_path, ok};

// The multilingual model's config marker must not be embedded without the
// feature (REQ-130, REQ-143).
const CONFIG_MARKER: &[u8] = b"\"hidden_dim\": 256";

#[test]
#[ignore = "needs the --no-default-features extension"]
fn tc_328_no_default_features_has_no_builtin_model() {
    let bytes = std::fs::read(extension_path()).expect("extension");
    assert!(
        !bytes
            .windows(CONFIG_MARKER.len())
            .any(|window| window == CONFIG_MARKER),
        "config.json from the built-in model is still embedded"
    );

    let rows = ok("SELECT count(*) AS n FROM ragite_list_models();
         SELECT count(*) AS n FROM ragite_default_model();
         SELECT ragite_default_model() IS NULL AS scalar;");
    assert_eq!(common::cell(&rows, 0, "n"), "0");
    assert_eq!(common::cell(&rows, 1, "n"), "0");
    assert_eq!(common::cell(&rows, 2, "scalar"), "1");

    let message = err("CREATE VIRTUAL TABLE docs USING ragite;");
    assert!(
        message.contains("no built-in model"),
        "CREATE should fail without a model feature: {message}"
    );
    let message = err("CREATE VIRTUAL TABLE docs USING ragite;
         INSERT INTO docs(text) VALUES ('hello');");
    assert!(
        message.contains("no built-in model") || message.contains("model cannot be loaded"),
        "{message}"
    );
    let message = err(
        "SELECT ragite_embed_model('potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08', 'hello', 'passage');",
    );
    assert!(message.contains("model cannot be loaded"), "{message}");
}
