// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! SQLite connections and prepared statements over the safe `rusqlite`
//! API (`bnsqlite.md`): one SQL statement per call, values bound by
//! position, rows typed by `crate::rows`. A connection sits behind a
//! `Mutex`, so a `Statement` and its `Connection` may share it.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::Value;
use rusqlite::{Batch, Connection, OpenFlags, Statement};

use crate::error::SqliteFailure;
use crate::file_id::{FileIdentity, is_symlink_or_reparse_point};
use crate::rows::{QueryRows, collect_rows};
use crate::types::OpenMode;

/// Default busy timeout for database connection locks (5 seconds).
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_millis(5000);

/// The path that opens a private in-memory database.
const IN_MEMORY: &str = ":memory:";

/// The files SQLite keeps beside a database, authorized with it.
const SIDECAR_SUFFIXES: [&str; 3] = ["-journal", "-wal", "-shm"];

fn sqlite_text(key: &str) -> String {
    crate::catalog::text(key).to_owned()
}

/// One connection: `None` once closed. `read_only` is the open mode;
/// `write_denied` records that the host file policy refused writing the
/// database, so a mutation is `POLICY_DENIED` rather than `READ_ONLY`.
#[derive(Debug)]
pub struct ConnectionState {
    connection: Mutex<Option<ActiveConnection>>,
    read_only: bool,
    write_denied: bool,
}

#[derive(Debug)]
struct ActiveConnection {
    sqlite: Connection,
    policy_denied: Arc<AtomicBool>,
}

