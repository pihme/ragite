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

    /// Prepare `sql` on this connection (safe: the host validated the handle
    /// when it built this [`Connection`]).
    pub(crate) fn prepare(&self, sql: &str) -> Result<Stmt, Error> {
        unsafe { Stmt::prepare(self.db, sql) }
    }

    /// Run a statement that returns no rows (or whose rows are ignored).
    pub(crate) fn exec(&self, sql: &str) -> Result<(), Error> {
        unsafe { sql::exec(self.db, sql) }
    }

    /// True when `name` is a table or view in `schema`.
    pub(crate) fn table_exists(&self, schema: Option<&str>, name: &str) -> Result<bool, Error> {
        unsafe { sql::table_exists_in(self.db, schema, name) }
    }
}

/// The storage-object names of one Table, prefixed by the Table name (REQ-139).
///
/// This is the single source of truth for the shadow-table naming scheme. The
/// library's write and search path and the SQLite extension's virtual table
/// both derive their names from here. `documents`, `chunk_rows`, `meta`, `vec`
/// and `fts` are the ordinary storage tables; `chunks` is the read-only
/// companion the extension exposes on top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    schema: Option<String>,
    name: String,
}

impl Storage {
    /// Names for a Table in `schema` (`None` is the connection's `main` schema).
    pub fn new(schema: Option<&str>, name: &str) -> Self {
        Self {
            schema: schema.map(str::to_string),
            name: name.to_string(),
        }
    }

    /// The Document table name, without a schema prefix.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The schema the storage tables live in, or `None` for `main`.
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }

    /// The ordinary Document table, `<name>_documents`.
    pub fn documents(&self) -> String {
        format!("{}_documents", self.name)
    }

    /// The ordinary Chunk table, `<name>_chunk_rows`.
    pub fn chunk_rows(&self) -> String {
        format!("{}_chunk_rows", self.name)
    }

    /// The model-descriptor table, `<name>_meta`.
    pub fn meta(&self) -> String {
        format!("{}_meta", self.name)
    }

    /// The sqlite-vec table, `<name>_vec`.
    pub fn vec(&self) -> String {
        format!("{}_vec", self.name)
    }

    /// The FTS5 table, `<name>_fts`.
    pub fn fts(&self) -> String {
        format!("{}_fts", self.name)
    }

    /// The read-only companion, `<name>_chunks`.
    pub fn chunks(&self) -> String {
        format!("{}_chunks", self.name)
    }

    /// A quoted storage name, schema-qualified when the Table has a schema.
    pub fn qualified(&self, bare: &str) -> String {
        match self.schema.as_deref() {
            Some(schema) => format!("{}.{}", quote_ident(schema), quote_ident(bare)),
            None => quote_ident(bare),
        }
    }

    /// The quoted bare FTS name used by `MATCH` and `bm25` (never qualified).
    pub fn fts_match(&self) -> String {
        quote_ident(&self.fts())
    }

    /// All bare names in creation order, for collision checks before a create.
    pub fn bare_names(&self) -> [String; 6] {
        let [documents, chunk_rows, meta, vec, fts] = self.storage_tables();
        [self.chunks(), documents, chunk_rows, meta, vec, fts]
    }

    /// The five ordinary storage tables, in creation order (REQ-139). The
    /// read-only `chunks` companion is the extension's and not among these.
    pub fn storage_tables(&self) -> [String; 5] {
        [
            self.documents(),
            self.chunk_rows(),
            self.meta(),
            self.vec(),
            self.fts(),
        ]
    }
}

/// A Table whose ordinary storage tables live in the host's database.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    storage: Storage,
    descriptor: ModelDescriptor,
}

impl Table {
    /// The Document table name, without a schema prefix.
    pub fn name(&self) -> &str {
        self.storage.name()
    }

    /// The schema the storage tables live in, or `None` for `main`.
    pub fn schema(&self) -> Option<&str> {
        self.storage.schema()
    }

    /// The Table's immutable model descriptor (REQ-130).
    pub fn descriptor(&self) -> &ModelDescriptor {
        &self.descriptor
    }

    /// The storage-object names of this Table (single source of truth).
    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The ordinary Document table, `<name>_documents`.
    pub fn documents_table(&self) -> String {
        self.storage.documents()
    }

    /// The ordinary Chunk table, `<name>_chunk_rows`.
    pub fn chunk_rows_table(&self) -> String {
        self.storage.chunk_rows()
    }

