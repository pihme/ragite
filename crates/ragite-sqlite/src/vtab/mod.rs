//! Virtual tables `ragite` (documents) and the read-only companion `<name>_chunks`.

use std::collections::HashSet;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{LazyLock, Mutex, OnceLock};

use libsqlite3_sys::{
    SQLITE_ERROR, SQLITE_FLOAT, SQLITE_INDEX_CONSTRAINT_EQ, SQLITE_INDEX_CONSTRAINT_MATCH,
    SQLITE_INDEX_SCAN_UNIQUE, SQLITE_INTEGER, SQLITE_NULL, SQLITE_OK, SQLITE_TEXT,
    SQLITE_TRANSIENT, sqlite3, sqlite3_declare_vtab, sqlite3_free, sqlite3_index_info,
    sqlite3_module, sqlite3_value, sqlite3_value_bytes, sqlite3_value_int64, sqlite3_value_text,
    sqlite3_value_type, sqlite3_vtab, sqlite3_vtab_cursor,
};
use ragite::{
    Chunk, ChunkContext, ChunkInput, Connection, Document, Embedder, ModelDescriptor, Role,
    embedding_text,
};
use ragite_embedding::EmbedError;

use crate::sql::{self, Stmt};

mod search;
mod shadows;

const DOC_COLUMNS: &str =
    "doc_id INTEGER, text TEXT, source TEXT, format TEXT, hash TEXT, score REAL";
const CHUNK_COLUMNS: &str = "chunk TEXT, doc_id INTEGER, source TEXT, start INTEGER, end INTEGER, heading_path TEXT, meta_json TEXT, score REAL";

unsafe extern "C" {
    fn ragite_vtab_in(info: *mut sqlite3_index_info, i_cons: c_int, handle: c_int) -> c_int;
}

const IDX_SCAN: c_int = 0;
const IDX_MATCH: c_int = 1;
const IDX_ROWID: c_int = 2;

const COL_DOC_ID: c_int = 0;
const COL_TEXT: c_int = 1;
const COL_SOURCE: c_int = 2;
const COL_FORMAT: c_int = 3;
const COL_HASH: c_int = 4;
const COL_SCORE: c_int = 5;

const COL_CHUNK: c_int = 0;
const COL_C_DOC: c_int = 1;
const COL_C_SOURCE: c_int = 2;
const COL_START: c_int = 3;
const COL_END: c_int = 4;
const COL_PATH: c_int = 5;
const COL_META: c_int = 6;
const COL_C_SCORE: c_int = 7;

static ALLOW_DROP: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
/// Set only around the companion `CREATE` issued by `shadows::create_storage`.
static ALLOW_CREATE: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
/// Set while `xDestroy` of a legacy companion is dropping the parent. The
/// parent's destroy must not `DROP` the companion again.
pub(super) static DROPPING_COMPANION: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn module() -> &'static sqlite3_module {
    static MODULE: OnceLock<sqlite3_module> = OnceLock::new();
    MODULE.get_or_init(|| {
        let mut module: sqlite3_module = unsafe { mem::zeroed() };
        module.iVersion = 2;
        module.xCreate = Some(vtab_create);
        module.xConnect = Some(vtab_connect);
        module.xBestIndex = Some(vtab_best_index);
        module.xDisconnect = Some(vtab_disconnect);
        module.xDestroy = Some(vtab_destroy);
        module.xOpen = Some(vtab_open);
        module.xClose = Some(vtab_close);
        module.xFilter = Some(vtab_filter);
        module.xNext = Some(vtab_next);
        module.xEof = Some(vtab_eof);
        module.xColumn = Some(vtab_column);
        module.xRowid = Some(vtab_rowid);
        module.xUpdate = Some(vtab_update);
        // A null xRename lets SQLite rename the schema row and leave the
        // shadow tables under the old name. Refusing keeps both names put.
        module.xRename = Some(vtab_rename);
        module
    })
}

#[repr(C)]
struct Vtab {
    base: sqlite3_vtab,
    db: *mut sqlite3,
    schema: String,
    doc_name: String,
    chunks: bool,
    /// RAGite 1.1 storage. Connect succeeds so `DROP TABLE` can run; reads and
    /// writes still fail with the upgrade error.
    legacy: bool,
}

#[repr(C)]
struct Cursor {
    base: sqlite3_vtab_cursor,
    rows: Vec<Row>,
    index: usize,
}

enum Row {
    Doc {
        doc_id: i64,
        text: String,
        source: String,
        format: String,
        hash: String,
        score: Option<f64>,
    },
    Chunk {
        chunk_id: i64,
        doc_id: i64,
        source: String,
        start: i64,
        end: i64,
        heading_path: String,
        text: String,
        meta_json: Option<String>,
        score: Option<f64>,
    },
}

/// `name MATCH ?` resolves only when a column is named `name`. The column is hidden.
fn declared_schema(chunks: bool, vtab_name: &str) -> String {
    let hidden = sql::quote_ident(vtab_name);
    let columns = if chunks { CHUNK_COLUMNS } else { DOC_COLUMNS };
    format!("CREATE TABLE x({columns}, {hidden} HIDDEN)")
}

