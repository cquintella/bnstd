// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Static file serving for `BNWeb.Server`:
//! - `Server.Static(prefix, directory)`
//! - Path sanitization: `..`, absolute, `NUL`, and encoded separators rejected
//! - Symbolic links leaving the directory return 404
//! - Dot segments (`.git`, `.env`) are never served (404)
//! - No directory listing; directories serve `index.html` if present
//! - `Content-Type` from MIME data table
//! - Bounded size (HTTP 413)
//! - `ETag` and `Last-Modified` with conditional `304 Not Modified`
//! - `GET` and `HEAD` only (HTTP 405)

use std::path::{Path, PathBuf};

use bn_core_text::{civil, temporal};

/// In-memory representation of static file content and timestamp.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaticFileContent {
    pub bytes: Vec<u8>,
    pub mtime_secs: u64,
}

/// Errors produced by static file openers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StaticFileError {
    NotFound,
    Forbidden,
    TooLarge,
    Io(String),
}

/// Trait supplied by adapters to read static files with filesystem policy enforcement.
pub trait StaticFileOpener: Send + Sync {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError>;
}

/// What reads the files of a mount, shared with the threads that answer.
pub type SharedOpener = std::sync::Arc<dyn StaticFileOpener>;

/// A registered static mount point.
#[derive(Clone, Debug)]
pub struct StaticMount {
    pub prefix: String,
    pub directory: PathBuf,
    pub canonical_root: PathBuf,
}

impl StaticMount {
    /// Creates and validates a static mount point.
    pub fn new(prefix: &str, directory: &str) -> Result<Self, &'static str> {
        if prefix.is_empty() || !prefix.starts_with('/') {
            return Err("prefix must start with /");
        }
        if directory.is_empty() {
            return Err("directory cannot be empty");
        }
        let dir_path = PathBuf::from(directory);
        let canonical_root = std::fs::canonicalize(&dir_path)
            .map_err(|_| "static directory not found or invalid")?;
        if !canonical_root.is_dir() {
            return Err("static path is not a directory");
        }
        // Normalize prefix: "/" remains "/", others lose trailing slash.
        let prefix = if prefix == "/" {
            "/".to_string()
        } else {
            prefix.trim_end_matches('/').to_string()
        };
        Ok(Self {
            prefix,
            directory: dir_path,
            canonical_root,
        })
    }

    /// Checks if a request path matches this static mount.
    /// Returns the relative subpath if matched.
    #[must_use]
    pub(crate) fn match_path<'a>(&self, path: &'a str) -> Option<&'a str> {
        if self.prefix == "/" {
            let sub = path.strip_prefix('/').unwrap_or(path);
            return Some(sub);
        }
        if path == self.prefix {
            return Some("");
        }
        let with_slash = format!("{}/", self.prefix);
        if let Some(sub) = path.strip_prefix(&with_slash) {
            return Some(sub);
        }
        None
    }
}

/// Result of static path sanitization.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SanitizationError {
    BadRequest(&'static str),
    NotFound,
}

/// Sanitizes a request subpath against path traversal, encoded separators, and dotfiles.
pub(crate) fn sanitize_subpath(
    raw_target: &str,
    subpath: &str,
) -> Result<PathBuf, SanitizationError> {
    // 1. Encoded separators or NUL check on the raw target
    if raw_target.contains("%2f")
        || raw_target.contains("%2F")
        || raw_target.contains("%5c")
        || raw_target.contains("%5C")
        || raw_target.contains('\0')
        || raw_target.contains("%00")
    {
        return Err(SanitizationError::BadRequest(
            "encoded separator or NUL is rejected",
        ));
    }

    let trimmed = subpath.trim_start_matches('/');
    if trimmed.is_empty() {
        return Ok(PathBuf::from("index.html"));
    }

    let mut clean = PathBuf::new();
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() {
            continue;
        }
        if segment == ".." {
            return Err(SanitizationError::BadRequest("path traversal is rejected"));
        }
        if segment == "." {
            continue;
        }
        // Dotfiles or hidden segments (.git, .env, etc.) are never served (404)
        if segment.starts_with('.') {
            return Err(SanitizationError::NotFound);
        }
        // Drive letters or colons on Windows
        if segment.contains(':') {
            return Err(SanitizationError::BadRequest("invalid path segment"));
        }
        clean.push(segment);
    }

    if clean.as_os_str().is_empty() {
        Ok(PathBuf::from("index.html"))
    } else {
        Ok(clean)
    }
}