impl ConnectionState {
    /// A closed connection (`NEW Sqlite.Connection()`): every member fails
    /// with `CLOSED`.
    #[must_use]
    pub const fn closed() -> Self {
        Self {
            connection: Mutex::new(None),
            read_only: false,
            write_denied: false,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<ActiveConnection>> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `operation` on the open connection; a closed one is `CLOSED`.
    fn with<R>(
        &self,
        operation: impl FnOnce(&Connection) -> Result<R, SqliteFailure>,
    ) -> Result<R, SqliteFailure> {
        let guard = self.lock();
        let connection = guard.as_ref().ok_or(SqliteFailure::Closed)?;
        connection.policy_denied.store(false, Ordering::Relaxed);
        let result = operation(&connection.sqlite);
        // Some authorizer denials are surfaced as a general SQLite error.
        // The flag is scoped by the connection lock to just this operation.
        if result.is_err() && connection.policy_denied.load(Ordering::Relaxed) {
            return Err(SqliteFailure::PolicyDenied(sqlite_text(
                "error.statement_policy",
            )));
        }
        result
    }

    fn is_open(&self) -> bool {
        self.lock().is_some()
    }

    /// The refusal of a mutation on a read-only connection.
    fn read_only_failure(&self) -> SqliteFailure {
        if self.write_denied {
            SqliteFailure::PolicyDenied(sqlite_text("error.policy_read_only"))
        } else {
            SqliteFailure::ReadOnly(sqlite_text("error.read_only_mutation"))
        }
    }
}

/// The absolute path of `path` with its directories resolved and its final
/// component kept as written: a final symbolic link stays a link, so the
/// caller refuses it instead of opening its target.
fn resolved_path(path: &Path, path_str: &str) -> Result<PathBuf, SqliteFailure> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let resolved_parent = parent.canonicalize().map_err(|error| {
        if parent.exists() {
            SqliteFailure::IoFailed(error.to_string())
        } else {
            SqliteFailure::FileNotFound(path_str.to_owned())
        }
    })?;
    let file_name = path
        .file_name()
        .ok_or_else(|| SqliteFailure::Misuse(sqlite_text("error.missing_file_name")))?;
    Ok(resolved_parent.join(file_name))
}

/// Asks `authorize` for the database and the files SQLite keeps beside it.
fn authorize_all<F>(authorize: &F, database: &Path, write: bool) -> Result<(), String>
where
    F: Fn(&Path, bool) -> Result<(), String>,
{
    authorize(database, write)?;
    for suffix in SIDECAR_SUFFIXES {
        let mut sidecar = database.as_os_str().to_os_string();
        sidecar.push(suffix);
        authorize(Path::new(&sidecar), write)?;
    }
    Ok(())
}

fn open_flags(mode: OpenMode) -> OpenFlags {
    let access = match mode {
        OpenMode::ReadOnly => OpenFlags::SQLITE_OPEN_READ_ONLY,
        OpenMode::ExistingReadWrite => OpenFlags::SQLITE_OPEN_READ_WRITE,
        OpenMode::CreateOrReadWrite => {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        }
    };
    access | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

/// Opens the database at `path_str` in `mode`. `authorize(path, write)` is
/// the host file policy (`path_authorize`): it answers for the resolved
/// database path and its sidecar files before SQLite opens anything; the
/// file is then opened without following a final symbolic link, and a file
/// replaced between the check and the open is refused.
///
/// # Errors
///
/// `POLICY_DENIED` for `..`, a NUL byte, a refused path, a symbolic link or
/// a replaced file; `FILE_NOT_FOUND` when `mode` needs an existing file; the
/// SQLite failure of the open.
pub fn open_connection<F>(
    path_str: &str,
    mode: OpenMode,
    authorize: F,
) -> Result<ConnectionState, SqliteFailure>
where
    F: Fn(&Path, bool) -> Result<(), String>,
{
    let flags = open_flags(mode);
    if path_str == IN_MEMORY {
        let connection =
            Connection::open_in_memory_with_flags(flags).map_err(SqliteFailure::from)?;
        return finish_open(connection, mode, false);
    }
    let path = Path::new(path_str);
    if path_str.contains('\0') || path.components().any(|part| part == Component::ParentDir) {
        return Err(SqliteFailure::PolicyDenied(sqlite_text(
            "error.path_traversal",
        )));
    }
    let resolved = resolved_path(path, path_str)?;
    let write_required = !matches!(mode, OpenMode::ReadOnly);
    authorize_all(&authorize, &resolved, false).map_err(SqliteFailure::PolicyDenied)?;
    let write_access = authorize_all(&authorize, &resolved, true);
    let write_denied = if write_required {
        write_access.map_err(SqliteFailure::PolicyDenied)?;
        false
    } else {
        write_access.is_err()
    };
    if !matches!(mode, OpenMode::CreateOrReadWrite) && !resolved.exists() {
        return Err(SqliteFailure::FileNotFound(path_str.to_owned()));
    }
    if is_symlink_or_reparse_point(&resolved) {
        return Err(SqliteFailure::PolicyDenied(sqlite_text(
            "error.symbolic_link",
        )));
    }
    let before = FileIdentity::from_path(&resolved);
    let connection =
        Connection::open_with_flags(&resolved, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)
            .map_err(SqliteFailure::from)?;
    if before.is_some_and(|before| FileIdentity::from_path(&resolved) != Some(before)) {
        return Err(SqliteFailure::PolicyDenied(sqlite_text(
            "error.concurrent_mutation",
        )));
    }
    finish_open(connection, mode, write_denied)
}

fn finish_open(
    connection: Connection,
    mode: OpenMode,
    write_denied: bool,
) -> Result<ConnectionState, SqliteFailure> {
    connection
        .busy_timeout(SQLITE_BUSY_TIMEOUT)
        .map_err(SqliteFailure::from)?;
    // Extension loading stays disabled (rusqlite does not enable
    // load_extension and the authorizer refuses load_extension()).
    connection
        .set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(SqliteFailure::from)?;
    connection
        .set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)
        .map_err(SqliteFailure::from)?;
    connection
        .set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(SqliteFailure::from)?;
    connection
        .pragma_update(None, "temp_store", "MEMORY")
        .map_err(SqliteFailure::from)?;
    let policy_denied = Arc::new(AtomicBool::new(false));
    let refused = Arc::clone(&policy_denied);
    connection.authorizer(Some(move |context: AuthContext<'_>| {
        let authorization = authorize_statement(context);
        if matches!(authorization, Authorization::Deny) {
            refused.store(true, Ordering::Relaxed);
        }
        authorization
    }));
    Ok(ConnectionState {
        connection: Mutex::new(Some(ActiveConnection {
            sqlite: connection,
            policy_denied,
        })),
        read_only: matches!(mode, OpenMode::ReadOnly),
        write_denied,
    })
}

