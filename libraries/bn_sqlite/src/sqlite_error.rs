// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Structured error reporting for `BNSqlite`: a failure goes to the call's context.

pub use bn_core_sqlite::SqliteFailure;

pub(crate) trait SqliteReport {
    fn report(&self, ctx: *const bn_abi::bn_ctx, operation: &str) -> i32;
}

impl SqliteReport for SqliteFailure {
    fn report(&self, ctx: *const bn_abi::bn_ctx, operation: &str) -> i32 {
        bn_abi::report_failure(ctx, self.code(), operation, &self.message(), &self.cause())
    }
}