/// Resolves MIME Content-Type from file extension using static table.
#[must_use]
pub(crate) fn mime_type_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("txt" | "text" | "log") => "text/plain; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("webp") => "image/webp",
        Some("wasm") => "application/wasm",
        Some("pdf") => "application/pdf",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        Some("tar") => "application/x-tar",
        Some("mp3") => "audio/mpeg",
        Some("mp4") => "video/mp4",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        _ => "application/octet-stream",
    }
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const SECOND_MS: u32 = 1_000;
const DAY_SECONDS: u64 = 86_400;
/// The last second HTTP can write: its year has four digits.
const LAST_SECOND: u64 = 253_402_300_799;
/// `DAYS` index of 1970-01-01, a Thursday.
const EPOCH_WEEK_DAY: u64 = 4;

/// Formats unix timestamp as RFC 7231 IMF-fixdate (e.g. `Sun, 06 Nov 1994 08:49:37 GMT`).
/// A time after the year 9999 is written as its last second.
#[must_use]
pub(crate) fn format_http_date(secs_since_epoch: u64) -> String {
    let seconds = secs_since_epoch.min(LAST_SECOND);
    let days = seconds / DAY_SECONDS;
    let week_day = DAYS
        .iter()
        .cycle()
        .nth(usize::try_from((days + EPOCH_WEEK_DAY) % 7).unwrap_or_default())
        .copied()
        .unwrap_or_default();
    // Both fit: `seconds` is at most the last second of the year 9999.
    let date = civil::civil_from_days(i32::try_from(days).unwrap_or(i32::MAX));
    let in_day = u32::try_from(seconds % DAY_SECONDS).unwrap_or_default();
    let (hour, minute, second, _) = civil::civil_time(in_day * SECOND_MS);
    let month = MONTHS
        .iter()
        .zip(1..)
        .find_map(|(name, number)| (number == date.month).then_some(*name))
        .unwrap_or_default();
    format!(
        "{week_day}, {:02} {month} {:04} {hour:02}:{minute:02}:{second:02} GMT",
        date.day, date.year
    )
}

/// Parses an RFC 7231 HTTP date string into seconds since epoch; `None` for a
/// date or a time that does not exist.
#[must_use]
pub(crate) fn parse_http_date(s: &str) -> Option<u64> {
    let mut parts = s.split_whitespace();
    let _week_day = parts.next()?;
    let day = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = MONTHS
        .iter()
        .zip(1..)
        .find_map(|(month, number)| (*month == name).then_some(number))?;
    let year = parts.next()?.parse().ok()?;
    let clock = parts.next()?;
    if parts.next()? != "GMT" || parts.next().is_some() {
        return None;
    }
    let days = u64::try_from(civil::days_from_civil(year, month, day)?).ok()?;
    let millis = temporal::parse_hms(clock, false)?;
    Some(days * DAY_SECONDS + u64::from(millis / SECOND_MS))
}

