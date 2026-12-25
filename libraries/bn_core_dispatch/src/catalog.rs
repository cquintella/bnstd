// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNDispatch` contract names and texts, from this library's own catalog
//! (`catalog/dispatch.txt`, one `key = value` per line), generated at build
//! time with the core's generator.

/// The generated constants (one per entry) and entry table.
pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
}
