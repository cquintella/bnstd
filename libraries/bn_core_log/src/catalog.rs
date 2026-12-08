// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNLog` contract names and texts from `catalog/bnlog.txt`, compiled into
//! `bn_core_log` at build time with zero core dependencies.

/// The generated entry table from `catalog/bnlog.txt`.
pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
}

/// Returns the catalog value for `key`, or `""` if unknown (all keys are
/// verified against `catalog/bnlog.txt` by unit tests).
#[must_use]
pub fn text(key: &str) -> &'static str {
    generated::ENTRIES
        .binary_search_by_key(&key, |(entry, _)| *entry)
        .map_or("", |index| generated::ENTRIES[index].1)
}

/// Replaces each `{name}` placeholder in `text(key)` with its formatted value.
#[must_use]
pub fn fill(key: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut rendered = text(key).to_owned();
    for (name, value) in values {
        let placeholder = format!("{{{name}}}");
        rendered = rendered.replace(&placeholder, &value.to_string());
    }
    rendered
}

/// Returns the whitespace-separated words of `text(key)`.
pub fn words(key: &str) -> impl Iterator<Item = &'static str> {
    text(key).split_whitespace()
}

/// Every key the crate reads; verified against `catalog/bnlog.txt` in tests.
#[cfg(test)]
pub(crate) const KEYS: &[&str] = &[
    "format.json",
    "format.syslog",
    "syslog.nil",
    "format.apache",
    "apache.remote",
    "apache.method",
    "apache.path",
    "apache.protocol",
    "apache.status",
    "apache.bytes",
    "apache.referrer",
    "apache.user_agent",
    "apache.duration_ms",
    "apache.header_prefix",
    "apache.absent",
    "apache.zone",
    "apache.month",
    "sensitive.exact",
    "sensitive.marker",
    "error.invalid_format.message",
    "error.invalid_format.cause",
    "error.apache_level.message",
    "error.apache_level.cause",
    "error.capability.cause",
    "error.panic.cause",
    "what.label",
    "what.destination",
    "what.field_value",
    "what.level",
    "what.timeout",
    "destination.console",
    "destination.null",
    "capability.console",
    "capability.filesystem",
    "allows.console",
    "allows.filesystem",
    "event.service",
    "event.request_id",
    "event.route",
    "event.user",
    "event.detail",
    "event.code",
    "op.logger.panic",
    "op.logger.error",
    "op.logger.warn",
    "op.logger.info",
    "op.logger.http",
    "op.logger.verbose",
    "op.logger.debug",
    "op.logger.silly",
    "op.logger.new",
    "op.logger.access",
    "op.logger.set_level",
    "op.logger.set_defaults",
    "op.logger.set_access_defaults",
    "op.logger.flush",
    "op.logger.close",
];

#[cfg(test)]
mod tests {
    use super::{KEYS, generated, text};

    #[test]
    fn catalog_keys_match_the_data_file() {
        let mut found: Vec<&str> = Vec::new();
        for line in generated::RAW_CATALOG.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, _)) = trimmed.split_once('=') {
                found.push(key.trim());
            }
        }
        found.sort_unstable();
        for key in KEYS {
            assert!(found.contains(key), "bnlog.txt lacks {key}");
            assert!(!text(key).is_empty(), "empty value for {key}");
        }
    }
}