fn drop_key(schema: &str, name: &str) -> String {
    format!("{schema}.{name}")
}

fn guard(default: c_int, f: impl FnOnce() -> c_int + std::panic::UnwindSafe) -> c_int {
    match catch_unwind(f) {
        Ok(rc) => rc,
        Err(_) => default,
    }
}

unsafe extern "C" fn vtab_create(
    db: *mut sqlite3,
    _aux: *mut c_void,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
    pz_err: *mut *mut c_char,
) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| unsafe {
            match create(db, argc, argv, pp_vtab) {
                Ok(()) => SQLITE_OK,
                Err(msg) => {
                    if !pz_err.is_null() {
                        *pz_err = sql::alloc_text(&msg);
                    }
                    SQLITE_ERROR
                }
            }
        }),
    )
}

unsafe extern "C" fn vtab_connect(
    db: *mut sqlite3,
    _aux: *mut c_void,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
    pz_err: *mut *mut c_char,
) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| unsafe {
            match connect(db, argc, argv, pp_vtab) {
                Ok(()) => SQLITE_OK,
                Err(msg) => {
                    if !pz_err.is_null() {
                        *pz_err = sql::alloc_text(&msg);
                    }
                    SQLITE_ERROR
                }
            }
        }),
    )
}

unsafe fn create(
    db: *mut sqlite3,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
) -> Result<(), String> {
    let args = read_args(argc, argv)?;
    if args.declared_companion || args.declared_parent {
        let key = drop_key(&args.schema, &args.vtab_name);
        let allowed = args.chunks
            && args.vtab_name == shadows::tables(&args.schema, &args.table).companion
            && ALLOW_CREATE.lock().expect("create set").contains(&key);
        if !allowed {
            let which = if args.declared_companion {
                "companion"
            } else {
                "parent"
            };
            return Err(format!("argument is not accepted: {which}"));
        }
    }
    if args.chunks {
        return unsafe { connect(db, argc, argv, pp_vtab) };
    }
    let descriptor = resolve_model(&args.model)?;
    require_builtin(&descriptor)?;
    for name in shadows::occupied_names(&args.table) {
        if sql::exists(db, &args.schema, &name)? {
            return Err(format!("name already exists: {name}"));
        }
    }
    if let Err(err) = shadows::create_storage(db, &args.schema, &args.table, &descriptor) {
        let _ = shadows::destroy_storage(db, &args.schema, &args.table);
        return Err(err);
    }
    if let Err(err) = unsafe { connect(db, argc, argv, pp_vtab) } {
        let _ = shadows::destroy_storage(db, &args.schema, &args.table);
        return Err(err);
    }
    Ok(())
}

/// Written on the companion `CREATE`. A later connection reads it from `sqlite_master`.
const COMPANION_MARKER: &str = "companion=1";

fn companion_create_sql(companion: &str, parent_literal: &str) -> String {
    format!(
        "CREATE VIRTUAL TABLE {companion} USING ragite({COMPANION_MARKER}, parent={parent_literal})"
    )
}

/// A stored `CREATE` is a Document table when it uses `ragite` and is not a companion.
/// `companion = 1` is the same marker with a space, which an older statement can hold.
pub(crate) fn is_document_vtab(sql: &str) -> bool {
    let lower = sql.to_ascii_lowercase();
    let ragite = lower.contains("using ragite") || lower.contains("using \"ragite\"");
    let companion = lower.contains(COMPANION_MARKER) || lower.contains("companion = 1");
    ragite && !companion
}

fn args_parent_literal(table: &str) -> String {
    format!("'{}'", table.replace('\'', "''"))
}

unsafe fn connect(
    db: *mut sqlite3,
    argc: c_int,
    argv: *const *const c_char,
    pp_vtab: *mut *mut sqlite3_vtab,
) -> Result<(), String> {
    let args = read_args(argc, argv)?;
    // A 1.1 virtual table has no `<name>_meta`. Connect still succeeds so
    // `DROP TABLE` can reach `xDestroy`. Reads and writes check `legacy`.
    let legacy = shadows::is_legacy_schema(db, &args.schema, &args.table)?;
    let schema_sql = declared_schema(args.chunks, &args.vtab_name);
    let c_schema =
        std::ffi::CString::new(schema_sql).map_err(|_| "table name contains a nul".to_string())?;
    let rc = unsafe { sqlite3_declare_vtab(db, c_schema.as_ptr()) };
    if rc != SQLITE_OK {
        return Err(sql::errmsg(db));
    }
    let vtab = Box::new(Vtab {
        base: unsafe { mem::zeroed() },
        db,
        schema: args.schema,
        doc_name: args.table,
        chunks: args.chunks,
        legacy,
    });
    unsafe {
        *pp_vtab = Box::into_raw(vtab).cast();
    }
    Ok(())
}

