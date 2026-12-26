//! Thin SQLite helpers over the shared `ragite::sql`, returning `String` errors
//! for the C callbacks. The only extension-specific piece is [`alloc_text`],
//! which builds an error string in SQLite's heap.

use std::ffi::{c_char, c_int};

pub use ragite::sql::quote_ident;

/// The current error message on `db`.
pub fn errmsg(db: *mut ragite::sqlite3) -> String {
    unsafe { ragite::sql::errmsg(db) }
}

/// Copy `msg` into SQLite's heap so SQLite owns the buffer (for `pz_err`).
pub fn alloc_text(msg: &str) -> *mut c_char {
    unsafe {
        let bytes = msg.as_bytes();
        let raw = libsqlite3_sys::sqlite3_malloc((bytes.len() + 1) as c_int);
        if raw.is_null() {
            return std::ptr::null_mut();
        }
        let dest = raw.cast::<u8>();
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
        *dest.add(bytes.len()) = 0;
        raw.cast()
    }
}

/// A prepared statement over `ragite::sql::Stmt`, with `String` errors.
pub struct Stmt {
    inner: ragite::sql::Stmt,
}

impl Stmt {
    /// Prepare `sql` on `db`. The statement is finalized on drop.
    pub fn prepare(db: *mut ragite::sqlite3, sql: &str) -> Result<Self, String> {
        unsafe { ragite::sql::Stmt::prepare(db, sql) }
            .map(|inner| Stmt { inner })
            .map_err(|err| err.to_string())
    }

    /// Bind SQL NULL at `index`.
    pub fn bind_null(&self, index: c_int) -> Result<(), String> {
        self.inner.bind_null(index).map_err(|err| err.to_string())
    }

    /// Bind a signed 64-bit integer at `index`.
    pub fn bind_i64(&self, index: c_int, value: i64) -> Result<(), String> {
        self.inner.bind_i64(index, value).map_err(|err| err.to_string())
    }

    /// Bind a UTF-8 text value at `index`.
    pub fn bind_text(&self, index: c_int, value: &str) -> Result<(), String> {
        self.inner.bind_text(index, value).map_err(|err| err.to_string())
    }

    /// Advance one row. `Ok(true)` is `SQLITE_ROW`, `Ok(false)` is `SQLITE_DONE`.
    pub fn step(&self) -> Result<bool, String> {
        self.inner.step().map_err(|err| err.to_string())
    }

    /// The signed 64-bit integer in column `index`.
    pub fn column_i64(&self, index: c_int) -> i64 {
        self.inner.column_i64(index)
    }

    /// Real column `index`, or `None` when the value is NULL.
    pub fn column_double(&self, index: c_int) -> Option<f64> {
        self.inner.column_double(index)
    }

    /// Text column `index`, or `None` when the value is NULL.
    pub fn column_text(&self, index: c_int) -> Option<String> {
        self.inner.column_text(index)
    }
}

/// Run a statement that returns no rows (or whose rows are ignored).
pub fn exec(db: *mut ragite::sqlite3, sql: &str) -> Result<(), String> {
    unsafe { ragite::sql::exec(db, sql) }.map_err(|err| err.to_string())
}

/// True when `name` is a table or view in `schema`.
pub fn exists(db: *mut ragite::sqlite3, schema: &str, name: &str) -> Result<bool, String> {
    unsafe { ragite::sql::table_exists_in(db, Some(schema), name) }.map_err(|err| err.to_string())
}
