# BNSqlite Standard Library 0.6

## Status

Accepted 0.6 standard module.

`BNSqlite` is an explicitly imported standard library module providing embedded SQL
database operations powered by the official SQLite3 C library, served by its own
native provider through the library ABI (`binding 2`): the provider reaches the
host only through the host table, and builds no object of another library.

```basic
IMPORT BNSqlite AS Sqlite
IMPORT BNData AS Data
```

## Dependency Direction and Companion Requirement

`BNSqlite` query operations produce instances of `Data.DataFrame`.

* `BNSqlite` imports `BNData` internally, so programs that only open connections or execute non-row operations (`Open`, `Exec`, `Begin`, `Commit`, `Rollback`, `Changes`, `LastInsertRowId`, `Close`) need not import `BNData` (BDFL decision, 2026-11-23; the former `E0450` import-time check is withdrawn).
* A program that consumes the result of `Connection.Query` must import `BNData` to name `Data.DataFrame`; binding a `Query` result to any other type without `BNData` is rejected by ordinary type checking (`TYPE_MISMATCH`, or `UNKNOWN_TYPE` if `Data.DataFrame` is written without importing `BNData`).

The host environment does not embed an SQL database engine. All database capability is mediated through `BNSqlite`.

```text
BNData ──────────────┐
                     ▼
HOST.FileSystem ──► BNSqlite
```

## Safe File Operations and Execution Policy

Database files accessed via `BNSqlite` are subject to the same security constraints and sandboxing rules as `HOST.FileSystem`:

* **Execution Policy:** If `host.filesystem.mode` is configured as `read-only` or `deny`, or if sandbox roots are configured:
  * Opening a database for write access in an unauthorized location is rejected with `Sqlite.POLICY_DENIED`.
  * In `read-only` policy mode, mutative SQL statements (`CREATE`, `INSERT`, `UPDATE`, `DELETE`, `DROP`, `ALTER`) are rejected with `Sqlite.POLICY_DENIED`.
* **Path Validation:** A path holding `..` or a NUL byte is rejected with `Sqlite.POLICY_DENIED`. The path is made absolute, its directories resolved, and the host answers for it with its file policy (`path_authorize`, BDFL decision, 2026-12-19) before SQLite opens anything; the database is then opened without following a final symbolic link (`SQLITE_OPEN_NOFOLLOW`), and a file replaced between the check and the open is rejected with `Sqlite.POLICY_DENIED`. The answer holds for the moment of the check: the window between it and the open is narrowed by those two checks, not closed. The journal and write-ahead files SQLite keeps beside the database (`-journal`, `-wal`, `-shm`) are authorized with it.
* **Read-only policy:** A connection opened with `OpenReadOnly` where the policy also refuses writing the path rejects a mutative statement with `Sqlite.POLICY_DENIED`; where only the open mode refuses it, with `Sqlite.READ_ONLY` (BDFL decision, 2026-12-19).
* **One database per connection** (BDFL decision, 2026-12-19): SQLite may access only the database opened by the caller and its authorized auxiliary files. SQL cannot attach an additional database (`SQLITE_LIMIT_ATTACHED = 0` and authorizer denial), run a vacuum that opens an additional database, load an extension, enable `writable_schema` or `trusted_schema`, or change the temporary storage policy (`SQLITE_DBCONFIG_DEFENSIVE` enabled, `SQLITE_DBCONFIG_TRUSTED_SCHEMA` disabled). Temporary SQL storage stays in memory. An operation denied by the engine returns `Sqlite.POLICY_DENIED` at preparation time or, for an operation the engine authorizes only during execution, at execution time. Preparing a statement never grants additional file access. The same restriction applies to `":memory:"` connections.
* **Busy Timeout:** All connections configure a default busy timeout of 5,000 milliseconds to gracefully wait for concurrent file locks before returning `Sqlite.BUSY`.
* **Single-Statement Enforcement:** By default, `Exec` and `Query` execute a single SQL statement per call, preventing compound injection attacks via chained semicolons.

## Open Modes

| Function | Signature | Meaning |
| --- | --- | --- |
| `Open` | `Open(path AS STRING) AS Sqlite.Connection OR Error` | Opens or creates a database at `path` for read and write. |
| `OpenReadOnly` | `OpenReadOnly(path AS STRING) AS Sqlite.Connection OR Error` | Opens an existing database at `path` strictly for reading. Mutative operations return `Sqlite.READ_ONLY`. |
| `OpenExisting` | `OpenExisting(path AS STRING) AS Sqlite.Connection OR Error` | Opens an existing database for read and write. If `path` does not exist, fails with `Sqlite.FILE_NOT_FOUND`. |

