//! The host-owned connection and the per-Table metadata.
//!
//! The host opens SQLite, begins and commits transactions, and passes its
//! connection here (REQ-126). Ragite creates the ordinary storage tables and a
//! `<name>_meta` row holding the model descriptor (REQ-139); the descriptor is
//! immutable after creation.

use core::ffi::c_void;

use ragite_embedding::ModelDescriptor;

use crate::error::Error;
use crate::ffi::sqlite3;
use crate::sql::{self, Stmt, quote_ident};

/// A borrowed, host-owned SQLite connection.
///
/// Ragite never opens, closes, commits or rolls back the connection. It only
/// prepares and steps statements on it.
#[derive(Clone, Copy)]
pub struct Connection {
    db: *mut sqlite3,
}

impl Connection {
    /// Wrap a host connection.
    ///
    /// # Safety
    ///
    /// `db` must be a valid, open SQLite connection that outlives this value.
    /// The host keeps ownership; Ragite never closes it.
    pub unsafe fn from_raw(db: *mut c_void) -> Self {
        Self { db: db.cast() }
    }

    /// The raw handle, for the host's own SQL and for debugging.
    pub fn as_raw(&self) -> *mut c_void {
        self.db.cast()
    }

    pub(crate) fn db(&self) -> *mut sqlite3 {
        self.db
    }
}

/// A Table whose ordinary storage tables live in the host's database.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    name: String,
    descriptor: ModelDescriptor,
}

impl Table {
    /// The Document table name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The Table's immutable model descriptor (REQ-130).
    pub fn descriptor(&self) -> &ModelDescriptor {
        &self.descriptor
    }

    /// The ordinary Document table, `<name>_documents`.
    pub fn documents_table(&self) -> String {
        format!("{}_documents", self.name)
    }

    /// The ordinary Chunk table, `<name>_chunk_rows`.
    pub fn chunk_rows_table(&self) -> String {
        format!("{}_chunk_rows", self.name)
    }

    /// The model-descriptor table, `<name>_meta`.
    pub fn meta_table(&self) -> String {
        format!("{}_meta", self.name)
    }

    pub(crate) fn vec_table(&self) -> String {
        format!("{}_vec", self.name)
    }

    pub(crate) fn fts_table(&self) -> String {
        format!("{}_fts", self.name)
    }

    pub(crate) fn storage_names(&self) -> [String; 5] {
        [
            self.documents_table(),
            self.chunk_rows_table(),
            self.meta_table(),
            self.vec_table(),
            self.fts_table(),
        ]
    }
}

/// Create a Table with its model descriptor and ordinary storage tables.
///
/// The connection is the host's; the host begins and commits any transaction.
pub fn create_table(
    conn: &Connection,
    name: &str,
    descriptor: &ModelDescriptor,
) -> Result<Table, Error> {
    if name.is_empty() {
        return Err(Error::Sql("table name is empty".to_string()));
    }
    if descriptor.dimension() == 0 {
        return Err(Error::Sql("model dimension is zero".to_string()));
    }
    let cutoff = descriptor.cosine_cutoff();
    if !cutoff.is_finite() || !(0.0..=2.0).contains(&cutoff) {
        return Err(Error::Sql(
            "cosine cutoff must be finite and between 0 and 2".to_string(),
        ));
    }
    let table = Table {
        name: name.to_string(),
        descriptor: descriptor.clone(),
    };
    for occupied in table.storage_names() {
        if sql::table_exists(conn.db(), &occupied)? {
            return Err(Error::Sql(format!("table {occupied} already exists")));
        }
    }

    let mut created = Created::default();
    if let Err(err) = create_storage(conn, &table, &mut created) {
        drop_created(conn, &table, &created);
        return Err(err);
    }
    Ok(table)
}

/// Storage objects a `create_table` call has created so far.
#[derive(Default)]
struct Created {
    documents: bool,
    chunk_rows: bool,
    meta: bool,
    insert_trigger: bool,
    update_trigger: bool,
    delete_trigger: bool,
    vec: bool,
    fts: bool,
}

