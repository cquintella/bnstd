// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` contract names and texts, from this library's own catalog
//! (`catalog/web.txt`, one `key = value` per line), generated at build
//! time with the core's generator. Code refers to a key; the value lives
//! only in the data file.

/// The generated constants (one per entry) and entry table.
pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
}

/// The domain of this catalog.
const DOMAIN: &str = "web";
const ABI_DOMAIN: &str = "web_abi";

/// The value of `key`.
///
/// # Panics
///
/// When the catalog has no such entry: a defect of the caller.
#[must_use]
pub fn text(key: &str) -> &'static str {
    let index = generated::ENTRIES
        .binary_search_by(|(domain, entry, _)| (*domain, *entry).cmp(&(DOMAIN, key)))
        .or_else(|_| {
            generated::ENTRIES
                .binary_search_by(|(domain, entry, _)| (*domain, *entry).cmp(&(ABI_DOMAIN, key)))
        })
        .unwrap_or_else(|_| panic!("{DOMAIN}:{key}"));
    generated::ENTRIES[index].2
}

/// The text of `key` with each `{name}` replaced by its value.
#[must_use]
pub fn fill(key: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
    bn_catalog::format(text(key), values)
}

/// The whitespace-separated words of `key`.
pub fn words(key: &str) -> impl Iterator<Item = &'static str> {
    text(key).split_whitespace()
}
