//! A failure from a Ragite library call.
//!
//! An error leaves rollback to the caller: Ragite never commits or rolls back
//! (REQ-126). The message names the check that failed (REQ-54). A
//! [`Error::Busy`] failure means another connection held the write lock and
//! nothing from this call was committed; the host retries the transaction
//! (REQ-121).

use std::fmt;

/// A Ragite library failure.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// SQLite reported an error, or a statement could not be prepared.
    Sql(String),
    /// SQLite reported write contention: another connection holds the write
    /// transaction or a conflicting lock, so the statement did not run
    /// (REQ-121).
    ///
    /// The call did not commit anything, so the host rolls back its
    /// transaction and retries it after the other writer finished.
    Busy(String),
    /// A Table with a caller-supplied model needs `query_embedding` (REQ-137).
    EmbeddingRequired,
    /// A query passed neither `query_text` nor `query_embedding` (REQ-137).
    NoQuery,
    /// A `query_embedding` names a model other than the Table's (REQ-137).
    ModelMismatch {
        /// The Table's model id.
        expected: String,
        /// The embedding's model id.
        got: String,
    },
    /// An embedding has the wrong length for the Table's dimension (REQ-130).
    DimensionMismatch {
        /// The Table's dimension.
        expected: usize,
        /// The embedding's length.
        got: usize,
    },
    /// A built-in or host-supplied embedder failed to compute an embedding.
    Embedding(String),
    /// No Table with that name exists in the connection.
    TableMissing(String),
    /// A table created by RAGite 1.1. Version 2.0 does not read or rewrite it.
    LegacySchema(String),
    /// A Format is unregistered or has parameters (REQ-72, REQ-127).
    UnsupportedFormat(String),
    /// A registered chunker failed while cutting a Document.
    Chunking(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sql(message) => formatter.write_str(message),
            Error::Busy(message) => formatter.write_str(message),
            Error::EmbeddingRequired => {
                formatter.write_str("a table with a caller-supplied model requires an embedding")
            }
            Error::NoQuery => formatter.write_str("a search needs query_text or query_embedding"),
            Error::ModelMismatch { expected, got } => write!(
                formatter,
                "embedding model {got} does not match the table model {expected}"
            ),
            Error::DimensionMismatch { expected, got } => write!(
                formatter,
                "embedding has {got} values, table dimension is {expected}"
            ),
            Error::Embedding(message) => write!(formatter, "embedding failed: {message}"),
            Error::TableMissing(name) => write!(formatter, "no table named {name}"),
            Error::LegacySchema(name) => write!(
                formatter,
                "table {name} uses the old schema and must be recreated and re-indexed for 2.0"
            ),
            Error::UnsupportedFormat(format) => {
                write!(formatter, "format is not accepted: {format}")
            }
            Error::Chunking(message) => write!(formatter, "chunking failed: {message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Error::Sql(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Error::Sql(message.to_string())
    }
}
