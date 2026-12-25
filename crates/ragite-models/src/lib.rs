//! Opt-in built-in embedding models for RAGite.
//!
//! Each built-in model sits behind its own Cargo feature, so no model code or
//! weights are compiled or linked unless the feature is selected (REQ-130).
//! The models themselves arrive in a later ticket; this crate only establishes
//! the boundary and its dependency on `ragite-embedding`.
