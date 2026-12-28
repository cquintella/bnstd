// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNSqlite` engine without the C ABI: connections, prepared
//! statements and typed query rows over `rusqlite` (`bnsqlite.md`), shared
//! by the `bn_sqlite` provider.

pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
pub mod connection;
pub mod error;
pub(crate) mod file_id;
pub mod rows;
mod store_nearest;
mod table_store;
pub(crate) mod types;
pub mod vector;
mod vector_column;

pub use connection::{
    ConnectionState, PreparedStatement, begin, changes, close, commit, exec, last_insert_rowid,
    load_table, nearest, open_connection, prepare_vector_column, query, rollback, write_table,
};
pub use error::SqliteFailure;
pub use rows::{Cells, ColumnKind, MAX_RESULT_ROWS, QueryRows, ResultColumn};
pub use rusqlite::types::Value;
pub use store_nearest::Search;
pub use table_store::WritePlan;
pub use types::OpenMode;