pub(crate) fn stored_technical_id(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<String, String> {
    shadows::stored_model_id(db, schema, table)
}

/// The descriptor stored in `<name>_meta` (REQ-130, REQ-139).
pub(crate) fn stored_descriptor(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<ModelDescriptor, String> {
    shadows::read_descriptor(db, schema, table)
}

/// The built-in model for a Table's stored descriptor (REQ-130, REQ-138).
///
/// The extension accepts only built-in models. A descriptor whose model code
/// is not in this build fails; `SELECT` of stored columns still works.
pub(crate) fn require_builtin(
    descriptor: &ModelDescriptor,
) -> Result<&'static dyn Embedder, String> {
    match ragite_models::embedder_for(descriptor.id()) {
        Some(Ok(embedder)) => {
            let builtin = embedder.descriptor();
            if builtin.dimension() != descriptor.dimension() {
                return Err(format!(
                    "model cannot be loaded: {} has dimension {}, table expects {}",
                    descriptor.id(),
                    builtin.dimension(),
                    descriptor.dimension()
                ));
            }
            Ok(embedder)
        }
        Some(Err(err)) => Err(model_error(&err)),
        None => Err(format!("model cannot be loaded: {}", descriptor.id())),
    }
}

fn model_error(err: &EmbedError) -> String {
    let message = err.message();
    if message.starts_with("model cannot be loaded") {
        message.to_string()
    } else {
        format!("model cannot be loaded: {message}")
    }
}

/// The stored descriptor, opened as a shared-engine Table in the vtab schema.
pub(crate) fn open_shared(
    db: *mut sqlite3,
    schema: &str,
    table: &str,
) -> Result<ragite::Table, String> {
    let conn = connection(db);
    ragite::open_table_in(&conn, Some(schema), table).map_err(|err| err.to_string())
}

pub(crate) fn connection(db: *mut sqlite3) -> Connection {
    unsafe { Connection::from_raw(db.cast()) }
}

struct Args {
    schema: String,
    /// Document table name. On the companion this is the parent, not `<name>_chunks`.
    table: String,
    /// Name SQLite created this virtual table under. `name MATCH` binds to it.
    vtab_name: String,
    chunks: bool,
    /// `companion` was present in the module arguments.
    declared_companion: bool,
    /// `parent` was present in the module arguments.
    declared_parent: bool,
    model: Option<String>,
}

fn read_args(argc: c_int, argv: *const *const c_char) -> Result<Args, String> {
    if argc < 3 {
        return Err("create is missing a table name".to_string());
    }
    let mut raw = Vec::new();
    for i in 0..argc {
        raw.push(unsafe { cstr_at(argv, i) });
    }
    let schema = raw[1].clone();
    let vtab_name = raw[2].clone();
    let mut table = vtab_name.clone();
    let mut chunks = false;
    let mut declared_companion = false;
    let mut declared_parent = false;
    let mut model = None;
    for arg in raw.iter().skip(3) {
        let Some((key, raw)) = split_arg(arg) else {
            return Err(format!("argument is not accepted: {arg}"));
        };
        match key {
            "companion" => {
                declared_companion = true;
                if unquote(raw) != "1" {
                    return Err(format!("argument is not accepted: {arg}"));
                }
                chunks = true;
            }
            "parent" => {
                declared_parent = true;
                let value = unquote(raw);
                if value.is_empty() {
                    return Err("parent table is empty".to_string());
                }
                table = value;
            }
            "model" => {
                if is_unquoted_null(raw) {
                    model = None;
                } else {
                    model = Some(unquote(raw));
                }
            }
            other => return Err(format!("argument is not accepted: {other}")),
        }
    }
    if schema.is_empty() || table.is_empty() {
        return Err("table name is empty".to_string());
    }
    Ok(Args {
        schema,
        table,
        vtab_name,
        chunks,
        declared_companion,
        declared_parent,
        model,
    })
}

fn resolve_model(model: &Option<String>) -> Result<ModelDescriptor, String> {
    let Some(value) = model else {
        return ragite_models::default_model()
            .ok_or_else(|| "no built-in model is compiled into this build".to_string());
    };
    accept_model_id(value)?;
    ragite_models::available_models()
        .into_iter()
        .find(|descriptor| descriptor.id() == value)
        .ok_or_else(|| format!("model cannot be loaded: {value}"))
}

pub(crate) fn accept_model_id(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("model is empty".to_string());
    }
    if value == "default" {
        return Err("model is not accepted: default".to_string());
    }
    if value.contains("://") || value.contains('/') || value.contains('\\') {
        return Err(format!("model is not accepted: {value}"));
    }
    let Some(descriptor) = ragite_models::available_models()
        .into_iter()
        .find(|descriptor| descriptor.id() == value)
    else {
        return Err(format!("model cannot be loaded: {value}"));
    };
    require_builtin(&descriptor)?;
    Ok(())
}

fn split_arg(arg: &str) -> Option<(&str, &str)> {
    let (key, value) = arg.split_once('=')?;
    Some((key.trim(), value.trim()))
}

fn unquote(value: &str) -> String {
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        let quote = bytes[0];
        if (quote == b'\'' || quote == b'"') && bytes[bytes.len() - 1] == quote {
            let inner = &value[1..value.len() - 1];
            return if quote == b'\'' {
                inner.replace("''", "'")
            } else {
                inner.replace("\"\"", "\"")
            };
        }
    }
    value.to_string()
}

fn is_unquoted_null(value: &str) -> bool {
    !value.starts_with('\'') && !value.starts_with('"') && value.eq_ignore_ascii_case("null")
}