/// Outcome of serving a static file.
#[derive(Clone, Debug)]
pub enum StaticServeOutcome {
    Ok {
        status: u16,
        content_type: &'static str,
        content_length: usize,
        etag: String,
        last_modified: String,
        body: Vec<u8>,
    },
    NotModified {
        etag: String,
        last_modified: String,
    },
    MethodNotAllowed,
    BadRequest(&'static str),
    PayloadTooLarge,
    NotFound,
    Forbidden,
    InternalError(String),
}

/// Evaluates static file serving for a request.
#[allow(clippy::too_many_arguments)]
pub fn serve_static_file(
    mount: &StaticMount,
    raw_target: &str,
    subpath: &str,
    method: &str,
    if_none_match: Option<&str>,
    if_modified_since: Option<&str>,
    max_body_bytes: usize,
    opener: &dyn StaticFileOpener,
) -> StaticServeOutcome {
    if method != "GET" && method != "HEAD" {
        return StaticServeOutcome::MethodNotAllowed;
    }

    let sanitized = match sanitize_subpath(raw_target, subpath) {
        Ok(path) => path,
        Err(SanitizationError::BadRequest(msg)) => return StaticServeOutcome::BadRequest(msg),
        Err(SanitizationError::NotFound) => return StaticServeOutcome::NotFound,
    };

    let mut candidate = mount.directory.join(&sanitized);

    // If candidate path is a directory, serve index.html (no listing)
    if candidate.is_dir() {
        candidate = candidate.join("index.html");
    }

    // Symbolic link check: canonicalized target must reside inside mount.canonical_root
    let canonical = match std::fs::canonicalize(&candidate) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return StaticServeOutcome::NotFound;
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return StaticServeOutcome::Forbidden;
        }
        Err(e) => return StaticServeOutcome::InternalError(e.to_string()),
    };

    if !canonical.starts_with(&mount.canonical_root) {
        // Symbolic link escaping directory root returns 404 per specification
        return StaticServeOutcome::NotFound;
    }

    let content = match opener.read_file(&canonical, max_body_bytes) {
        Ok(c) => c,
        Err(StaticFileError::NotFound) => return StaticServeOutcome::NotFound,
        Err(StaticFileError::Forbidden) => return StaticServeOutcome::Forbidden,
        Err(StaticFileError::TooLarge) => return StaticServeOutcome::PayloadTooLarge,
        Err(StaticFileError::Io(err)) => return StaticServeOutcome::InternalError(err),
    };

    let etag = format!("\"{:x}-{:x}\"", content.bytes.len(), content.mtime_secs);
    let last_modified = format_http_date(content.mtime_secs);

    // Conditional GET: If-None-Match
    if let Some(inm) = if_none_match {
        let matches = inm
            .split(',')
            .any(|item| item.trim() == "*" || item.trim() == etag);
        if matches {
            return StaticServeOutcome::NotModified {
                etag,
                last_modified,
            };
        }
    } else if let Some(ims) = if_modified_since
        && let Some(header_time) = parse_http_date(ims)
        && header_time >= content.mtime_secs
    {
        return StaticServeOutcome::NotModified {
            etag,
            last_modified,
        };
    }

    let content_type = mime_type_for_path(&canonical);
    let content_length = content.bytes.len();
    let body = if method == "HEAD" {
        Vec::new()
    } else {
        content.bytes
    };

    StaticServeOutcome::Ok {
        status: 200,
        content_type,
        content_length,
        etag,
        last_modified,
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_date_round_trips() {
        let now = 1_729_166_977; // Sample timestamp
        let formatted = format_http_date(now);
        let parsed = parse_http_date(&formatted).expect("parsed date");
        assert_eq!(now, parsed);
    }

    #[test]
    fn mime_type_detection() {
        assert_eq!(
            mime_type_for_path(Path::new("file.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("style.css")),
            "text/css; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("app.js")),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(
            mime_type_for_path(Path::new("data.json")),
            "application/json"
        );
        assert_eq!(mime_type_for_path(Path::new("image.png")), "image/png");
        assert_eq!(mime_type_for_path(Path::new("image.svg")), "image/svg+xml");
        assert_eq!(
            mime_type_for_path(Path::new("unknown.xyz")),
            "application/octet-stream"
        );
    }

    #[test]
    fn path_sanitization_rejections() {
        // Path traversal
        assert!(matches!(
            sanitize_subpath("/static/../secret", "../secret"),
            Err(SanitizationError::BadRequest(_))
        ));
        // Encoded separators
        assert!(matches!(
            sanitize_subpath("/static/%2e%2e%2fsecret", "..%2fsecret"),
            Err(SanitizationError::BadRequest(_))
        ));
        assert!(matches!(
            sanitize_subpath("/static/%5cetc%5cpasswd", "%5cetc%5cpasswd"),
            Err(SanitizationError::BadRequest(_))
        ));
        // NUL
        assert!(matches!(
            sanitize_subpath("/static/foo\0bar", "foo\0bar"),
            Err(SanitizationError::BadRequest(_))
        ));
        // Dotfiles return 404
        assert_eq!(
            sanitize_subpath("/static/.git/config", ".git/config"),
            Err(SanitizationError::NotFound)
        );
        assert_eq!(
            sanitize_subpath("/static/.env", ".env"),
            Err(SanitizationError::NotFound)
        );
    }

    #[test]
    fn static_mount_matching() {
        let temp = std::env::temp_dir();
        let mount = StaticMount::new("/assets", temp.to_str().unwrap()).unwrap();
        assert_eq!(mount.match_path("/assets/app.js"), Some("app.js"));
        assert_eq!(mount.match_path("/assets"), Some(""));
        assert_eq!(mount.match_path("/assets/"), Some(""));
        assert_eq!(mount.match_path("/assets_other"), None);
    }
}
