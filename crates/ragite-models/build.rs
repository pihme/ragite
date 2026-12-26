//! Fetches the selected built-in model weights from Hugging Face and embeds them.
//!
//! Weights are linked with the assembler's `.incbin` instead of
//! `include_bytes!`: rustc holds an included file in memory several times
//! over, which gets large models OOM-killed. The model files are downloaded
//! from a pinned Hugging Face revision and their SHA-256 is verified before
//! linking, so a truncated or tampered file fails the build instead of
//! shipping a corrupt extension.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const WEIGHTS_SYMBOL: &str = "ragite_potion_multilingual_128m_weights";

/// The built-in model, pinned to a Hugging Face revision. The technical id in
/// `src/potion_multilingual_128m.rs` names the same revision.
const HF_REPO: &str = "minishlab/potion-multilingual-128M";
const REVISION: &str = "73908c3438cf03b6a01bcb9611d62b23d0726f08";

/// `(file name, expected SHA-256)`. The SHA-256 is checked on every cache hit
/// and after every download; a mismatch fails the build.
const FILES: &[(&str, &str)] = &[
    (
        "config.json",
        "595e4cab2093732efd5dbe084fd5c1826b5eea693b73b4c1fd971672867d2e54",
    ),
    (
        "tokenizer.json",
        "19f1909063da3cfe3bd83a782381f040dccea475f4816de11116444a73e1b6a1",
    ),
    (
        "model.safetensors",
        "14b5eb39cb4ce5666da8ad1f3dc6be4346e9b2d601c073302fa0a31bf7943397",
    ),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RAGITE_MODEL_CACHE_DIR");
    if std::env::var_os("CARGO_FEATURE_POTION_MULTILINGUAL_128M").is_none() {
        return;
    }
    let cache = model_cache_dir();
    fs::create_dir_all(&cache)
        .unwrap_or_else(|err| panic!("cannot create model cache {}: {err}", cache.display()));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set"));
    for (name, expected) in FILES {
        let file = ensure_file(&cache, name, expected);
        // The tokenizer and config are small enough for include_bytes!; only
        // the weights need the assembler. Copy them into OUT_DIR so the source
        // can include them with a compile-time path.
        if *name != "model.safetensors" {
            fs::copy(&file, out.join(name))
                .unwrap_or_else(|err| panic!("cannot copy {name} into OUT_DIR: {err}"));
        }
    }
    write_weights_asm(&cache.join("model.safetensors"));
}

/// The directory that holds downloaded model files. `RAGITE_MODEL_CACHE_DIR`
/// overrides it (CI restores it from the actions cache); otherwise it is under
/// the workspace `target/`, keyed by revision so another revision never reuses
/// the wrong files.
fn model_cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("RAGITE_MODEL_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    manifest
        .join("../..")
        .join("target/ragite-model-cache")
        .join(REVISION)
}

/// Return the verified local path of `name`, downloading it first when it is
/// missing or its SHA-256 no longer matches. A mismatch after a fresh download
/// fails the build.
fn ensure_file(cache: &Path, name: &str, expected_sha256: &str) -> PathBuf {
    let path = cache.join(name);
    if path.is_file() && sha256_hex(&path) == expected_sha256 {
        return path;
    }
    let url = format!("https://huggingface.co/{HF_REPO}/resolve/{REVISION}/{name}");
    let tmp = path.with_extension("download");
    download(&url, &tmp);
    let actual = sha256_hex(&tmp);
    if actual != expected_sha256 {
        let _ = fs::remove_file(&tmp);
        panic!(
            "SHA-256 mismatch for {name} downloaded from {url}: expected {expected_sha256}, got {actual}"
        );
    }
    // rename over an existing (corrupt) file is not portable to Windows, so
    // remove any stale copy first.
    let _ = fs::remove_file(&path);
    fs::rename(&tmp, &path)
        .unwrap_or_else(|err| panic!("cannot move {name} into the model cache: {err}"));
    path
}

/// Download `url` to `dest` with curl. curl is present on every GitHub runner
/// and on developer machines; shelling out keeps the download a small,
/// auditable step instead of pulling an HTTP client into the build.
///
/// The download is safe (and `rust:S9164` is therefore suppressed for this
/// file): `url` points at a pinned Hugging Face revision and `ensure_file`
/// verifies the downloaded bytes' SHA-256 against a constant before anything
/// is linked, so a substituted or tampered file fails the build.
fn download(url: &str, dest: &Path) {
    let status = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "-o"])
        .arg(dest)
        .arg(url)
        .status();
    match status {
        Err(err) => panic!("failed to start curl (is curl installed?): {err}"),
        Ok(code) if !code.success() => panic!("curl failed to download {url} (exit {code})"),
        Ok(_) => {}
    }
}

/// SHA-256 of a file's bytes, as 64 lowercase hex characters.
fn sha256_hex(path: &Path) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = fs::read(path).unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Assembly for one read-only blob. The symbol names match `extern "C"`:
/// Mach-O adds an underscore, ELF and COFF do not.
fn write_weights_asm(weights: &std::path::Path) {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set"));
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let prefix = if target_os == "macos" || target_os == "ios" {
        "_"
    } else {
        ""
    };
    let path = asm_path(weights);
    let start = format!("{prefix}{WEIGHTS_SYMBOL}_start");
    let end = format!("{prefix}{WEIGHTS_SYMBOL}_end");
    let body = match target_os.as_str() {
        "macos" | "ios" => format!(
            ".section __DATA,__const\n\
             .p2align 4\n\
             .globl {start}\n\
             {start}:\n\
             .incbin \"{path}\"\n\
             .globl {end}\n\
             {end}:\n"
        ),
        "windows" => format!(
            ".section .rdata,\"dr\"\n\
             .balign 16\n\
             .globl {start}\n\
             {start}:\n\
             .incbin \"{path}\"\n\
             .globl {end}\n\
             {end}:\n"
        ),
        _ => format!(
            ".pushsection .rodata.{WEIGHTS_SYMBOL},\"a\"\n\
             .balign 16\n\
             .globl {start}\n\
             {start}:\n\
             .incbin \"{path}\"\n\
             .globl {end}\n\
             {end}:\n\
             .popsection\n"
        ),
    };
    fs::write(out.join("ragite_potion_multilingual_128m_weights.s"), body)
        .unwrap_or_else(|err| panic!("could not write weight assembly: {err}"));
}

fn asm_path(path: &std::path::Path) -> String {
    let absolute = path.canonicalize().unwrap_or_else(|err| {
        panic!("cannot resolve {}: {err}", path.display());
    });
    let text = absolute
        .to_str()
        .unwrap_or_else(|| panic!("weight path is not utf-8: {}", absolute.display()));
    if text.contains('"') || text.contains('\n') || text.contains('{') || text.contains('}') {
        panic!("weight path cannot be embedded in assembly: {text}");
    }
    text.replace('\\', "/")
}