The special path `":memory:"` opens a private, in-memory database valid for the lifetime of the `Connection`.

## Vector Columns

A vector column is declared `VECTOR BLOB(n)` for an integer size `n`.
Its `n` components are stored as little-endian `FLOAT32`, four bytes each.
SQL `NULL` is the missing vector. Preparing a vector search checks the
column's declaration and cells, then registers sqlite-vector on that
connection. An incompatible cell is `Sqlite.TYPE_MISMATCH` and names its
column. A missing table or column and a table declared `WITHOUT ROWID`
are `Sqlite.SCHEMA_ERROR`.

`Statement.BindVector(position AS INTEGER, value AS FLOAT[]) AS VOID OR Error`
binds one vector, rounding each component once to `FLOAT32`. An empty vector,
a size above 16,777,216, and a component with no finite `FLOAT32` value are
`Sqlite.TYPE_MISMATCH`. `Query` preserves the dimension of a declared vector
column, including an empty result. A BLOB of a different length or with a
non-finite component is `Sqlite.TYPE_MISMATCH` naming its result column.
A missing vector takes no components.

Registration uses the database table `_sqliteai_vector`. Opening the
database or running SQL without vector operations does not create it.
A statically linked sqlite-vector 1.2.0 supplies vector operations
(BDFL decision, 2026-12-26).
A read-only connection requires an existing metadata table for vector
operations. Its absence is `Sqlite.READ_ONLY`, or `Sqlite.POLICY_DENIED`
when the active file policy denies writing that database.

## Connection Class

| Method | Signature | Meaning |
| --- | --- | --- |
| `Exec` | `Exec(sql AS STRING) AS VOID OR Error` | Executes non-row-producing statements (DDL, INSERT, UPDATE, DELETE). If called with a row-producing query (`SELECT`), returns `Sqlite.MISUSE`. |
| `Query` | `Query(sql AS STRING) AS Data.DataFrame OR Error` | Executes row-producing queries (`SELECT`). Returns a populated `DataFrame`. If called with non-row statement, returns `Sqlite.MISUSE`. |
| `Prepare` | `Prepare(sql AS STRING) AS Sqlite.Statement OR Error` | Prepares one statement for values bound by position; see "Statement Class". |
| `Begin` | `Begin() AS VOID OR Error` | Begins an immediate transaction. Fails with `Sqlite.MISUSE` if a transaction is already active. |
| `Commit` | `Commit() AS VOID OR Error` | Commits the active transaction. Fails with `Sqlite.MISUSE` if no transaction is active. |
| `Rollback` | `Rollback() AS VOID OR Error` | Rolls back the active transaction. Fails with `Sqlite.MISUSE` if no transaction is active. |
| `Changes` | `Changes() AS INT64` | Returns the count of database rows modified, inserted, or deleted by the most recently completed statement. |
| `LastInsertRowId` | `LastInsertRowId() AS INT64` | Returns the rowid of the most recent successful `INSERT` into a rowid table. |
| `Close` | `Close() AS VOID OR Error` | Closes the connection and releases file locks immediately. Subsequent method calls on the closed connection return `Sqlite.CLOSED`. |

`NEW Sqlite.Connection()` and `NEW Sqlite.Statement()` make a closed connection and a statement of no connection: their members fail with `Sqlite.CLOSED`. `Changes` and `LastInsertRowId`, which cannot return an `Error`, stop the program with `LIBRARY_CONTRACT_BROKEN` on a closed connection. `Prepare` of text holding no statement is `Sqlite.MISUSE`. (BDFL decision, 2026-12-19.)

## Statement Class

A `Statement` is one prepared SQL statement whose values are bound by
position, never written into the SQL text (BDFL decision, 2026-12-16). It is
made by `Connection.Prepare` and extends `HOST.NativeHandle`.

| Method | Signature | Meaning |
| --- | --- | --- |
| `Prepare` | `Connection.Prepare(sql AS STRING) AS Sqlite.Statement OR Error` | Prepares one SQL statement. A syntax error is `Sqlite.SYNTAX_ERROR`; more than one statement is `Sqlite.MISUSE`, as for `Exec`; a closed connection is `Sqlite.CLOSED`. |
| `BindInteger` | `BindInteger(position AS INTEGER, value AS INTEGER) AS VOID OR Error` | Binds an integer to parameter `position`. |
| `BindInt64` | `BindInt64(position AS INTEGER, value AS INT64) AS VOID OR Error` | Binds a 64-bit integer. |
| `BindFloat` | `BindFloat(position AS INTEGER, value AS FLOAT) AS VOID OR Error` | Binds a float. |
| `BindString` | `BindString(position AS INTEGER, value AS STRING) AS VOID OR Error` | Binds UTF-8 text. |
| `BindBoolean` | `BindBoolean(position AS INTEGER, value AS BOOLEAN) AS VOID OR Error` | Binds `TRUE` as the integer `1` and `FALSE` as `0`, SQLite's representation of a boolean. |
| `BindNull` | `BindNull(position AS INTEGER) AS VOID OR Error` | Binds SQL `NULL`. |
| `Exec` | `Exec() AS VOID OR Error` | Runs a non-row statement with the bound values; a row-producing statement is `Sqlite.MISUSE`, as for `Connection.Exec`. |
| `Query` | `Query() AS Data.DataFrame OR Error` | Runs a row-producing statement with the bound values and returns its rows, mapped as in "DataFrame Mapping"; a non-row statement is `Sqlite.MISUSE`. |
| `Reset` | `Reset() AS VOID OR Error` | Clears every bound value, so the statement can be bound again. |