fn create_storage(conn: &Connection, table: &Table, created: &mut Created) -> Result<(), Error> {
    let descriptor = table.descriptor();
    crate::vec::ensure(conn.db())?;
    let documents = quote_ident(&table.documents_table());
    let chunk_rows = quote_ident(&table.chunk_rows_table());
    let meta = quote_ident(&table.meta_table());
    let vec_table = quote_ident(&table.vec_table());
    let fts = quote_ident(&table.fts_table());

    sql::exec(
        conn.db(),
        &format!(
            "CREATE TABLE {documents} (
                doc_id INTEGER PRIMARY KEY AUTOINCREMENT,
                source TEXT NOT NULL,
                text TEXT NOT NULL,
                format TEXT NOT NULL,
                hash TEXT NOT NULL
            )"
        ),
    )?;
    created.documents = true;
    sql::exec(
        conn.db(),
        &format!(
            "CREATE TABLE {chunk_rows} (
                chunk_id INTEGER PRIMARY KEY AUTOINCREMENT,
                doc_id INTEGER NOT NULL,
                start INTEGER NOT NULL,
                end INTEGER NOT NULL,
                heading_path TEXT NOT NULL,
                text TEXT NOT NULL,
                meta_json TEXT
            )"
        ),
    )?;
    created.chunk_rows = true;
    sql::exec(
        conn.db(),
        &format!(
            "CREATE TABLE {meta} (
                model_id TEXT NOT NULL,
                dimension INTEGER NOT NULL,
                cosine_cutoff REAL NOT NULL
            )"
        ),
    )?;
    created.meta = true;
    let insert = Stmt::prepare(
        conn.db(),
        &format!("INSERT INTO {meta} (model_id, dimension, cosine_cutoff) VALUES (?1, ?2, ?3)"),
    )?;
    insert.bind_text(1, descriptor.id())?;
    insert.bind_i64(2, descriptor.dimension() as i64)?;
    insert.bind_double(3, descriptor.cosine_cutoff())?;
    insert.step()?;

    // The descriptor is immutable after creation (REQ-130): the database
    // refuses to insert another descriptor row, update it or delete it.
    sql::exec(
        conn.db(),
        &format!(
            "CREATE TRIGGER {trigger} BEFORE INSERT ON {meta}
             WHEN (SELECT count(*) FROM {meta}) >= 1
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = quote_ident(&format!("{}_meta_immutable_insert", table.name())),
        ),
    )?;
    created.insert_trigger = true;
    sql::exec(
        conn.db(),
        &format!(
            "CREATE TRIGGER {trigger} BEFORE UPDATE ON {meta}
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = quote_ident(&format!("{}_meta_immutable_update", table.name())),
        ),
    )?;
    created.update_trigger = true;
    sql::exec(
        conn.db(),
        &format!(
            "CREATE TRIGGER {trigger} BEFORE DELETE ON {meta}
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = quote_ident(&format!("{}_meta_immutable_delete", table.name())),
        ),
    )?;
    created.delete_trigger = true;

    sql::exec(
        conn.db(),
        &format!(
            "CREATE VIRTUAL TABLE {vec_table} USING vec0(embedding float[{}] distance_metric=cosine)",
            descriptor.dimension(),
        ),
    )?;
    created.vec = true;
    sql::exec(
        conn.db(),
        &format!(
            "CREATE VIRTUAL TABLE {fts} USING fts5(text, tokenize = 'unicode61', content='', contentless_delete=1)"
        ),
    )?;
    created.fts = true;
    Ok(())
}

/// Remove the objects a failed `create_table` call created. Only objects this
/// call created are dropped; a pre-existing object with a colliding name stays.
fn drop_created(conn: &Connection, table: &Table, created: &Created) {
    if created.fts {
        let _ = sql::exec(
            conn.db(),
            &format!("DROP TABLE IF EXISTS {}", quote_ident(&table.fts_table())),
        );
    }
    if created.vec {
        let _ = sql::exec(
            conn.db(),
            &format!("DROP TABLE IF EXISTS {}", quote_ident(&table.vec_table())),
        );
    }
    if created.delete_trigger {
        let _ = sql::exec(
            conn.db(),
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                quote_ident(&format!("{}_meta_immutable_delete", table.name()))
            ),
        );
    }
    if created.update_trigger {
        let _ = sql::exec(
            conn.db(),
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                quote_ident(&format!("{}_meta_immutable_update", table.name()))
            ),
        );
    }
    if created.insert_trigger {
        let _ = sql::exec(
            conn.db(),
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                quote_ident(&format!("{}_meta_immutable_insert", table.name()))
            ),
        );
    }
    if created.meta {
        let _ = sql::exec(
            conn.db(),
            &format!("DROP TABLE IF EXISTS {}", quote_ident(&table.meta_table())),
        );
    }
    if created.chunk_rows {
        let _ = sql::exec(
            conn.db(),
            &format!(
                "DROP TABLE IF EXISTS {}",
                quote_ident(&table.chunk_rows_table())
            ),
        );
    }
    if created.documents {
        let _ = sql::exec(
            conn.db(),
            &format!(
                "DROP TABLE IF EXISTS {}",
                quote_ident(&table.documents_table())
            ),
        );
    }
}

/// Read an existing Table's descriptor from `<name>_meta`.
pub fn open_table(conn: &Connection, name: &str) -> Result<Table, Error> {
    let meta = quote_ident(&format!("{name}_meta"));
    if !sql::table_exists(conn.db(), &format!("{name}_meta"))? {
        return Err(Error::TableMissing(name.to_string()));
    }
    let stmt = Stmt::prepare(
        conn.db(),
        &format!("SELECT model_id, dimension, cosine_cutoff FROM {meta} LIMIT 1"),
    )?;
    if !stmt.step()? {
        return Err(Error::TableMissing(name.to_string()));
    }
    let id = stmt
        .column_text(0)
        .ok_or_else(|| Error::Sql("model id is NULL".to_string()))?;
    let dimension = stmt.column_i64(1).max(0) as usize;
    let cutoff = stmt
        .column_double(2)
        .ok_or_else(|| Error::Sql("cosine cutoff is NULL".to_string()))?;
    Ok(Table {
        name: name.to_string(),
        descriptor: ModelDescriptor::new(id, dimension, cutoff),
    })
}

/// Drop a Table's storage tables and metadata.
pub fn drop_table(conn: &Connection, name: &str) -> Result<(), Error> {
    let table = Table {
        name: name.to_string(),
        descriptor: ModelDescriptor::new("", 0, 0.0),
    };
    for storage in [
        table.fts_table(),
        table.vec_table(),
        table.chunk_rows_table(),
        table.documents_table(),
        table.meta_table(),
    ] {
        sql::exec(
            conn.db(),
            &format!("DROP TABLE IF EXISTS {}", quote_ident(&storage)),
        )?;
    }
    Ok(())
}
