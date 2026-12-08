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

use crate::error::LogFailure;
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

/// Decodes a packed `BNLog.Event` (6 fields: `service`, `request_id`, `route`,
/// `user`, `detail`, `code`).
///
/// # Errors
///
/// Returns [`LogFailure::InvalidHandle`] if the wire payload is malformed or
/// has trailing bytes.
pub fn decode_event(packed: &str) -> Result<Event, LogFailure> {
    let mut rest = packed;
    let service = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let request_id = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let route = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let user = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let detail = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let code_text = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    if !rest.is_empty() {
        return Err(LogFailure::InvalidHandle);
    }
    let code: i64 = code_text.parse().map_err(|_| LogFailure::InvalidHandle)?;
    Ok(Event {
        service: service.to_owned(),
        request_id: request_id.to_owned(),
        route: route.to_owned(),
        user: user.to_owned(),
        detail: detail.to_owned(),
        code,
    })
}

/// Decodes a packed `BNLog.Apache` (8 fields: `remote`, `method`, `path`,
/// `protocol`, `status`, `bytes`, `referrer`, `agent`).
///
/// # Errors
///
/// Returns [`LogFailure::InvalidHandle`] if the wire payload is malformed or
/// has trailing bytes.
pub fn decode_apache(packed: &str) -> Result<Apache, LogFailure> {
    let mut rest = packed;
    let remote = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let method = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let path = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let protocol = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let status_text = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let bytes_text = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let referrer = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    let agent = next_field(&mut rest).ok_or(LogFailure::InvalidHandle)?;
    if !rest.is_empty() {
        return Err(LogFailure::InvalidHandle);
    }
    let status: i64 = status_text.parse().map_err(|_| LogFailure::InvalidHandle)?;
    let bytes: i64 = bytes_text.parse().map_err(|_| LogFailure::InvalidHandle)?;
    Ok(Apache {
        remote: remote.to_owned(),
        method: method.to_owned(),
        path: path.to_owned(),
        protocol: protocol.to_owned(),
        status,
        bytes,
        referrer: referrer.to_owned(),
        agent: agent.to_owned(),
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
    }
}