Parameters are written `?1`, `?2`, … and numbered from 1, as in SQLite. A
`position` outside the statement's parameters is an `Error` at the `Bind`; a
parameter left unbound at `Exec` or `Query` is an `Error`; both are
`Sqlite.MISUSE` (BDFL decision, 2026-12-19). A value stays bound across `Exec` and `Query` until it
is bound again or `Reset` clears it. A statement whose connection was closed
fails with `Sqlite.CLOSED`.

## DataFrame Mapping

`Query` maps each result column to one `BNData.DataFrame` column. The column
takes its type from its declared type in the schema, by SQLite's type affinity
rules applied in order to that declared type; a result column with no declared
type (an expression such as `COUNT(*)`) takes it from its first cell that is not
`NULL` (BDFL decision, 2026-12-19):

| Declared type (affinity) | DataFrame column | Cells it accepts |
| --- | --- | --- |
| contains `INT` (`INTEGER`) | `INT64` | Integers. |
| contains `CHAR`, `CLOB` or `TEXT` (`TEXT`) | `STRING` | Text. |
| contains `BLOB` | `STRING` | Blobs and text that are valid UTF-8. |
| contains `REAL`, `FLOA` or `DOUB` (`REAL`) | `FLOAT` | Reals, and integers whose magnitude is at most 2^53 (exact as `FLOAT`). |
| none of these (`NUMERIC`), or no declared type | from the first non-`NULL` cell: an integer gives `INT64`, a real `FLOAT`, text or a blob `STRING` | As in the row for that column type; a `STRING` column accepts text and blobs that are valid UTF-8. |

A `NULL` cell is `NA` in a column of any type (BDFL decision, 2026-12-19). A
column whose cells are all `NULL` and whose type comes from its cells is a
`STRING` column of `NA` cells. A cell the column does not accept is
`Sqlite.TYPE_MISMATCH`, naming the column. Two result columns with the same
name are `Sqlite.MISUSE`; rename one with `AS`. (The per-type cells, the
all-`NULL` column, the `NUMERIC` row and the duplicate name: BDFL decision,
2026-12-19.)

An empty query result (zero matching rows) returns an empty `DataFrame` containing column headers, not an `Error`.
A result of more rows than an `INTEGER` counts (2147483647) is `Sqlite.LIMIT_EXCEEDED` (BDFL decision, 2026-12-19).
A text cell or a column name above 16 MiB (16777216 bytes), the most a `STRING` holds, makes `Query` return `Sqlite.LIMIT_EXCEEDED` with the message "The text result has N bytes; the limit is 16777216." (BDFL decision, 2026-12-26).

The texts and the vectors of a result hold at most 1 GiB together (1073741824
bytes, four for each vector component), over all its rows and columns. A larger
result of `Query`, `LoadTable` or `Nearest` is `Sqlite.LIMIT_EXCEEDED` (BDFL
decision, 2027-01-02). Read a larger table in parts, with `LIMIT` in the query.

## Errors

Every `Error` returned by `BNSqlite` carries an `Operation` naming the function or method, a `Message` describing the failure and naming the input, a `Cause`, and one of the following canonical integer codes:

