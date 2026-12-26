#!/usr/bin/env bash
# Build the extension with the built-in potion-multilingual-128M model
# (REQ-130). Prints the path of the built libragite.so. The model weights are
# fetched from Hugging Face and SHA-256-verified by crates/ragite-models/build.rs.
# Usage: bench/build_model.sh
set -euo pipefail
cargo build -q -p ragite-sqlite --release --features potion-multilingual-128M --target-dir "target/bench"
echo "target/bench/release/libragite.so"
