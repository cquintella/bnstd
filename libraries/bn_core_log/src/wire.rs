// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Lossless length-prefixed wire codec for passing `BNLog.Event` and
//! `BNLog.Apache` across ABI-0 as a single `STRING` without `AbiType::Struct`.
//!
//! Frame format: `<utf8-byte-len>:<utf8-bytes>` repeated once per field in
//! declaration order. Preserves empty strings, colons, newlines, multibyte
//! UTF-8, and embedded `U+0000`.

use crate::catalog;
use crate::error::LogFailure;
use crate::fields::FIELD_VALUE_MAX_BYTES;
use crate::records::{Apache, Event};

/// Decodes one `<byte_len>:<utf8_bytes>` frame from `rest`, advancing `rest`.
fn next_field<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (len_text, after_colon) = rest.split_once(':')?;
    if len_text.is_empty() || !len_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let byte_len: usize = len_text.parse().ok()?;
    let value = after_colon.get(..byte_len)?;
    *rest = after_colon.get(byte_len..)?;
    Some(value)
}

/// Validates a decoded string field's byte length before allocating a `String`.
fn checked_field(rest: &mut &str) -> Result<String, LogFailure> {
    let value = next_field(rest).ok_or(LogFailure::InvalidHandle)?;
    if value.len() > FIELD_VALUE_MAX_BYTES {
        return Err(LogFailure::InvalidString {
            what: catalog::text("what.field_value"),
            len: value.len(),
            max: FIELD_VALUE_MAX_BYTES,
        });
    }
    Ok(value.to_owned())
}

fn checked_i64(rest: &mut &str) -> Result<i64, LogFailure> {
    let text = next_field(rest).ok_or(LogFailure::InvalidHandle)?;
    if text.len() > 32 {
        return Err(LogFailure::InvalidHandle);
    }
    text.parse().map_err(|_| LogFailure::InvalidHandle)
}

/// Decodes a packed `BNLog.Event` (6 fields: `service`, `request_id`, `route`,
/// `user`, `detail`, `code`).
///
/// # Errors
///
/// Returns [`LogFailure::InvalidString`] if any string field exceeds
/// [`FIELD_VALUE_MAX_BYTES`], or [`LogFailure::InvalidHandle`] if the wire
/// payload is malformed or has trailing bytes.
pub fn decode_event(packed: &str) -> Result<Event, LogFailure> {
    let mut rest = packed;
    let service = checked_field(&mut rest)?;
    let request_id = checked_field(&mut rest)?;
    let route = checked_field(&mut rest)?;
    let user = checked_field(&mut rest)?;
    let detail = checked_field(&mut rest)?;
    let code = checked_i64(&mut rest)?;
    if !rest.is_empty() {
        return Err(LogFailure::InvalidHandle);
    }
    Ok(Event {
        service,
        request_id,
        route,
        user,
        detail,
        code,
    })
}

/// Decodes a packed `BNLog.Apache` (8 fields: `remote`, `method`, `path`,
/// `protocol`, `status`, `bytes`, `referrer`, `agent`).
///
/// # Errors
///
/// Returns [`LogFailure::InvalidString`] if any string field exceeds
/// [`FIELD_VALUE_MAX_BYTES`], or [`LogFailure::InvalidHandle`] if the wire
/// payload is malformed or has trailing bytes.
pub fn decode_apache(packed: &str) -> Result<Apache, LogFailure> {
    let mut rest = packed;
    let remote = checked_field(&mut rest)?;
    let method = checked_field(&mut rest)?;
    let path = checked_field(&mut rest)?;
    let protocol = checked_field(&mut rest)?;
    let status = checked_i64(&mut rest)?;
    let bytes = checked_i64(&mut rest)?;
    let referrer = checked_field(&mut rest)?;
    let agent = checked_field(&mut rest)?;
    if !rest.is_empty() {
        return Err(LogFailure::InvalidHandle);
    }
    Ok(Apache {
        remote,
        method,
        path,
        protocol,
        status,
        bytes,
        referrer,
        agent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(fields: &[&str]) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for field in fields {
            assert!(write!(out, "{}:{field}", field.len()).is_ok());
        }
        out
    }

    #[test]
    fn decodes_event_with_unicode_colons_newlines_and_nul() {
        let payload = pack(&["api:v1", "req\0id", "/ação", "ana\nbob", "ok😀", "-42"]);
        let Ok(event) = decode_event(&payload) else {
            unreachable!("valid event payload must decode");
        };
        assert_eq!(event.service, "api:v1");
        assert_eq!(event.request_id, "req\0id");
        assert_eq!(event.route, "/ação");
        assert_eq!(event.user, "ana\nbob");
        assert_eq!(event.detail, "ok😀");
        assert_eq!(event.code, -42);
    }

    #[test]
    fn decodes_apache_and_rejects_malformed_frames() {
        let payload = pack(&[
            "127.0.0.1",
            "GET",
            "/items?a=1",
            "HTTP/1.1",
            "200",
            "512",
            "https://example.org/r",
            "agent \"1\"",
        ]);
        let Ok(apache) = decode_apache(&payload) else {
            unreachable!("valid apache payload must decode");
        };
        assert_eq!(apache.remote, "127.0.0.1");
        assert_eq!(apache.status, 200);
        assert_eq!(apache.bytes, 512);
        assert_eq!(apache.agent, "agent \"1\"");

        assert!(decode_event("").is_err(), "empty payload rejected");
        assert!(
            decode_event("99:short").is_err(),
            "truncated payload rejected"
        );
        assert!(
            decode_event(&format!("{payload}0:")).is_err(),
            "trailing bytes rejected"
        );
        assert!(
            decode_event(&pack(&["", "", "", "", "", "nan"])).is_err(),
            "non-integer code rejected"
        );
        let big = "a".repeat(FIELD_VALUE_MAX_BYTES + 1);
        let over = pack(&[&big, "", "", "", "", "0"]);
        assert!(
            matches!(
                decode_event(&over),
                Err(LogFailure::InvalidString { max, .. }) if max == FIELD_VALUE_MAX_BYTES
            ),
            "oversized wire field must fail with InvalidString before cloning"
        );
    }
}