fn authorize_statement(context: AuthContext<'_>) -> Authorization {
    match context.action {
        // SQLite uses this action for additional databases even when the
        // filename is resolved during execution rather than at prepare time.
        AuthAction::Attach { .. } | AuthAction::Unknown { .. } => Authorization::Deny,
        AuthAction::Pragma {
            pragma_name,
            pragma_value: Some(_),
        } if [
            "temp_store",
            "temp_store_directory",
            "data_store_directory",
            "writable_schema",
            "trusted_schema",
        ]
        .iter()
        .any(|setting| setting.eq_ignore_ascii_case(pragma_name)) =>
        {
            Authorization::Deny
        }
        AuthAction::Function { function_name }
            if function_name.eq_ignore_ascii_case("load_extension") =>
        {
            Authorization::Deny
        }
        _ => Authorization::Allow,
    }
}

/// Validates the stored vectors in a column and registers the vector module
/// on this connection when needed. The column must belong to a rowid table.
///
/// # Errors
/// A closed connection, an unavailable metadata table on a read-only
/// connection, or an incompatible table, column, or cell.
pub fn prepare_vector_column(
    state: &ConnectionState,
    table: &str,
    column: &str,
) -> Result<u32, SqliteFailure> {
    state.with(|connection| {
        let width = crate::vector_column::validate(connection, table, column)?;
        ensure_vector_module(state, connection)?;
        Ok(width)
    })
}

fn ensure_vector_module(
    state: &ConnectionState,
    connection: &Connection,
) -> Result<(), SqliteFailure> {
    if state.read_only && !crate::vector_column::metadata_exists(connection)? {
        return Err(state.read_only_failure());
    }
    crate::vector::register(connection)
}

/// `Close()`: closes the connection.
/// The handle stays valid, as a closed
/// connection whose members fail with `CLOSED`, until its last ARC binding
/// ends.
///
/// # Errors
///
/// `CLOSED` for a connection already closed.
pub fn close(state: &ConnectionState) -> Result<(), SqliteFailure> {
    state.lock().take().map(drop).ok_or(SqliteFailure::Closed)
}

/// The single statement of `sql`: none is `MISUSE`, as is a second one.
fn single_statement<'conn>(
    connection: &'conn Connection,
    sql: &str,
) -> Result<Option<Statement<'conn>>, SqliteFailure> {
    let mut batch = Batch::new(connection, sql);
    let first = batch.next().map_err(SqliteFailure::from)?;
    if first.is_some() && !matches!(batch.next(), Ok(None)) {
        return Err(SqliteFailure::Misuse(sqlite_text(
            "error.multiple_statements",
        )));
    }
    Ok(first)
}

/// Refuses a mutation on a read-only connection before it runs.
fn check_writable(state: &ConnectionState, statement: &Statement<'_>) -> Result<(), SqliteFailure> {
    if state.read_only && !statement.readonly() {
        return Err(state.read_only_failure());
    }
    Ok(())
}

fn run_exec(
    state: &ConnectionState,
    statement: &mut Statement<'_>,
    values: &[Value],
) -> Result<(), SqliteFailure> {
    if statement.column_count() > 0 {
        return Err(SqliteFailure::Misuse(sqlite_text(
            "error.exec_returns_rows",
        )));
    }
    check_writable(state, statement)?;
    statement
        .execute(rusqlite::params_from_iter(values))
        .map(drop)
        .map_err(SqliteFailure::from)
}

