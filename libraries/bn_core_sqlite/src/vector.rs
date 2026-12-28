// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `sqlite-vector` 1.2.0 on a connection: its functions and table-valued
//! functions compare vectors kept in `BLOB` cells.

use std::ffi::{c_char, c_int, c_void};

use rusqlite::{Connection, ffi};

use crate::error::SqliteFailure;

#[allow(unsafe_code, reason = "C ABI: the entry point of sqlite-vector")]
unsafe extern "C" {
    fn sqlite3_vector_init(
        database: *mut ffi::sqlite3,
        message: *mut *mut c_char,
        api: *const c_void,
    ) -> c_int;
}

/// Adds the vector functions to `connection`; a second call changes nothing.
/// It creates the table `_sqliteai_vector` in the database when it is missing.
///
/// # Errors
///
/// The failure of SQLite, such as a database that cannot be written.
pub fn register(connection: &Connection) -> Result<(), SqliteFailure> {
    // SAFETY: the handle is used only below, while `connection` is borrowed.
    #[allow(unsafe_code, reason = "C ABI: the handle of a borrowed connection")]
    let database = unsafe { connection.handle() };
    // SAFETY: `database` is open. The function is linked with this SQLite, so
    // it does not read `api`, and it accepts a null `message`, which it then
    // does not allocate. What it registers, SQLite frees with the connection.
    #[allow(unsafe_code, reason = "C ABI: the entry point of sqlite-vector")]
    let code = unsafe { sqlite3_vector_init(database, std::ptr::null_mut(), std::ptr::null()) };
    if code == ffi::SQLITE_OK {
        return Ok(());
    }
    Err(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None).into())
}

/// Checks the component count before a provider borrows the vector bytes.
///
/// # Errors
/// `TYPE_MISMATCH` for a count outside the vector module's supported range.
pub fn check_dimensions(count: usize) -> Result<(), SqliteFailure> {
    if (1..=crate::vector_column::MAX_DIMENSIONS as usize).contains(&count) {
        Ok(())
    } else {
        Err(SqliteFailure::TypeMismatch(
            crate::catalog::text("error.vector_size").to_owned(),
        ))
    }
}