unsafe fn cstr_at(argv: *const *const c_char, index: c_int) -> String {
    let ptr = unsafe { *argv.offset(index as isize) };
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
}

unsafe extern "C" fn vtab_best_index(
    vtab: *mut sqlite3_vtab,
    info: *mut sqlite3_index_info,
) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| unsafe { best_index(vtab, info) }),
    )
}

unsafe fn best_index(vtab: *mut sqlite3_vtab, info_ptr: *mut sqlite3_index_info) -> c_int {
    if info_ptr.is_null() {
        return SQLITE_ERROR;
    }
    if !vtab.is_null() {
        let table = unsafe { &*vtab.cast::<Vtab>() };
        if table.legacy {
            set_vtab_error(vtab, &shadows::legacy_message(&table.doc_name));
            return SQLITE_ERROR;
        }
    }
    let chunks = !vtab.is_null() && unsafe { (*vtab.cast::<Vtab>()).chunks };
    let info = unsafe { &mut *info_ptr };
    info.idxNum = IDX_SCAN;
    info.estimatedCost = 1_000_000.0;
    if info.nConstraint <= 0 || info.aConstraint.is_null() || info.aConstraintUsage.is_null() {
        return SQLITE_OK;
    }
    let n = info.nConstraint as usize;
    let constraints = unsafe { std::slice::from_raw_parts(info.aConstraint, n) };
    let usage = unsafe { std::slice::from_raw_parts_mut(info.aConstraintUsage, n) };
    let mut match_at = None;
    let mut rowid_at = None;
    for (index, constraint) in constraints.iter().enumerate() {
        if constraint.usable == 0 {
            continue;
        }
        if match_at.is_none() && constraint.op == SQLITE_INDEX_CONSTRAINT_MATCH as u8 {
            match_at = Some(index);
        }
        if rowid_at.is_none()
            && constraint.iColumn == -1
            && constraint.op == SQLITE_INDEX_CONSTRAINT_EQ as u8
        {
            rowid_at = Some(index);
        }
    }
    // SQLite cannot recheck MATCH. When it is usable, that search is the plan.
    if let Some(index) = match_at {
        usage[index].argvIndex = 1;
        usage[index].omit = 1;
        info.idxNum = IDX_MATCH;
        let surface = if chunks {
            search::Surface::Companion
        } else {
            search::Surface::Document
        };
        let mut offered = Vec::new();
        let mut offered_at = Vec::new();
        for (index, constraint) in constraints.iter().enumerate() {
            if constraint.usable == 0 || constraint.op != SQLITE_INDEX_CONSTRAINT_EQ as u8 {
                continue;
            }
            if !search::narrows(surface, constraint.iColumn) {
                continue;
            }
            let in_list = unsafe { ragite_vtab_in(info_ptr, index as c_int, -1) } != 0;
            offered_at.push(index);
            offered.push(search::UsableEq {
                column: constraint.iColumn,
                in_list,
            });
        }
        let plan = search::plan(surface, &offered);
        let mut argv_index = 2;
        for consumed in plan.consumed {
            let at = offered_at[consumed];
            if offered[consumed].in_list {
                unsafe { ragite_vtab_in(info_ptr, at as c_int, 1) };
            }
            usage[at].argvIndex = argv_index;
            usage[at].omit = 1;
            argv_index += 1;
        }
        info.estimatedCost = plan.estimated_cost;
        info.estimatedRows = plan.estimated_rows;
        if let Some(encoded) = plan.idx_str {
            let ptr = sql::alloc_text(&encoded);
            if ptr.is_null() {
                return SQLITE_ERROR;
            }
            info.idxStr = ptr;
            info.needToFreeIdxStr = 1;
        }
        return SQLITE_OK;
    }
    if let Some(index) = rowid_at {
        usage[index].argvIndex = 1;
        // sqlite3_value_int64 truncates a non-integral value. Leaving the
        // constraint in place lets SQLite reject 2.5 and '2.5' the same way
        // a rowid table does, while 2.0 and '2' still match (REQ-96).
        usage[index].omit = 0;
        info.idxNum = IDX_ROWID;
        info.idxStr = c"rowid".as_ptr().cast_mut();
        info.needToFreeIdxStr = 0;
        info.estimatedCost = 1.0;
        info.estimatedRows = 1;
        info.idxFlags = SQLITE_INDEX_SCAN_UNIQUE;
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_disconnect(vtab: *mut sqlite3_vtab) -> c_int {
    if !vtab.is_null() {
        unsafe {
            drop(Box::from_raw(vtab.cast::<Vtab>()));
        }
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_destroy(vtab: *mut sqlite3_vtab) -> c_int {
    guard(SQLITE_ERROR, AssertUnwindSafe(|| unsafe { destroy(vtab) }))
}

unsafe fn destroy(vtab: *mut sqlite3_vtab) -> c_int {
    let table = unsafe { &*vtab.cast::<Vtab>() };
    if table.chunks {
        let companion = shadows::tables(&table.schema, &table.doc_name).companion;
        let key = drop_key(&table.schema, &companion);
        let allowed = ALLOW_DROP.lock().expect("drop set").remove(&key);
        if allowed {
            unsafe {
                drop(Box::from_raw(vtab.cast::<Vtab>()));
            }
            return SQLITE_OK;
        }
        if table.legacy {
            let schema = table.schema.clone();
            let name = table.doc_name.clone();
            let db = table.db;
            // Drop the parent first. Its xDestroy removes the shadows, and
            // it must not DROP this companion while that destroy is running.
            // A failed parent drop leaves the stored rows in place.
            DROPPING_COMPANION
                .lock()
                .expect("dropping set")
                .insert(key.clone());
            let dropped = (|| {
                let parent = ragite::Storage::new(Some(&schema), &name).qualified(&name);
                if sql::exists(db, &schema, &name)? {
                    sql::exec(db, &format!("DROP TABLE IF EXISTS {parent}"))?;
                    if sql::exists(db, &schema, &format!("{name}_documents"))?
                        || sql::exists(db, &schema, &format!("{name}_model"))?
                    {
                        shadows::destroy_storage(db, &schema, &name)?;
                    }
                    Ok(())
                } else {
                    shadows::destroy_storage(db, &schema, &name)
                }
            })();
            DROPPING_COMPANION
                .lock()
                .expect("dropping set")
                .remove(&key);
            if let Err(err) = dropped {
                set_vtab_error(vtab, &format!("drop failed: {err}"));
                return SQLITE_ERROR;
            }
            unsafe {
                drop(Box::from_raw(vtab.cast::<Vtab>()));
            }
            return SQLITE_OK;
        }
        // DROP reports SQLite's generic error. xDestroy's zErrMsg is not copied.
        set_vtab_error(vtab, &format!("cannot drop companion table: {companion}"));
        return SQLITE_ERROR;
    }
    let schema = table.schema.clone();
    let name = table.doc_name.clone();
    let db = table.db;
    if let Err(err) = shadows::destroy_storage(db, &schema, &name) {
        set_vtab_error(vtab, &format!("drop failed: {err}"));
        return SQLITE_ERROR;
    }
    unsafe {
        drop(Box::from_raw(vtab.cast::<Vtab>()));
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_rename(vtab: *mut sqlite3_vtab, _new_name: *const c_char) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| {
            set_vtab_error(vtab, "rename is not accepted");
            SQLITE_ERROR
        }),
    )
}

fn set_vtab_error(vtab: *mut sqlite3_vtab, msg: &str) {
    unsafe {
        if !(*vtab).zErrMsg.is_null() {
            sqlite3_free((*vtab).zErrMsg.cast());
        }
        (*vtab).zErrMsg = sql::alloc_text(msg);
    }
}

unsafe extern "C" fn vtab_open(
    vtab: *mut sqlite3_vtab,
    pp_cursor: *mut *mut sqlite3_vtab_cursor,
) -> c_int {
    let cursor = Box::new(Cursor {
        base: unsafe { mem::zeroed() },
        rows: Vec::new(),
        index: 0,
    });
    unsafe {
        let raw = Box::into_raw(cursor);
        (*raw).base.pVtab = vtab;
        *pp_cursor = raw.cast();
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_close(cursor: *mut sqlite3_vtab_cursor) -> c_int {
    if !cursor.is_null() {
        unsafe {
            drop(Box::from_raw(cursor.cast::<Cursor>()));
        }
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_filter(
    cursor: *mut sqlite3_vtab_cursor,
    idx_num: c_int,
    idx_str: *const c_char,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| unsafe { filter(cursor, idx_num, idx_str, argc, argv) }),
    )
}

unsafe fn filter(
    cursor: *mut sqlite3_vtab_cursor,
    idx_num: c_int,
    idx_str: *const c_char,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
) -> c_int {
    let cursor = unsafe { &mut *cursor.cast::<Cursor>() };
    let vtab = unsafe { &*cursor.base.pVtab.cast::<Vtab>() };
    if vtab.legacy {
        set_vtab_error(cursor.base.pVtab, &shadows::legacy_message(&vtab.doc_name));
        return SQLITE_ERROR;
    }
    let loaded = if idx_num == IDX_MATCH {
        let query = if argc > 0 && !argv.is_null() {
            value_text(unsafe { *argv }).unwrap_or_default()
        } else {
            String::new()
        };
        let surface = if vtab.chunks {
            search::Surface::Companion
        } else {
            search::Surface::Document
        };
        search::rows(
            vtab.db,
            &vtab.schema,
            &vtab.doc_name,
            surface,
            &query,
            idx_str,
            argc,
            argv,
        )
    } else if idx_num == IDX_ROWID {
        match unsafe { rowid_argument(argc, argv) } {
            Some(rowid) => load_row(vtab, rowid),
            None => Ok(Vec::new()),
        }
    } else {
        load_rows(vtab)
    };
    match loaded {
        Ok(rows) => {
            cursor.rows = rows;
            cursor.index = 0;
            SQLITE_OK
        }
        Err(err) => {
            set_vtab_error(cursor.base.pVtab, &err);
            SQLITE_ERROR
        }
    }
}

fn load_rows(vtab: &Vtab) -> Result<Vec<Row>, String> {
    if vtab.chunks {
        shadows::scan_chunks(vtab.db, &vtab.schema, &vtab.doc_name)
    } else {
        shadows::scan_documents(vtab.db, &vtab.schema, &vtab.doc_name)
    }
}

unsafe fn rowid_argument(argc: c_int, argv: *mut *mut sqlite3_value) -> Option<i64> {
    if argc < 1 || argv.is_null() {
        return None;
    }
    let value = unsafe { *argv };
    if value.is_null() || unsafe { sqlite3_value_type(value) } == SQLITE_NULL {
        return None;
    }
    Some(unsafe { sqlite3_value_int64(value) })
}

fn load_row(vtab: &Vtab, rowid: i64) -> Result<Vec<Row>, String> {
    if vtab.chunks {
        shadows::chunk_by_id(vtab.db, &vtab.schema, &vtab.doc_name, rowid)
    } else {
        shadows::document_by_id(vtab.db, &vtab.schema, &vtab.doc_name, rowid)
    }
}

unsafe extern "C" fn vtab_next(cursor: *mut sqlite3_vtab_cursor) -> c_int {
    let cursor = unsafe { &mut *cursor.cast::<Cursor>() };
    cursor.index += 1;
    SQLITE_OK
}

unsafe extern "C" fn vtab_eof(cursor: *mut sqlite3_vtab_cursor) -> c_int {
    let cursor = unsafe { &*cursor.cast::<Cursor>() };
    i32::from(cursor.index >= cursor.rows.len())
}

unsafe extern "C" fn vtab_column(
    cursor: *mut sqlite3_vtab_cursor,
    ctx: *mut libsqlite3_sys::sqlite3_context,
    col: c_int,
) -> c_int {
    let cursor = unsafe { &*cursor.cast::<Cursor>() };
    let Some(row) = cursor.rows.get(cursor.index) else {
        return SQLITE_ERROR;
    };
    match row {
        Row::Doc {
            doc_id,
            text,
            source,
            format,
            hash,
            score,
        } => match col {
            COL_DOC_ID => result_i64(ctx, *doc_id),
            COL_TEXT => result_text(ctx, text),
            COL_SOURCE => result_text(ctx, source),
            COL_FORMAT => result_text(ctx, format),
            COL_HASH => result_text(ctx, hash),
            COL_SCORE => result_score(ctx, *score),
            _ => result_null(ctx),
        },
        Row::Chunk {
            doc_id,
            source,
            start,
            end,
            heading_path,
            text,
            meta_json,
            score,
            ..
        } => match col {
            COL_CHUNK => result_text(ctx, text),
            COL_C_DOC => result_i64(ctx, *doc_id),
            COL_C_SOURCE => result_text(ctx, source),
            COL_START => result_i64(ctx, *start),
            COL_END => result_i64(ctx, *end),
            COL_PATH => result_text(ctx, heading_path),
            COL_META => {
                if let Some(meta) = meta_json {
                    result_text(ctx, meta)
                } else {
                    result_null(ctx)
                }
            }
            COL_C_SCORE => result_score(ctx, *score),
            _ => result_null(ctx),
        },
    }
}

unsafe extern "C" fn vtab_rowid(cursor: *mut sqlite3_vtab_cursor, p_rowid: *mut i64) -> c_int {
    let cursor = unsafe { &*cursor.cast::<Cursor>() };
    let Some(row) = cursor.rows.get(cursor.index) else {
        return SQLITE_ERROR;
    };
    unsafe {
        *p_rowid = match row {
            Row::Doc { doc_id, .. } => *doc_id,
            Row::Chunk { chunk_id, .. } => *chunk_id,
        };
    }
    SQLITE_OK
}

fn result_null(ctx: *mut libsqlite3_sys::sqlite3_context) -> c_int {
    unsafe { libsqlite3_sys::sqlite3_result_null(ctx) };
    SQLITE_OK
}

fn result_i64(ctx: *mut libsqlite3_sys::sqlite3_context, value: i64) -> c_int {
    unsafe { libsqlite3_sys::sqlite3_result_int64(ctx, value) };
    SQLITE_OK
}

fn result_f64(ctx: *mut libsqlite3_sys::sqlite3_context, value: f64) -> c_int {
    unsafe { libsqlite3_sys::sqlite3_result_double(ctx, value) };
    SQLITE_OK
}

fn result_score(ctx: *mut libsqlite3_sys::sqlite3_context, score: Option<f64>) -> c_int {
    match score {
        Some(value) => result_f64(ctx, value),
        None => result_null(ctx),
    }
}

fn result_text(ctx: *mut libsqlite3_sys::sqlite3_context, value: &str) -> c_int {
    unsafe {
        libsqlite3_sys::sqlite3_result_text(
            ctx,
            value.as_ptr().cast(),
            value.len() as c_int,
            SQLITE_TRANSIENT(),
        );
    }
    SQLITE_OK
}

unsafe extern "C" fn vtab_update(
    vtab: *mut sqlite3_vtab,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
    p_rowid: *mut i64,
) -> c_int {
    guard(
        SQLITE_ERROR,
        AssertUnwindSafe(|| unsafe {
            match update(vtab, argc, argv, p_rowid) {
                Ok(()) => SQLITE_OK,
                Err(err) => {
                    set_vtab_error(vtab, &err);
                    SQLITE_ERROR
                }
            }
        }),
    )
}

unsafe fn update(
    vtab: *mut sqlite3_vtab,
    argc: c_int,
    argv: *mut *mut sqlite3_value,
    p_rowid: *mut i64,
) -> Result<(), String> {
    let table = unsafe { &*vtab.cast::<Vtab>() };
    if table.legacy {
        return Err(shadows::legacy_message(&table.doc_name));
    }
    if table.chunks {
        let companion = shadows::tables(&table.schema, &table.doc_name).companion;
        return Err(format!("cannot write companion table: {companion}"));
    }
    if argc == 1 {
        let rowid =
            value_i64(unsafe { *argv }).ok_or_else(|| "delete is missing a rowid".to_string())?;
        delete_document(table, rowid)?;
        return Ok(());
    }
    // Rowid pair plus every declared column, including the hidden MATCH name.
    if argc != 9 {
        return Err("write has the wrong number of columns".to_string());
    }
    let old_rowid = value_i64(unsafe { *argv });
    let new_rowid = value_i64(unsafe { *argv.add(1) });
    let doc_id_col = value_i64(unsafe { *argv.add(2) });
    let text = value_text(unsafe { *argv.add(3) });
    let source = value_text(unsafe { *argv.add(4) });
    let format = value_text(unsafe { *argv.add(5) });
    let hash = value_text(unsafe { *argv.add(6) });
    let score_set = !value_is_null(unsafe { *argv.add(7) });
    if score_set {
        return Err("score cannot be written".to_string());
    }
    if old_rowid.is_none() {
        if new_rowid.is_some() || doc_id_col.is_some() {
            return Err("doc_id is assigned by RAGite".to_string());
        }
        let text = require_text(text)?;
        let source = source.unwrap_or_default();
        let format = canonical_format(format.as_deref())?;
        let doc_id = insert_document(table, &text, &source, &format, hash)?;
        if !p_rowid.is_null() {
            unsafe { *p_rowid = doc_id };
        }
        return Ok(());
    }
    let old_rowid = old_rowid.unwrap();
    if new_rowid.is_some_and(|id| id != old_rowid) || doc_id_col.is_some_and(|id| id != old_rowid) {
        return Err("doc_id is assigned by RAGite".to_string());
    }
    let text = require_text(text)?;
    let source = source.unwrap_or_default();
    let format = canonical_format(format.as_deref())?;
    update_document(table, old_rowid, &text, &source, &format, hash)?;
    if !p_rowid.is_null() {
        unsafe { *p_rowid = old_rowid };
    }
    Ok(())
}

fn require_text(text: Option<String>) -> Result<String, String> {
    match text {
        Some(text) if !text.is_empty() => Ok(text),
        Some(_) => Err("text is empty".to_string()),
        None => Err("text is required".to_string()),
    }
}

fn canonical_format(format: Option<&str>) -> Result<String, String> {
    let Some(format) = format else {
        return Ok("text/plain".to_string());
    };
    match format.to_ascii_lowercase().as_str() {
        "text/plain" => Ok("text/plain".to_string()),
        "text/markdown" => Ok("text/markdown".to_string()),
        "text/html" => Ok("text/html".to_string()),
        "application/vnd.docling.document+json" => {
            Ok("application/vnd.docling.document+json".to_string())
        }
        other => Err(format!("format is not accepted: {other}")),
    }
}

fn insert_document(
    table: &Vtab,
    text: &str,
    source: &str,
    format: &str,
    hash: Option<String>,
) -> Result<i64, String> {
    let shared = open_shared(table.db, &table.schema, &table.doc_name)?;
    let descriptor = shared.descriptor().clone();
    let embedder = require_builtin(&descriptor)?;
    let (chunks, vectors) = prepare_chunks(embedder, text, source, format)?;
    let inputs = chunk_inputs(&chunks, &vectors, descriptor.id());
    let conn = connection(table.db);
    let document = Document {
        source,
        text,
        format,
    };
    let doc_id = ragite::insert_document(&conn, &shared, &document, &inputs)
        .map_err(|err| err.to_string())?;
    set_hash(table, doc_id, hash.as_deref())?;
    Ok(doc_id)
}

/// Cut a Document with the built-in chunkers and embed each Chunk (REQ-138).
///
/// The item title is absent on the SQL surface, so no title entry is added to
/// a heading path. Each Chunk is embedded with the built-in passage role and
/// the text the engine stores for full-text search (REQ-131, REQ-133).
fn prepare_chunks(
    embedder: &dyn Embedder,
    text: &str,
    source: &str,
    format: &str,
) -> Result<(Vec<Chunk>, Vec<Vec<f32>>), String> {
    let context = ragite::Context::new();
    let chunks = context
        .prepare(&ChunkContext {
            title: None,
            source: source.to_string(),
            format: format.to_string(),
            text: text.to_string(),
        })
        .map_err(|err| err.to_string())?;
    // The chunker contract returns Chunks only, so read the Docling report for
    // the schema version and its warnings. An unknown version warns and never
    // fails the statement (REQ-134). Embedding the Chunks costs far more than
    // reading the JSON a second time.
    if format == "application/vnd.docling.document+json"
        && let Ok(document) = ragite::read_docling(text)
    {
        for warning in &document.warnings {
            eprintln!("warning: {warning}");
        }
    }
    let mut vectors = Vec::with_capacity(chunks.len());
    for chunk in &chunks {
        let indexed = embedding_text(&chunk.heading_path, &chunk.text);
        let vector = embedder
            .embed(&indexed, Role::Passage)
            .map_err(|err| err.message().to_string())?;
        vectors.push(vector);
    }
    Ok((chunks, vectors))
}

fn chunk_inputs<'a>(
    chunks: &'a [Chunk],
    vectors: &'a [Vec<f32>],
    model_id: &'a str,
) -> Vec<ChunkInput<'a>> {
    chunks
        .iter()
        .zip(vectors)
        .map(|(chunk, vector)| ChunkInput {
            text: &chunk.text,
            start: chunk.start,
            end: chunk.end,
            heading_path: &chunk.heading_path,
            meta_json: chunk.meta_json.as_deref(),
            model_id,
            embedding: vector,
        })
        .collect()
}

/// Store the caller-supplied `hash` when it is not NULL.
fn set_hash(table: &Vtab, doc_id: i64, hash: Option<&str>) -> Result<(), String> {
    let Some(hash) = hash else {
        return Ok(());
    };
    let documents = shadows::tables(&table.schema, &table.doc_name).documents;
    let stmt = Stmt::prepare(
        table.db,
        &format!("UPDATE {documents} SET hash = ?1 WHERE doc_id = ?2"),
    )?;
    stmt.bind_text(1, hash)?;
    stmt.bind_i64(2, doc_id)?;
    stmt.step()?;
    Ok(())
}

fn delete_document(table: &Vtab, doc_id: i64) -> Result<(), String> {
    let shared = open_shared(table.db, &table.schema, &table.doc_name)?;
    let conn = connection(table.db);
    ragite::delete_document(&conn, &shared, doc_id).map_err(|err| err.to_string())
}

fn update_document(
    table: &Vtab,
    doc_id: i64,
    text: &str,
    source: &str,
    format: &str,
    hash: Option<String>,
) -> Result<(), String> {
    let documents = shadows::tables(&table.schema, &table.doc_name).documents;
    let stmt = Stmt::prepare(
        table.db,
        &format!("SELECT text, format FROM {documents} WHERE doc_id = ?1"),
    )?;
    stmt.bind_i64(1, doc_id)?;
    if !stmt.step()? {
        return Err(format!("document was not found: {doc_id}"));
    }
    let old_text = stmt.column_text(0).unwrap_or_default();
    let old_format = stmt.column_text(1).unwrap_or_default();
    let rechunk = old_text != text || old_format != format;
    if rechunk {
        let shared = open_shared(table.db, &table.schema, &table.doc_name)?;
        let descriptor = shared.descriptor().clone();
        let embedder = require_builtin(&descriptor)?;
        let (chunks, vectors) = prepare_chunks(embedder, text, source, format)?;
        let inputs = chunk_inputs(&chunks, &vectors, descriptor.id());
        let conn = connection(table.db);
        let document = Document {
            source,
            text,
            format,
        };
        ragite::replace_document(&conn, &shared, doc_id, &document, &inputs)
            .map_err(|err| err.to_string())?;
        set_hash(table, doc_id, hash.as_deref())?;
        return Ok(());
    }
    let stmt = Stmt::prepare(
        table.db,
        &format!("UPDATE {documents} SET source = ?1, hash = COALESCE(?2, hash) WHERE doc_id = ?3"),
    )?;
    stmt.bind_text(1, source)?;
    match hash.as_deref() {
        Some(hash) => stmt.bind_text(2, hash)?,
        None => stmt.bind_null(2)?,
    }
    stmt.bind_i64(3, doc_id)?;
    stmt.step()?;
    Ok(())
}

fn value_is_null(value: *mut sqlite3_value) -> bool {
    value.is_null() || unsafe { sqlite3_value_type(value) } == SQLITE_NULL
}

fn value_i64(value: *mut sqlite3_value) -> Option<i64> {
    if value_is_null(value) {
        return None;
    }
    let kind = unsafe { sqlite3_value_type(value) };
    if kind == SQLITE_INTEGER || kind == SQLITE_FLOAT {
        Some(unsafe { sqlite3_value_int64(value) })
    } else {
        None
    }
}

pub(crate) fn value_text(value: *mut sqlite3_value) -> Option<String> {
    if value_is_null(value) {
        return None;
    }
    unsafe {
        let kind = sqlite3_value_type(value);
        if kind != SQLITE_TEXT
            && kind != libsqlite3_sys::SQLITE_BLOB
            && kind != SQLITE_INTEGER
            && kind != SQLITE_FLOAT
        {
            return None;
        }
        // sqlite3_value_text applies SQLite's own numeric-to-text conversion.
        // sqlite3_value_int64 would drop the fraction of a REAL (3.7 -> 3).
        let ptr = sqlite3_value_text(value);
        if ptr.is_null() {
            return None;
        }
        let n = sqlite3_value_bytes(value) as usize;
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), n);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}