fn run_query(
    state: &ConnectionState,
    connection: &Connection,
    statement: &mut Statement<'_>,
    values: &[Value],
) -> Result<QueryRows, SqliteFailure> {
    if statement.column_count() == 0 {
        return Err(SqliteFailure::Misuse(sqlite_text("error.query_not_rows")));
    }
    check_writable(state, statement)?;
    let columns: Vec<(String, Option<String>)> = statement
        .columns()
        .iter()
        .map(|column| {
            (
                column.name().to_owned(),
                column.decl_type().map(str::to_owned),
            )
        })
        .collect();
    let rows = statement
        .query(rusqlite::params_from_iter(values))
        .map_err(SqliteFailure::from)?;
    let result = collect_rows(&columns, rows)?;
    if result
        .columns
        .iter()
        .any(|column| matches!(column.cells, crate::rows::Cells::Vector { .. }))
    {
        ensure_vector_module(state, connection)?;
    }
    Ok(result)
}

/// `Exec(sql)`: runs one non-row statement. Text with no statement does
/// nothing.
///
/// # Errors
///
/// `CLOSED`; `MISUSE` for a row-producing or a second statement;
/// `READ_ONLY` or `POLICY_DENIED` for a mutation on a read-only connection;
/// the SQLite failure.
pub fn exec(state: &ConnectionState, sql: &str) -> Result<(), SqliteFailure> {
    state.with(|connection| match single_statement(connection, sql)? {
        Some(mut statement) => run_exec(state, &mut statement, &[]),
        None => Ok(()),
    })
}

/// `Query(sql)`: the typed rows of one row-producing statement.
///
/// # Errors
///
/// As [`exec`], with `MISUSE` for a non-row statement or none, and the
/// mapping failures of `crate::rows`.
pub fn query(state: &ConnectionState, sql: &str) -> Result<QueryRows, SqliteFailure> {
    state.with(|connection| match single_statement(connection, sql)? {
        Some(mut statement) => run_query(state, connection, &mut statement, &[]),
        None => Err(SqliteFailure::Misuse(sqlite_text("error.query_empty"))),
    })
}

/// Writes a complete frame into a new or existing table under one savepoint.
///
/// # Errors
/// A closed or read-only connection, an incompatible schema, or a SQLite failure.
pub fn write_table(
    state: &ConnectionState,
    name: &str,
    plan: &crate::WritePlan,
    append: bool,
) -> Result<(), SqliteFailure> {
    state.with(|db| {
        if state.read_only {
            return Err(state.read_only_failure());
        }
        plan.write(db, name, append, || ensure_vector_module(state, db))
    })
}

/// Reads a stored table with its declared `DataFrame` column types.
///
/// # Errors
/// A closed connection, a missing table, or an incompatible cell.
pub fn load_table(state: &ConnectionState, name: &str) -> Result<QueryRows, SqliteFailure> {
    state.with(|db| {
        let rows = crate::table_store::load(db, name)?;
        if rows
            .columns
            .iter()
            .any(|column| matches!(column.cells, crate::rows::Cells::Vector { .. }))
        {
            ensure_vector_module(state, db)?;
        }
        Ok(rows)
    })
}

/// Searches a vector column and ranks rows with the same cosine as BNData.
///
/// # Errors
/// As for vector column preparation, or an invalid query, model or table.
pub fn nearest(
    state: &ConnectionState,
    search: &crate::Search,
    query: &impl bn_core_math::Values,
) -> Result<QueryRows, SqliteFailure> {
    state.with(|db| {
        db.execute_batch(crate::catalog::text("sql.store_savepoint"))?;
        let result = (|| {
            let width = crate::vector_column::validate(db, &search.table, &search.column)?;
            ensure_vector_module(state, db)?;
            search.run(db, width, query)
        })()
        .and_then(|rows| {
            db.execute_batch(crate::catalog::text("sql.store_release"))?;
            Ok(rows)
        });
        if result.is_err() && !db.is_autocommit() {
            db.execute_batch(crate::catalog::text("sql.store_rollback"))?;
        }
        result
    })
}

