//! Embeds the selected built-in model weights.
//!
//! Weights are linked with the assembler's `.incbin` instead of
//! `include_bytes!`: rustc holds an included file in memory several times
//! over, which gets large models OOM-killed. The model files are checked for
//! Git LFS pointers so a checkout without `git lfs pull` fails clearly.

use std::fs;
use std::path::PathBuf;

const WEIGHTS_SYMBOL: &str = "ragite_potion_multilingual_128m_weights";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_POTION_MULTILINGUAL_128M").is_none() {
        return;
    }
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let dir = manifest.join("../../models/potion-multilingual-128M");
    for name in ["tokenizer.json", "model.safetensors", "config.json"] {
        let file = dir.join(name);
        println!("cargo:rerun-if-changed={}", file.display());
        require_real_file(&file);
    }
    write_weights_asm(&dir.join("model.safetensors"));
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

/// Fail the build with a clear message when a model file is a Git LFS pointer
/// (the repository was cloned without `git lfs pull`) instead of the real file.
fn require_real_file(file: &std::path::Path) {
    let mut head = [0u8; 64];
    let n = fs::File::open(file)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or_else(|err| panic!("cannot read model file {}: {err}", file.display()));
    if head[..n].starts_with(b"version https://git-lfs") {
        panic!(
            "model file {} is a Git LFS pointer, not the real file; run `git lfs pull`",
            file.display()
        );
    }
}