| Constant | Value | When it occurs |
| --- | ---: | --- |
| `Sqlite.FILE_NOT_FOUND` | 1 | The specified database file does not exist when using `OpenExisting` or `OpenReadOnly`. |
| `Sqlite.ACCESS_DENIED` | 2 | Operating system file permission denied on the database file or parent directory. |
| `Sqlite.POLICY_DENIED` | 3 | Execution policy (`host.filesystem.mode`) denies access to the path or prohibits write operations. |
| `Sqlite.CORRUPT` | 4 | The file is not a valid SQLite database or contains damaged/corrupted pages. |
| `Sqlite.BUSY` | 5 | Database table or file locked by another process and busy timeout expired. |
| `Sqlite.LOCKED` | 6 | Deadlock or conflict within the current connection or transaction. |
| `Sqlite.READ_ONLY` | 7 | Attempted to write to a connection opened with `OpenReadOnly` or on read-only media. |
| `Sqlite.SYNTAX_ERROR` | 8 | The SQL statement contains a syntax error. |
| `Sqlite.SCHEMA_ERROR` | 9 | A referenced table, column, index, or view does not exist in the database schema. |
| `Sqlite.CONSTRAINT_VIOLATION` | 10 | An `INSERT` or `UPDATE` violated a `PRIMARY KEY`, `FOREIGN KEY`, `UNIQUE`, `CHECK`, or `NOT NULL` constraint. |
| `Sqlite.TYPE_MISMATCH` | 11 | Value cannot be converted to the expected DataFrame column type. |
| `Sqlite.MISUSE` | 12 | API misuse: `Exec` called with `SELECT`; `Query` called with non-row statement; `Commit`/`Rollback` without active transaction; nested transactions; a parameter position outside the statement or left unbound; two result columns with the same name. |
| `Sqlite.CLOSED` | 13 | Operation attempted on a connection that has already been closed. |
| `Sqlite.LIMIT_EXCEEDED` | 14 | SQL string length, parameter count, column count, the size of a text result, or the texts and vectors of a result exceed their limit. |
| `Sqlite.IO_FAILED` | 15 | Physical I/O failure, disk full, or unreachable storage device. |
| `Sqlite.INTERNAL_ERROR` | 16 | Internal invariant or unexpected error from the SQLite C engine. |

## TableStore

`Connection` implements `Data.TableStore` (BDFL decision, 2026-12-26).
`SaveTable(name, table)` creates
or replaces an ordinary table in the main database, and `AppendTable`
inserts into an existing ordinary table with the same column names, order,
types and vector widths. Both calls use a savepoint and can run inside a
transaction. A failed insert leaves the previous rows intact. Append
refuses tables with write triggers with `POLICY_DENIED`, since a trigger
can otherwise roll back the caller's transaction.

`LoadTable(name)` reads a table in the main database. A missing table
is `SCHEMA_ERROR`. Writes on a read-only connection return `READ_ONLY`
(or `POLICY_DENIED` when the file policy denied write access). Names are
identifiers, so whitespace and quotes in a name are preserved.

`LoadTable` and `Nearest` return the columns that `SELECT *` returns,
generated columns included. SQLite computes a generated column, so
`AppendTable` compares and writes only the others, and a frame that holds
a generated column is `TYPE_MISMATCH`. The type of a stored column is the
one `LoadTable` gives it, whatever the spelling of its declaration:
`VECTOR BLOB ( 2 )` takes vectors of size 2 and `BIGINT` takes `INT64`. A
column whose type comes from its cells, such as `NUMERIC`, is
`TYPE_MISMATCH`. SQLite stores a new number in place of a `NULL` in an
`INTEGER PRIMARY KEY`, so an `NA` for that column is `CONSTRAINT_VIOLATION`
and no row is stored.

| DataFrame column | SQLite declaration |
| --- | --- |
| `BOOLEAN` | `BOOLEAN` |
| `INTEGER` | `INT32` |
| `INT64` | `INT64` |
| `FLOAT` | `REAL` |
| `STRING` | `TEXT` |
| `VECTOR` | `VECTOR BLOB(n)` |

These mappings preserve the declared type for an empty column or a column
containing only `NA` (BDFL decision, 2026-12-27). Tables need at least one column. `NA` is SQL
`NULL` and a `NaN` scalar returns `TYPE_MISMATCH`, since SQLite would
store it as `NULL`.

### Nearest

`Connection.Nearest(name AS STRING, column AS STRING, query AS FLOAT[], model AS STRING, limit AS INTEGER) AS Data.DataFrame OR Error`
searches the named table in the main database. It reads the vectors and
their model names, then loads the selected rows. A missing vector is
skipped. Every other vector must have the requested model name in the
`<column>_model` text column.

The returned `score` uses the same cosine calculation as `Data.Nearest`.
Each vector is scored once, and no vector is discarded by a rounded
distance. The search does not change what `vector_init` set for the column.
Equal scores are ordered by ascending rowid, which is insertion order for a
table created by `SaveTable`. The result contains at most `limit` rows.

A nonpositive limit is `MISUSE`. An incompatible query dimension, a zero
or non-finite vector, or a different or missing model name is
`TYPE_MISMATCH`. A missing model column, a table without an accessible
rowid, or a table with an existing `score` column is `SCHEMA_ERROR`.
The rules for vector metadata and read-only connections are the same as
for other vector operations.
