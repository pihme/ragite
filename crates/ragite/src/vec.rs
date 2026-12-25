//! Registering sqlite-vec on the host connection and encoding vectors.
//!
//! Ragite calls `sqlite3_vec_init` compiled into this crate; the vector values
//! are stored exactly as supplied (REQ-131, REQ-136).

use core::ffi::{CStr, c_void};

use crate::error::Error;
use crate::ffi::{self, SQLITE_OK, sqlite3};
use crate::sql;

/// Make `vec0` available on `db`. Calling it when sqlite-vec is already
/// registered is a no-op.
pub fn ensure(db: *mut sqlite3) -> Result<(), Error> {
    if sql::exec(db, "SELECT vec_version()").is_ok() {
        return Ok(());
    }
    let mut err = std::ptr::null_mut();
    let rc = unsafe { ffi::sqlite3_vec_init(db, &mut err, std::ptr::null()) };
    if rc == SQLITE_OK {
        return Ok(());
    }
    let message = if err.is_null() {
        "sqlite-vec could not be registered".to_string()
    } else {
        let text = unsafe { CStr::from_ptr(err) }
            .to_string_lossy()
            .into_owned();
        unsafe { ffi::sqlite3_free(err.cast::<c_void>()) };
        text
    };
    Err(Error::Sql(message))
}

/// Little-endian `f32` values, the blob layout sqlite-vec reads.
pub fn embedding_blob(values: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}