fn in_transaction(connection: &Connection) -> bool {
    !connection.is_autocommit()
}

/// `Begin()`: an immediate transaction.
///
/// # Errors
///
/// `CLOSED`; `MISUSE` when a transaction is active; the SQLite failure.
pub fn begin(state: &ConnectionState) -> Result<(), SqliteFailure> {
    state.with(|connection| {
        if in_transaction(connection) {
            return Err(SqliteFailure::Misuse(sqlite_text("error.begin_active")));
        }
        connection
            .execute_batch(crate::catalog::text("sql.begin_immediate"))
            .map_err(SqliteFailure::from)
    })
}

/// `Commit()`.
///
/// # Errors
///
/// `CLOSED`; `MISUSE` when no transaction is active; the SQLite failure.
pub fn commit(state: &ConnectionState) -> Result<(), SqliteFailure> {
    end_transaction(state, "error.commit_inactive", "sql.commit")
}

/// `Rollback()`.
///
/// # Errors
///
/// `CLOSED`; `MISUSE` when no transaction is active; the SQLite failure.
pub fn rollback(state: &ConnectionState) -> Result<(), SqliteFailure> {
    end_transaction(state, "error.rollback_inactive", "sql.rollback")
}

fn end_transaction(
    state: &ConnectionState,
    inactive: &str,
    sql: &str,
) -> Result<(), SqliteFailure> {
    state.with(|connection| {
        if !in_transaction(connection) {
            return Err(SqliteFailure::Misuse(sqlite_text(inactive)));
        }
        connection
            .execute_batch(crate::catalog::text(sql))
            .map_err(SqliteFailure::from)
    })
}

/// `Changes()`: rows changed by the most recent statement.
///
/// # Errors
///
/// `CLOSED`.
pub fn changes(state: &ConnectionState) -> Result<i64, SqliteFailure> {
    state.with(|connection| Ok(i64::try_from(connection.changes()).unwrap_or(i64::MAX)))
}

/// `LastInsertRowId()`.
///
/// # Errors
///
/// `CLOSED`.
pub fn last_insert_rowid(state: &ConnectionState) -> Result<i64, SqliteFailure> {
    state.with(|connection| Ok(connection.last_insert_rowid()))
}

/// One prepared statement (`Sqlite.Statement`): its SQL, prepared again
/// from the connection's cache at each run, and the values bound to its
/// parameters `?1` … `?n`.
#[derive(Debug)]
pub struct PreparedStatement {
    connection: Arc<ConnectionState>,
    sql: String,
    bound: Vec<Option<Value>>,
}

impl PreparedStatement {
    /// A statement of no connection (`NEW Sqlite.Statement()`): every member
    /// fails with `CLOSED`.
    #[must_use]
    pub fn closed() -> Self {
        Self {
            connection: Arc::new(ConnectionState::closed()),
            sql: String::new(),
            bound: Vec::new(),
        }
    }

    /// `Prepare(sql)` on `connection`.
    ///
    /// # Errors
    ///
    /// `CLOSED`; `MISUSE` for no statement or more than one; the SQLite
    /// failure (`SYNTAX_ERROR`, `SCHEMA_ERROR`, …).
    pub fn prepare(connection: &Arc<ConnectionState>, sql: &str) -> Result<Self, SqliteFailure> {
        let parameters = connection.with(|open| match single_statement(open, sql)? {
            Some(statement) => Ok(statement.parameter_count()),
            None => Err(SqliteFailure::Misuse(sqlite_text("error.query_empty"))),
        })?;
        Ok(Self {
            connection: Arc::clone(connection),
            sql: sql.to_owned(),
            bound: vec![None; parameters],
        })
    }

