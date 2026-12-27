//! Registering sqlite-vec on the host connection and encoding vectors.
//!
//! A Rust host links sqlite-vec compiled into this crate; a loadable extension
//! registers its own copy before it calls in. The vector values are stored
//! exactly as supplied (REQ-131, REQ-136).

use crate::error::Error;
use crate::ffi::sqlite3;
#[cfg(any(not(feature = "loadable-extension"), test))]
use crate::ffi::{self, SQLITE_OK};
use crate::sql;

/// Make `vec0` available on `db`. Calling it when sqlite-vec is already
/// registered is a no-op.
pub fn ensure(db: *mut sqlite3) -> Result<(), Error> {
    if unsafe { sql::exec(db, "SELECT vec_version()") }.is_ok() {
        return Ok(());
    }
    #[cfg(all(feature = "loadable-extension", not(test)))]
    {
        // A loadable extension registers sqlite-vec before it hands the
        // connection to this crate. Its copy is then the only one in the
        // cdylib; the crate's copy is not linked in.
        let _ = db;
        Err(Error::Sql(
            "sqlite-vec is not registered on this connection".to_string(),
        ))
    }
    #[cfg(any(not(feature = "loadable-extension"), test))]
    {
        let mut err = std::ptr::null_mut();
        let rc = unsafe { ffi::ragite_host_sqlite_vec_init(db, &mut err, std::ptr::null()) };
        if rc == SQLITE_OK {
            return Ok(());
        }
        let message = if err.is_null() {
            "sqlite-vec could not be registered".to_string()
        } else {
            let text = unsafe { core::ffi::CStr::from_ptr(err) }
                .to_string_lossy()
                .into_owned();
            unsafe { ffi::sqlite3_free(err.cast()) };
            text
        };
        Err(Error::Sql(message))
    }
}

/// Little-endian `f32` values, the blob layout sqlite-vec reads.
pub fn embedding_blob(values: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}
