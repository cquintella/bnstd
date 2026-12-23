// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Bounded access-log queue and URL sanitization for `BNWeb` → `BNLog.Logger`.

use std::collections::VecDeque;

const MAX_QUEUED_RECORDS: usize = 4096;

/// Structured HTTP access record drained by `BNWeb.bn` into a `BNLog.Logger`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessLogRecord {
    pub remote: String,
    pub method: String,
    pub path: String,
    pub protocol: String,
    pub status: i64,
    pub bytes: i64,
    pub referrer: String,
    pub agent: String,
}

/// Bounded queue pairing a native `Server`/`Client` with its BN-owned `Log.Logger` slot.
#[derive(Debug, Default)]
pub struct AccessLogQueue {
    slot: Option<i32>,
    records: VecDeque<AccessLogRecord>,
}

impl AccessLogQueue {
    pub fn attach_slot(&mut self, slot: i32) {
        self.slot = (slot > 0).then_some(slot);
        if self.slot.is_none() {
            self.records.clear();
        }
    }

    #[must_use]
    pub fn slot(&self) -> i32 {
        self.slot.unwrap_or(-1)
    }

    pub fn push(&mut self, record: AccessLogRecord) {
        if self.slot.is_none() {
            return;
        }
        if self.records.len() >= MAX_QUEUED_RECORDS {
            let _ = self.records.pop_front();
        }
        self.records.push_back(record);
    }

    #[must_use]
    pub fn has_records(&self) -> bool {
        !self.records.is_empty()
    }

    pub fn pop(&mut self) -> Option<AccessLogRecord> {
        self.records.pop_front()
    }
}

/// Strips query and fragment from a request target path.
#[must_use]
pub fn sanitized_path(target: &str) -> String {
    let base = target.split(['?', '#']).next().unwrap_or("");
    if base.is_empty() {
        "/".to_owned()
    } else {
        base.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{AccessLogQueue, AccessLogRecord, sanitized_path};
    use crate::web::sanitized_url_parts;

    #[test]
    fn sanitized_url_strips_userinfo_query_and_fragment() {
        let (host, path) =
            sanitized_url_parts("https://alice:secret@example.com:8443/api/items?token=abc#frag");
        assert_eq!(host, "example.com");
        assert_eq!(path, "/api/items");

        let (v6, root) = sanitized_url_parts("http://[::1]:8080?x=1");
        assert_eq!(v6, "[::1]");
        assert_eq!(root, "/");
    }

    #[test]
    fn sanitized_path_strips_query_and_defaults_to_slash() {
        assert_eq!(sanitized_path("/hello?secret=1#top"), "/hello");
        assert_eq!(sanitized_path(""), "/");
    }

    #[test]
    fn queue_ignores_records_until_slot_attached() {
        let mut queue = AccessLogQueue::default();
        assert_eq!(queue.slot(), -1);
        queue.push(AccessLogRecord::default());
        assert!(!queue.has_records());

        queue.attach_slot(7);
        assert_eq!(queue.slot(), 7);
        queue.push(AccessLogRecord {
            method: "GET".into(),
            path: "/ok".into(),
            status: 200,
            ..AccessLogRecord::default()
        });
        assert!(queue.has_records());
        let rec = queue.pop().expect("queued record");
        assert_eq!(rec.method, "GET");
        assert_eq!(rec.path, "/ok");
        assert_eq!(rec.status, 200);
        assert!(!queue.has_records());
    }
}