    /// Binds `value` to parameter `position` (from 1).
    ///
    /// # Errors
    ///
    /// `CLOSED`; `MISUSE` for a position outside the statement.
    pub fn bind(&mut self, position: i64, value: Value) -> Result<(), SqliteFailure> {
        if !self.connection.is_open() {
            return Err(SqliteFailure::Closed);
        }
        let index = self.parameter_index(position)?;
        self.bound[index] = Some(value);
        Ok(())
    }

    /// Binds a vector as the little-endian bits of its FLOAT32 components.
    ///
    /// # Errors
    /// Bad position or size, a component with no finite FLOAT32 value,
    /// or an unavailable connection or vector module.
    pub fn bind_vector(
        &mut self,
        position: i64,
        values: impl ExactSizeIterator<Item = f64>,
    ) -> Result<(), SqliteFailure> {
        let (index, bytes) = self.connection.with(|db| {
            let index = self.parameter_index(position)?;
            let bytes = crate::vector_column::encode(values)?;
            ensure_vector_module(&self.connection, db)?;
            Ok((index, bytes))
        })?;
        self.bound[index] = Some(Value::Blob(bytes));
        Ok(())
    }

    fn parameter_index(&self, position: i64) -> Result<usize, SqliteFailure> {
        let count = self.bound.len();
        usize::try_from(position)
            .ok()
            .and_then(|position| position.checked_sub(1))
            .filter(|index| *index < count)
            .ok_or_else(|| {
                SqliteFailure::Misuse(crate::catalog::fill(
                    "error.parameter_position",
                    &[("position", &position), ("count", &count)],
                ))
            })
    }

    /// `Reset()`: clears every bound value.
    ///
    /// # Errors
    ///
    /// `CLOSED`.
    pub fn reset(&mut self) -> Result<(), SqliteFailure> {
        if !self.connection.is_open() {
            return Err(SqliteFailure::Closed);
        }
        self.bound.iter_mut().for_each(|value| *value = None);
        Ok(())
    }

    /// The bound values, every parameter bound.
    fn values(&self) -> Result<Vec<Value>, SqliteFailure> {
        self.bound
            .iter()
            .enumerate()
            .map(|(index, value)| {
                value.clone().ok_or_else(|| {
                    SqliteFailure::Misuse(crate::catalog::fill(
                        "error.parameter_unbound",
                        &[("position", &(index + 1))],
                    ))
                })
            })
            .collect()
    }

    fn run<R>(
        &self,
        operation: impl FnOnce(
            &ConnectionState,
            &Connection,
            &mut Statement<'_>,
            &[Value],
        ) -> Result<R, SqliteFailure>,
    ) -> Result<R, SqliteFailure> {
        let state = &*self.connection;
        state.with(|connection| {
            let values = self.values()?;
            let mut statement = connection
                .prepare_cached(&self.sql)
                .map_err(SqliteFailure::from)?;
            operation(state, connection, &mut statement, &values)
        })
    }

    /// `Exec()` with the bound values.
    ///
    /// # Errors
    ///
    /// `CLOSED`; `MISUSE` for an unbound parameter or a row-producing
    /// statement; as [`exec`] otherwise.
    pub fn exec(&self) -> Result<(), SqliteFailure> {
        self.run(|state, _, statement, values| run_exec(state, statement, values))
    }

    /// `Query()` with the bound values.
    ///
    /// # Errors
    ///
    /// `CLOSED`; `MISUSE` for an unbound parameter or a non-row statement;
    /// as [`query`] otherwise.
    pub fn query(&self) -> Result<QueryRows, SqliteFailure> {
        self.run(run_query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Cells;

    #[allow(
        clippy::unnecessary_wraps,
        reason = "the shape of the authorize callback"
    )]
    fn no_policy(_: &Path, _: bool) -> Result<(), String> {
        Ok(())
    }

