// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The dates of static files are the core's civil time: `Last-Modified` and
//! `If-Modified-Since` agree with `bn_core_text` from 1970 to 9999, and a date
//! that does not exist is no date.

#![allow(clippy::expect_used, clippy::panic, reason = "integration test")]

use std::path::Path;

use bn_core_text::civil::{civil_from_days, days_from_civil};
use bn_core_web::web::{
    StaticFileContent, StaticFileError, StaticFileOpener, StaticMount, StaticServeOutcome,
    serve_static_file,
};
use bn_provider_test::ScratchDir;

const DAY_SECONDS: u64 = 86_400;
const NOON: u64 = 12 * 3_600 + 34 * 60 + 56;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// The first day of 1970 was a Thursday.
const WEEK: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// A file whose time is this one: no file system holds times up to 9999.
struct Modified(u64);

impl StaticFileOpener for Modified {
    fn read_file(&self, _: &Path, _: usize) -> Result<StaticFileContent, StaticFileError> {
        Ok(StaticFileContent {
            bytes: b"page".to_vec(),
            mtime_secs: self.0,
        })
    }
}

struct Site {
    mount: StaticMount,
    _directory: ScratchDir,
}

impl Site {
    fn new(label: &str) -> Self {
        let directory = ScratchDir::new(label);
        std::fs::write(directory.join("page.txt"), "page").expect("write the page");
        let root = directory.path().to_str().expect("a UTF-8 path");
        Self {
            mount: StaticMount::new("/", root).expect("mount"),
            _directory: directory,
        }
    }

    /// `Last-Modified` of a file modified at `time`, and whether the answer to
    /// `since` is `304`.
    fn get(&self, time: u64, since: Option<&str>) -> (String, bool) {
        let file = Modified(time);
        match serve_static_file(
            &self.mount,
            "/page.txt",
            "page.txt",
            "GET",
            None,
            since,
            64,
            &file,
        ) {
            StaticServeOutcome::Ok { last_modified, .. } => (last_modified, false),
            StaticServeOutcome::NotModified { last_modified, .. } => (last_modified, true),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn file_dates_agree_with_the_core_from_1970_to_9999() {
    let site = Site::new("civil-years");
    for year in 1970..=9999 {
        for (month, day) in [(1, 1), (2, 28), (2, 29), (3, 1), (12, 31)] {
            let Some(days) = days_from_civil(year, month, day) else {
                assert_eq!((month, day), (2, 29), "only a leap day may not exist");
                continue;
            };
            let days = u64::try_from(days).expect("after 1970");
            let time = days * DAY_SECONDS + NOON;
            let week_day = WEEK[usize::try_from(days % 7).expect("a week day")];
            let name = MONTHS[usize::try_from(month - 1).expect("a month")];
            let text = format!("{week_day}, {day:02} {name} {year:04} 12:34:56 GMT");
            assert_eq!(
                site.get(time, Some(&text)),
                (text.clone(), true),
                "same time"
            );
            assert!(
                !site.get(time + 1, Some(&text)).1,
                "{text}: modified after it"
            );
        }
    }
    let last = civil_from_days(days_from_civil(9999, 12, 31).expect("the last day"));
    assert_eq!((last.year, last.month, last.day), (9999, 12, 31));
}

#[test]
fn a_date_that_does_not_exist_is_ignored() {
    let site = Site::new("civil-invalid");
    for text in [
        "Sun, 00 Mar 2094 08:49:37 GMT",
        "Sun, 00 Nov 1994 08:49:37 GMT",
        "Sun, 31 Nov 2094 08:49:37 GMT",
        "Sun, 29 Feb 2100 08:49:37 GMT",
        "Sun, 06 Nov 2094 24:00:00 GMT",
        "Sun, 06 Nov 2094 08:60:37 GMT",
        "Sun, 06 Nov 2094 08:49:61 GMT",
        "Sun, 06 Nov 10000 08:49:37 GMT",
        "Sun, 06 Nov 9223372036854775807 08:49:37 GMT",
        "Sun, 06 Nov 2094 08:49 GMT",
        "Sun, 4294967295 Nov 2094 08:49:37 GMT",
        "",
    ] {
        assert!(!site.get(1, Some(text)).1, "{text:?} is no date");
    }
}

#[test]
fn a_time_after_9999_is_written_as_the_last_one() {
    let site = Site::new("civil-late");
    assert_eq!(
        site.get(u64::MAX, None).0,
        "Fri, 31 Dec 9999 23:59:59 GMT",
        "the last date HTTP can write"
    );
}