    /// The model-descriptor table, `<name>_meta`.
    pub fn meta_table(&self) -> String {
        self.storage.meta()
    }

    /// The sqlite-vec table, `<name>_vec`.
    pub fn vec_table(&self) -> String {
        self.storage.vec()
    }

    /// The FTS5 table, `<name>_fts`.
    pub fn fts_table(&self) -> String {
        self.storage.fts()
    }

    /// The read-only companion, `<name>_chunks`.
    pub fn chunks_table(&self) -> String {
        self.storage.chunks()
    }

    /// A quoted storage name, schema-qualified when the Table has a schema.
    pub fn qualified(&self, bare: &str) -> String {
        self.storage.qualified(bare)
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
    create_table_in(conn, None, name, descriptor)
}

/// Create a Table in a specific SQLite schema.
///
/// `schema` is `None` for the connection's `main` schema. The SQLite extension
/// passes `temp` or an attached schema here; a host that attaches databases may
/// do the same.
pub fn create_table_in(
    conn: &Connection,
    schema: Option<&str>,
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
        storage: Storage::new(schema, name),
        descriptor: descriptor.clone(),
    };
    for occupied in table.storage().storage_tables() {
        if conn.table_exists( table.schema(), &occupied)? {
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
    let documents = table.qualified(&table.documents_table());
    let chunk_rows = table.qualified(&table.chunk_rows_table());
    let meta = table.qualified(&table.meta_table());
    let vec_table = table.qualified(&table.vec_table());
    let fts = table.qualified(&table.fts_table());

    conn.exec(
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
    conn.exec(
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
    conn.exec(
        &format!(
            "CREATE TABLE {meta} (
                model_id TEXT NOT NULL,
                dimension INTEGER NOT NULL,
                cosine_cutoff REAL NOT NULL
            )"
        ),
    )?;
    created.meta = true;
    let insert = conn.prepare(
        &format!("INSERT INTO {meta} (model_id, dimension, cosine_cutoff) VALUES (?1, ?2, ?3)"),
    )?;
    insert.bind_text(1, descriptor.id())?;
    insert.bind_i64(2, descriptor.dimension() as i64)?;
    insert.bind_double(3, descriptor.cosine_cutoff())?;
    insert.step()?;

    // The descriptor is immutable after creation (REQ-130): the database
    // refuses to insert another descriptor row, update it or delete it.
    conn.exec(
        &format!(
            "CREATE TRIGGER {trigger} BEFORE INSERT ON {meta}
             WHEN (SELECT count(*) FROM {meta_bare}) >= 1
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = table.qualified(&format!("{}_meta_immutable_insert", table.name())),
            meta_bare = quote_ident(&table.meta_table()),
        ),
    )?;
    created.insert_trigger = true;
    conn.exec(
        &format!(
            "CREATE TRIGGER {trigger} BEFORE UPDATE ON {meta}
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = table.qualified(&format!("{}_meta_immutable_update", table.name())),
        ),
    )?;
    created.update_trigger = true;
    conn.exec(
        &format!(
            "CREATE TRIGGER {trigger} BEFORE DELETE ON {meta}
             BEGIN SELECT RAISE(ABORT, 'table metadata is immutable'); END",
            trigger = table.qualified(&format!("{}_meta_immutable_delete", table.name())),
        ),
    )?;
    created.delete_trigger = true;

    conn.exec(
        &format!(
            "CREATE VIRTUAL TABLE {vec_table} USING vec0(embedding float[{}] distance_metric=cosine)",
            descriptor.dimension(),
        ),
    )?;
    created.vec = true;
    conn.exec(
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
        let _ = conn.exec(
            &format!("DROP TABLE IF EXISTS {}", table.qualified(&table.fts_table())),
        );
    }
    if created.vec {
        let _ = conn.exec(
            &format!("DROP TABLE IF EXISTS {}", table.qualified(&table.vec_table())),
        );
    }
    if created.delete_trigger {
        let _ = conn.exec(
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                table.qualified(&format!("{}_meta_immutable_delete", table.name()))
            ),
        );
    }
    if created.update_trigger {
        let _ = conn.exec(
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                table.qualified(&format!("{}_meta_immutable_update", table.name()))
            ),
        );
    }
    if created.insert_trigger {
        let _ = conn.exec(
            &format!(
                "DROP TRIGGER IF EXISTS {}",
                table.qualified(&format!("{}_meta_immutable_insert", table.name()))
            ),
        );
    }
    if created.meta {
        let _ = conn.exec(
            &format!(
                "DROP TABLE IF EXISTS {}",
                table.qualified(&table.meta_table())
            ),
        );
    }
    if created.chunk_rows {
        let _ = conn.exec(
            &format!(
                "DROP TABLE IF EXISTS {}",
                table.qualified(&table.chunk_rows_table())
            ),
        );
    }
    if created.documents {
        let _ = conn.exec(
            &format!(
                "DROP TABLE IF EXISTS {}",
                table.qualified(&table.documents_table())
            ),
        );
    }
}

/// Read an existing Table's descriptor from `<name>_meta`.
pub fn open_table(conn: &Connection, name: &str) -> Result<Table, Error> {
    open_table_in(conn, None, name)
}

/// Read an existing Table's descriptor from `<schema>.<name>_meta`.
///
/// A RAGite 1.1 table has `<name>_model` instead of `<name>_meta`. Opening it
/// returns [`Error::LegacySchema`] and does not change the database.
pub fn open_table_in(conn: &Connection, schema: Option<&str>, name: &str) -> Result<Table, Error> {
    let meta_name = format!("{name}_meta");
    if !conn.table_exists(schema, &meta_name)? {
        if legacy_v1_table(conn, schema, name)? {
            return Err(Error::LegacySchema(name.to_string()));
        }
        return Err(Error::TableMissing(name.to_string()));
    }
    let table = Table {
        storage: Storage::new(schema, name),
        descriptor: ModelDescriptor::new("", 0, 0.0),
    };
    let meta = table.qualified(&table.meta_table());
    let stmt = conn.prepare(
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
        storage: Storage::new(schema, name),
        descriptor: ModelDescriptor::new(id, dimension, cutoff),
    })
}