    fn count(state: &ConnectionState, sql: &str) -> Option<i64> {
        match query(state, sql).ok()?.columns.first()?.cells.clone() {
            Cells::Int64(values) => values.first().copied().flatten(),
            _ => None,
        }
    }

    #[test]
    fn close_marks_connection_closed_and_drop_releases_sqlite_lock() {
        let path =
            std::env::temp_dir().join(format!("bn-core-sqlite-drop-end-{}.db", std::process::id()));
        std::fs::remove_file(&path).ok();
        let name = path.to_str().expect("temporary path is UTF-8").to_owned();
        let program = open_connection(&name, OpenMode::CreateOrReadWrite, no_policy)
            .expect("open in the program");
        exec(&program, "CREATE TABLE items (id INTEGER);").expect("create table");
        {
            let task = open_connection(&name, OpenMode::CreateOrReadWrite, no_policy)
                .expect("open in the task");
            begin(&task).expect("begin");
            exec(&task, "INSERT INTO items VALUES (1);").expect("insert in the task");
            // Dropping `task` without commit rolls back the open transaction.
        }
        exec(&program, "INSERT INTO items VALUES (2);").expect("the database is free");
        assert_eq!(count(&program, "SELECT COUNT(*) FROM items;"), Some(1));
        close(&program).expect("close");
        assert_eq!(
            exec(&program, "SELECT 1;").unwrap_err(),
            SqliteFailure::Closed
        );
        drop(program);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn concurrent_independent_connections_run_in_parallel() {
        let mut threads = Vec::new();
        for thread_idx in 0..4 {
            threads.push(std::thread::spawn(move || {
                let state = open_connection(IN_MEMORY, OpenMode::CreateOrReadWrite, no_policy)
                    .expect("open memory db");
                let create_sql =
                    format!("CREATE TABLE logs_{thread_idx} (id INTEGER PRIMARY KEY, msg TEXT);");
                exec(&state, &create_sql).expect("create table");
                for i in 0..20 {
                    let sql = format!(
                        "INSERT INTO logs_{thread_idx} (msg) VALUES ('test-{thread_idx}-{i}');"
                    );
                    exec(&state, &sql).expect("insert");
                }
                let query_sql = format!("SELECT COUNT(*) FROM logs_{thread_idx};");
                assert_eq!(count(&state, &query_sql), Some(20));
                close(&state).expect("close");
            }));
        }
        for thread in threads {
            thread.join().expect("thread join");
        }
    }

    #[test]
    fn connections_use_memory_for_sql_temporary_storage() {
        let state = open_connection(IN_MEMORY, OpenMode::CreateOrReadWrite, no_policy)
            .expect("open memory db");
        assert_eq!(count(&state, "PRAGMA temp_store"), Some(2));
        exec(&state, "CREATE TEMP TABLE scratch(n INTEGER)").expect("create temporary table");
        exec(&state, "INSERT INTO scratch VALUES (7)").expect("use temporary table");
        assert_eq!(count(&state, "SELECT n FROM scratch"), Some(7));
    }

    #[test]
    fn trailing_comments_and_semicolons_are_one_statement() {
        let state = open_connection(IN_MEMORY, OpenMode::CreateOrReadWrite, no_policy)
            .expect("open memory db");
        assert_eq!(
            count(&state, "SELECT 7 AS n; -- a comment\n/* another */ ;"),
            Some(7)
        );
        assert!(matches!(
            exec(&state, "SELECT 1; SELECT 2"),
            Err(SqliteFailure::Misuse(_))
        ));
        assert!(matches!(
            exec(&state, "CREATE TABLE a(x); this is not SQL"),
            Err(SqliteFailure::Misuse(_))
        ));
    }
}
