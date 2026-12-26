//! Small helpers over the SQLite function pointers. The host owns the database.

use std::ffi::{CStr, CString, c_char, c_int};
use std::ptr;

use crate::error::Error;
use crate::ffi::{self, SQLITE_DONE, SQLITE_NULL, SQLITE_OK, SQLITE_ROW, sqlite3, sqlite3_stmt};

/// Quote an SQL identifier by doubling embedded double quotes.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The current error message on `db`, or a fixed string when SQLite has none.
///
/// # Safety
///
/// `db` must be a valid, open SQLite connection.
pub unsafe fn errmsg(db: *mut sqlite3) -> String {
    unsafe {
        let ptr = ffi::sqlite3_errmsg(db);
        if ptr.is_null() {
            return "sqlite error".to_string();
        }
        CStr::from_ptr(ptr).to_string_lossy().into_owned()
    }
}

/// Build a failure that keeps write contention distinguishable from other
/// errors. A busy or locked result means nothing was committed and the host
/// may retry the transaction (REQ-121); every other result is an ordinary SQL
/// error.
fn failure(db: *mut sqlite3, rc: c_int) -> Error {
    if ffi::is_busy(rc) {
        Error::Busy(unsafe { errmsg(db) })
    } else {
        Error::Sql(unsafe { errmsg(db) })
    }
}

/// A prepared statement that is finalized on drop.
pub struct Stmt {
    raw: *mut sqlite3_stmt,
}

impl Drop for Stmt {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_finalize(self.raw);
        }
    }
}

impl Stmt {
    /// Prepare `sql` on `db`. The statement is finalized on drop.
    ///
    /// # Safety
    ///
    /// `db` must be a valid, open SQLite connection.
    pub unsafe fn prepare(db: *mut sqlite3, sql: &str) -> Result<Self, Error> {
        let c_sql = CString::new(sql).map_err(|_| Error::Sql("sql contains a nul".to_string()))?;
        let mut raw = ptr::null_mut();
        let rc =
            unsafe { ffi::sqlite3_prepare_v2(db, c_sql.as_ptr(), -1, &mut raw, ptr::null_mut()) };
        if rc != SQLITE_OK {
            return Err(failure(db, rc));
        }
        Ok(Self { raw })
    }

    /// Bind SQL NULL at `index`.
    pub fn bind_null(&self, index: c_int) -> Result<(), Error> {
        self.check(unsafe { ffi::sqlite3_bind_null(self.raw, index) })
    }

    /// Bind a signed 64-bit integer at `index`.
    pub fn bind_i64(&self, index: c_int, value: i64) -> Result<(), Error> {
        self.check(unsafe { ffi::sqlite3_bind_int64(self.raw, index, value) })
    }

    /// Bind a floating-point value at `index`.
    pub fn bind_double(&self, index: c_int, value: f64) -> Result<(), Error> {
        self.check(unsafe { ffi::sqlite3_bind_double(self.raw, index, value) })
    }

    /// Bind a UTF-8 text value at `index`.
    pub fn bind_text(&self, index: c_int, value: &str) -> Result<(), Error> {
        let rc = unsafe {
            ffi::sqlite3_bind_text(
                self.raw,
                index,
                value.as_ptr().cast::<c_char>(),
                value.len() as c_int,
                ffi::sqlite_transient(),
            )
        };
        self.check(rc)
    }

    /// Bind a binary value at `index`.
    pub fn bind_blob(&self, index: c_int, value: &[u8]) -> Result<(), Error> {
        let rc = unsafe {
            ffi::sqlite3_bind_blob(
                self.raw,
                index,
                value.as_ptr().cast(),
                value.len() as c_int,
                ffi::sqlite_transient(),
            )
        };
        self.check(rc)
    }

    /// The index of a named parameter such as `:name`, or an SQL error when
    /// the statement has no such parameter.
    pub fn bind_parameter_index(&self, name: &str) -> Result<c_int, Error> {
        let c_name = CString::new(name)
            .map_err(|_| Error::Sql("parameter name contains a nul".to_string()))?;
        let index = unsafe { ffi::sqlite3_bind_parameter_index(self.raw, c_name.as_ptr()) };
        if index == 0 {
            return Err(Error::Sql(format!("parameter not found: {name}")));
        }
        Ok(index)
    }

    /// Advance one row. `Ok(true)` is `SQLITE_ROW`, `Ok(false)` is `SQLITE_DONE`.
    pub fn step(&self) -> Result<bool, Error> {
        let rc = unsafe { ffi::sqlite3_step(self.raw) };
        if rc == SQLITE_ROW {
            Ok(true)
        } else if rc == SQLITE_DONE {
            Ok(false)
        } else {
            Err(failure(unsafe { ffi::sqlite3_db_handle(self.raw) }, rc))
        }
    }

    /// The signed 64-bit integer in column `index`.
    pub fn column_i64(&self, index: c_int) -> i64 {
        unsafe { ffi::sqlite3_column_int64(self.raw, index) }
    }

    /// Real column, or `None` when the value is NULL.
    pub fn column_double(&self, index: c_int) -> Option<f64> {
        unsafe {
            if ffi::sqlite3_column_type(self.raw, index) == SQLITE_NULL {
                return None;
            }
            Some(ffi::sqlite3_column_double(self.raw, index))
        }
    }

    /// Text column `index`, or `None` when the value is NULL.
    pub fn column_text(&self, index: c_int) -> Option<String> {
        unsafe {
            if ffi::sqlite3_column_type(self.raw, index) == SQLITE_NULL {
                return None;
            }
            let ptr = ffi::sqlite3_column_text(self.raw, index);
            if ptr.is_null() {
                return None;
            }
            let n = ffi::sqlite3_column_bytes(self.raw, index) as usize;
            let bytes = std::slice::from_raw_parts(ptr, n);
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }

    fn check(&self, rc: c_int) -> Result<(), Error> {
        if rc == SQLITE_OK {
            Ok(())
        } else {
            Err(failure(unsafe { ffi::sqlite3_db_handle(self.raw) }, rc))
        }
    }
}

/// Run a statement that returns no rows (or whose rows are ignored).
///
/// # Safety
///
/// `db` must be a valid, open SQLite connection.
pub unsafe fn exec(db: *mut sqlite3, sql: &str) -> Result<(), Error> {
    let stmt = unsafe { Stmt::prepare(db, sql) }?;
    while stmt.step()? {}
    Ok(())
}

pub(crate) fn last_insert_rowid(db: *mut sqlite3) -> i64 {
    unsafe { ffi::sqlite3_last_insert_rowid(db) }
}

pub(crate) fn changes(db: *mut sqlite3) -> i64 {
    unsafe { i64::from(ffi::sqlite3_changes(db)) }
}

/// True when `name` is a table or view in `schema`, or in `main` for `None`.
///
/// # Safety
///
/// `db` must be a valid, open SQLite connection.
pub unsafe fn table_exists_in(db: *mut sqlite3, schema: Option<&str>, name: &str) -> Result<bool, Error> {
    let schema = quote_ident(schema.unwrap_or("main"));
    let stmt = unsafe {
        Stmt::prepare(
            db,
            &format!(
                "SELECT 1 FROM {schema}.sqlite_master WHERE name = ?1 AND type IN ('table', 'view')"
            ),
        )
    }?;
    stmt.bind_text(1, name)?;
    stmt.step()
}