/// True for a RAGite 1.1 table, which 2.0 cannot open.
///
/// `ragite/v1.1.10` stored the model id in `<name>_model.technical_id` and did
/// not create `<name>_meta`. The document and chunk tables must be that
/// release's columns too, so an empty database or an unrelated table that
/// only shares a name is not reported as 1.1.
fn legacy_v1_table(conn: &Connection, schema: Option<&str>, name: &str) -> Result<bool, Error> {
    if !table_has_columns(conn, schema, &format!("{name}_model"), &["technical_id"])? {
        return Ok(false);
    }
    if !table_has_columns(
        conn,
        schema,
        &format!("{name}_documents"),
        &["doc_id", "source", "text", "format", "hash"],
    )? {
        return Ok(false);
    }
    table_has_columns(
        conn,
        schema,
        &format!("{name}_chunk_rows"),
        &[
            "chunk_id",
            "doc_id",
            "start",
            "end",
            "heading_path",
            "text",
            "meta_json",
        ],
    )
}

/// True when `table` exists and has every name in `columns`.
fn table_has_columns(
    conn: &Connection,
    schema: Option<&str>,
    table: &str,
    columns: &[&str],
) -> Result<bool, Error> {
    let stmt = conn.prepare("SELECT name FROM pragma_table_info(?1, ?2)")?;
    stmt.bind_text(1, table)?;
    stmt.bind_text(2, schema.unwrap_or("main"))?;
    let mut present = Vec::new();
    while stmt.step()? {
        if let Some(column) = stmt.column_text(0) {
            present.push(column.to_ascii_lowercase());
        }
    }
    Ok(columns
        .iter()
        .all(|column| present.iter().any(|name| name == column)))
}

/// Drop a Table's storage tables and metadata.
pub fn drop_table(conn: &Connection, name: &str) -> Result<(), Error> {
    drop_table_in(conn, None, name)
}

/// Drop a Table's storage tables and metadata in a specific schema.
///
/// `<name>_model` is the RAGite 1.1 descriptor table. A 2.0 table has no such
/// table; `IF EXISTS` makes the extra drop a no-op there. The virtual tables
/// themselves are removed by `DROP TABLE` in SQLite, which calls this for the
/// shadows.
pub fn drop_table_in(conn: &Connection, schema: Option<&str>, name: &str) -> Result<(), Error> {
    let table = Table {
        storage: Storage::new(schema, name),
        descriptor: ModelDescriptor::new("", 0, 0.0),
    };
    let model = format!("{name}_model");
    for storage in [
        table.fts_table(),
        table.vec_table(),
        table.chunk_rows_table(),
        table.documents_table(),
        table.meta_table(),
        model,
    ] {
        conn.exec(
            &format!("DROP TABLE IF EXISTS {}", table.qualified(&storage)),
        )?;
    }
    Ok(())
}
