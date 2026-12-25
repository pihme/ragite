//! RAGite Rust library. Storage, search and the Rust API over the shared engine.
//!
//! This crate hosts embed in their own process and shares the storage, search
//! and format logic with the SQLite extension. The full API arrives in later
//! tickets; this crate only establishes the boundary and its dependency on
//! `ragite-embedding`.
