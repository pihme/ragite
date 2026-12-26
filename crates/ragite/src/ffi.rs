//! The subset of the SQLite C API that Ragite calls.
//!
//! The host owns the connection and links SQLite, so Ragite never opens a
//! database and never bundles a SQLite copy (REQ-126). A Rust host resolves
//! these declarations against its own SQLite. The loadable extension enables
//! the `loadable-extension` feature, which routes every call through SQLite's
//! extension API instead. `ragite_host_sqlite_vec_init` comes from the bundled
//! sqlite-vec C source (see `build.rs`); a loadable extension provides its own
//! `sqlite3_vec_init` through SQLite's extension API.
#![allow(dead_code)]
#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_int, c_void};

pub const SQLITE_OK: c_int = 0;
pub const SQLITE_ROW: c_int = 100;
pub const SQLITE_DONE: c_int = 101;
pub const SQLITE_NULL: c_int = 5;
/// Another connection holds a conflicting lock, or changed the schema.
pub const SQLITE_BUSY: c_int = 5;
/// A table is locked inside this connection's own transaction.
pub const SQLITE_LOCKED: c_int = 6;
pub const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
pub const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;
pub const SQLITE_OPEN_MEMORY: c_int = 0x0000_0080;

/// True for the result codes that mean "retry the transaction".
///
/// Extended codes such as `SQLITE_BUSY_SNAPSHOT` (517) keep their primary code
/// in the low byte, so masking reports them as contention too.
pub fn is_busy(rc: c_int) -> bool {
    matches!(rc & 0xff, SQLITE_BUSY | SQLITE_LOCKED)
}

pub type sqlite3_int64 = i64;

/// `SQLITE_TRANSIENT`: SQLite copies the bound bytes immediately.
///
/// # Safety
///
/// Only passed back to SQLite as a destructor marker, never called by Ragite.
pub fn sqlite_transient() -> Option<unsafe extern "C" fn(*mut c_void)> {
    Some(unsafe { core::mem::transmute::<isize, unsafe extern "C" fn(*mut c_void)>(-1) })
}

#[cfg(any(not(feature = "loadable-extension"), test))]
mod host {
    use super::{c_char, c_int, c_void, sqlite3_int64};
    use core::ffi::{c_char as CChar, c_double};

    /// Opaque SQLite connection handle.
    #[repr(C)]
    pub struct sqlite3 {
        _private: [u8; 0],
    }

    /// Opaque prepared-statement handle.
    #[repr(C)]
    pub struct sqlite3_stmt {
        _private: [u8; 0],
    }

    #[cfg_attr(all(test, not(windows)), link(name = "sqlite3"))]
    unsafe extern "C" {
        pub fn sqlite3_open_v2(
            filename: *const c_char,
            pp_db: *mut *mut sqlite3,
            flags: c_int,
            z_vfs: *const c_char,
        ) -> c_int;
        pub fn sqlite3_close_v2(db: *mut sqlite3) -> c_int;
        pub fn sqlite3_errmsg(db: *mut sqlite3) -> *const CChar;
        pub fn sqlite3_prepare_v2(
            db: *mut sqlite3,
            z_sql: *const c_char,
            n_byte: c_int,
            pp_stmt: *mut *mut sqlite3_stmt,
            pz_tail: *mut *const CChar,
        ) -> c_int;
        pub fn sqlite3_step(stmt: *mut sqlite3_stmt) -> c_int;
        pub fn sqlite3_finalize(stmt: *mut sqlite3_stmt) -> c_int;
        pub fn sqlite3_bind_null(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
        pub fn sqlite3_bind_int64(
            stmt: *mut sqlite3_stmt,
            index: c_int,
            value: sqlite3_int64,
        ) -> c_int;
        pub fn sqlite3_bind_double(stmt: *mut sqlite3_stmt, index: c_int, value: c_double)
        -> c_int;
        pub fn sqlite3_bind_text(
            stmt: *mut sqlite3_stmt,
            index: c_int,
            value: *const c_char,
            n: c_int,
            destructor: Option<unsafe extern "C" fn(*mut c_void)>,
        ) -> c_int;
        pub fn sqlite3_bind_blob(
            stmt: *mut sqlite3_stmt,
            index: c_int,
            value: *const c_void,
            n: c_int,
            destructor: Option<unsafe extern "C" fn(*mut c_void)>,
        ) -> c_int;
        pub fn sqlite3_bind_parameter_index(stmt: *mut sqlite3_stmt, name: *const c_char) -> c_int;
        pub fn sqlite3_column_type(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
        pub fn sqlite3_column_int64(stmt: *mut sqlite3_stmt, index: c_int) -> sqlite3_int64;
        pub fn sqlite3_column_double(stmt: *mut sqlite3_stmt, index: c_int) -> c_double;
        pub fn sqlite3_column_text(stmt: *mut sqlite3_stmt, index: c_int) -> *const u8;
        pub fn sqlite3_column_bytes(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
        pub fn sqlite3_last_insert_rowid(db: *mut sqlite3) -> sqlite3_int64;
        pub fn sqlite3_changes(db: *mut sqlite3) -> c_int;
        pub fn sqlite3_db_handle(stmt: *mut sqlite3_stmt) -> *mut sqlite3;
        pub fn sqlite3_free(ptr: *mut c_void);
    }
}

#[cfg(all(feature = "loadable-extension", not(test)))]
#[allow(unused_imports)]
pub use libsqlite3_sys::{
    sqlite3, sqlite3_bind_blob, sqlite3_bind_double, sqlite3_bind_int64, sqlite3_bind_null,
    sqlite3_bind_parameter_index, sqlite3_bind_text, sqlite3_changes, sqlite3_column_bytes,
    sqlite3_column_double, sqlite3_column_int64, sqlite3_column_text, sqlite3_column_type,
    sqlite3_db_handle, sqlite3_errmsg, sqlite3_finalize, sqlite3_free, sqlite3_last_insert_rowid,
    sqlite3_open_v2, sqlite3_prepare_v2, sqlite3_step, sqlite3_stmt,
};

#[cfg(any(not(feature = "loadable-extension"), test))]
pub use host::*;

unsafe extern "C" {
    /// The copy of sqlite-vec compiled into this crate (see `build.rs`).
    ///
    /// The symbol is renamed from `sqlite3_vec_init` so a loadable extension
    /// can provide its own copy through SQLite's extension API.
    pub fn ragite_host_sqlite_vec_init(
        db: *mut sqlite3,
        pz_err: *mut *mut c_char,
        p_api: *const c_void,
    ) -> c_int;
}
