// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Consolidated static library archive `libbn_std.a` bundling all migrated
//! standard libraries (`bn_crypto`, `bn_json`, `bn_compress`, `bn_sqlite`,
//! `bn_data`, `bn_web`, `bn_log`).

#![allow(
    unused_imports,
    unreachable_pub,
    reason = "the re-exports keep each library linked into the archive"
)]

pub use bn_compress as compress;
pub use bn_crypto as crypto;
pub use bn_data as data;
pub use bn_dispatch as dispatch;
pub use bn_ffi as ffi;
pub use bn_json as json;
pub use bn_log as log;
pub use bn_math as math;
pub use bn_sqlite as sqlite;
pub use bn_web as web;

/// A marker function ensuring the archive is live and non-empty.
#[allow(unsafe_code, reason = "an unmangled C symbol needs `no_mangle`")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_std_archive_version() -> u32 {
    1
}
