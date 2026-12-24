// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `BNWeb.Client` that read or write a file: `PutFile*` and
//! `Download*` (WEB-FILES-1).
//!
//! Every file read and atomic staged write goes strictly through
//! `bn_provider_abi::host_file` so `HOST.FileSystem` governs all paths and
//! failed transfers leave no partial file behind.

use std::ffi::c_char;
use std::io::Write as _;
use std::path::Path;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host_file::{HostFileError, HostHandle, with_host_io};
use bn_provider_abi::member;

use super::client_transfer::Sent;
use super::handles::{ReplyValue, active_client, publish};
use super::outcome::{Done, Fail, text};
use super::static_reader::read_static_with_ctx;
use crate::catalog::generated::web as txt;
use crate::web::ClientReply;
use crate::web::static_files::StaticFileError;
use crate::web_error::WebFailure;

/// The statuses of a reply whose body is the file asked for.
const SUCCESS: std::ops::RangeInclusive<u16> = 200..=299;
/// The status of a reply that carries the range asked for.
const PARTIAL_CONTENT: u16 = 206;
const CONTENT_RANGE: &str = "content-range";
const BYTES_UNIT: &str = "bytes";

#[derive(Clone, Copy, Eq, PartialEq)]
enum DownloadMode {
    CreateNew,
    Replace,
    Resume,
    Decoded,
}

fn map_host_file_error(err: HostFileError) -> WebFailure {
    let io_err = err.into_io_error();
    match io_err.kind() {
        std::io::ErrorKind::AlreadyExists => {
            WebFailure::AlreadyExists(txt::MSG_DESTINATION_FILE_ALREADY_EXISTS.into())
        }
        std::io::ErrorKind::NotFound => WebFailure::NotFound(io_err.to_string()),
        _ => WebFailure::FileFailed(io_err.to_string()),
    }
}

fn write_staged_file(
    ctx: &bn_ctx,
    path: &str,
    replace: bool,
    chunks: &[&[u8]],
) -> Result<(), WebFailure> {
    let mut handle = HostHandle::create_staged(ctx, path, replace).map_err(map_host_file_error)?;
    let write_res: std::io::Result<()> = with_host_io(ctx, || {
        for chunk in chunks {
            handle.write_all(chunk)?;
        }
        Ok(())
    });
    if let Err(err) = write_res {
        let _ = handle.discard(ctx);
        return Err(WebFailure::FileFailed(err.to_string()));
    }
    handle.commit(ctx).map_err(map_host_file_error)
}

/// The failure of the file a `PutFile*` sends.
fn sent_file_failure(path: &str, limit: usize, error: StaticFileError) -> WebFailure {
    match error {
        StaticFileError::NotFound => {
            WebFailure::NotFound(crate::catalog::fill("msg.file_missing", &[("path", &path)]))
        }
        StaticFileError::TooLarge => WebFailure::TooLarge {
            what: crate::web_error::SizeLimit::RequestBody,
            limit,
        },
        StaticFileError::Forbidden => {
            WebFailure::FileFailed(crate::catalog::fill("msg.file_denied", &[("path", &path)]))
        }
        StaticFileError::Io(message) => WebFailure::FileFailed(message),
    }
}

/// The bytes `DownloadResume` continues from: none when there is no local file.
/// A file that is there and cannot be taken is a failure, or the transfer would
/// start over on top of it.
fn local_part(ctx: &bn_ctx, path: &str, maximum: usize) -> Result<Vec<u8>, WebFailure> {
    match read_static_with_ctx(ctx, Path::new(path), maximum) {
        Ok(file) => Ok(file.bytes),
        Err(StaticFileError::NotFound) => Ok(Vec::new()),
        Err(StaticFileError::TooLarge) => Err(WebFailure::BodyLimitExceeded(maximum.to_string())),
        Err(StaticFileError::Forbidden) => Err(WebFailure::FileFailed(crate::catalog::fill(
            "msg.file_denied",
            &[("path", &path)],
        ))),
        Err(StaticFileError::Io(message)) => Err(WebFailure::FileFailed(message)),
    }
}

/// Whether the only `Content-Range` of `reply` says that its body is the rest of
/// a file of which `local` bytes are here: it starts at `local`, is as long as the
/// range and reaches the end of the file when the server says where that is.
fn follows(reply: &ClientReply, local: usize) -> bool {
    let mut ranges = reply
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(CONTENT_RANGE));
    let (Some((_, range)), None) = (ranges.next(), ranges.next()) else {
        return false;
    };
    let Some((start, end, total)) = byte_range(range) else {
        return false;
    };
    let size = local.saturating_add(reply.body.len());
    // A range names its last byte, so an empty part cannot be written as one.
    start == local && end.checked_add(1) == Some(size) && total.is_none_or(|total| total == size)
}

/// The first byte, the last byte and the size of `bytes 8-11/12`; the size is
/// `None` for `*`.
fn byte_range(range: &str) -> Option<(usize, usize, Option<usize>)> {
    let (unit, range) = range.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case(BYTES_UNIT) {
        return None;
    }
    let (part, total) = range.split_once('/')?;
    let (start, end) = part.split_once('-')?;
    let total = match total {
        "*" => None,
        total => Some(digits(total)?),
    };
    Some((digits(start)?, digits(end)?, total))
}

/// A number written with digits only; `str::parse` alone takes a sign.
fn digits(text: &str) -> Option<usize> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

/// The arguments the file members share.
#[derive(Clone, Copy)]
struct FileTransfer {
    client: u64,
    url: *const c_char,
    path: *const c_char,
    headers: Option<u64>,
    maximum: i32,
}

impl FileTransfer {
    fn put(self, ctx: &bn_ctx, content_type: *const c_char) -> Done<u64> {
        let (url, path) = (text(ctx, self.url)?, text(ctx, self.path)?);
        let content_type = text(ctx, content_type)?;
        active_client(ctx, self.client)?;
        let limit = crate::web_limits().max_body_bytes;
        let file = read_static_with_ctx(ctx, Path::new(path), limit)
            .map_err(|error| sent_file_failure(path, limit, error))?;
        let sent = Sent::plain(self.client, "PUT", url, self.headers, self.maximum);
        Sent {
            body: &file.bytes,
            content_type: Some(content_type),
            ..sent
        }
        .send(ctx)
    }

    fn download(self, ctx: &bn_ctx, mode: DownloadMode) -> Done<u64> {
        let (url, path) = (text(ctx, self.url)?, text(ctx, self.path)?);
        let maximum = crate::web::client::body_maximum(i64::from(self.maximum))?;
        let existing = if mode == DownloadMode::Resume {
            local_part(ctx, path, maximum)?
        } else {
            Vec::new()
        };
        let range = format!("bytes={}-", existing.len());
        let range = [("range", range.as_str())];
        let sent = Sent::plain(self.client, "GET", url, self.headers, self.maximum);
        let reply = Sent {
            defaults: if existing.is_empty() { &[] } else { &range },
            decoded: mode == DownloadMode::Decoded,
            ..sent
        }
        .reply(ctx)?;
        if !SUCCESS.contains(&reply.status) {
            return Err(WebFailure::HttpStatus(i128::from(reply.status)).into());
        }
        if mode == DownloadMode::Resume
            && reply.status == PARTIAL_CONTENT
            && !follows(&reply, existing.len())
        {
            return Err(WebFailure::HttpFailed(
                crate::catalog::text("client.part_does_not_follow").into(),
            )
            .into());
        }
        let kept: &[u8] = if reply.status == PARTIAL_CONTENT {
            &existing
        } else {
            &[]
        };
        let total = kept.len().saturating_add(reply.body.len());
        crate::web::client::check_body_total(total, maximum)?;
        let replace = matches!(mode, DownloadMode::Replace | DownloadMode::Resume);
        write_staged_file(ctx, path, replace, &[kept, &reply.body])?;
        publish(ctx, ReplyValue(reply))
    }
}

member!(
    bn_web_client_put_file(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.PutFile",
    |ctx| FileTransfer { client, url, path, headers: None, maximum }.put(ctx, content_type)
);

member!(
    bn_web_client_put_file_with_headers(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PutFileWithHeaders",
    |ctx| FileTransfer { client, url, path, headers: Some(headers), maximum }.put(ctx, content_type)
);

member!(
    bn_web_client_download(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.Download",
    |ctx| FileTransfer { client, url, path, headers: None, maximum }.download(ctx, DownloadMode::CreateNew)
);

member!(
    bn_web_client_download_with_headers(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.DownloadWithHeaders",
    |ctx| FileTransfer { client, url, path, headers: Some(headers), maximum }.download(ctx, DownloadMode::CreateNew)
);

member!(
    bn_web_client_download_replace(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.DownloadReplace",
    |ctx| FileTransfer { client, url, path, headers: None, maximum }.download(ctx, DownloadMode::Replace)
);

member!(
    bn_web_client_download_replace_with_headers(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.DownloadReplaceWithHeaders",
    |ctx| FileTransfer { client, url, path, headers: Some(headers), maximum }.download(ctx, DownloadMode::Replace)
);

member!(
    bn_web_client_download_resume(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.DownloadResume",
    |ctx| FileTransfer { client, url, path, headers: None, maximum }.download(ctx, DownloadMode::Resume)
);

member!(
    bn_web_client_download_resume_with_headers(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.DownloadResumeWithHeaders",
    |ctx| FileTransfer { client, url, path, headers: Some(headers), maximum }.download(ctx, DownloadMode::Resume)
);

member!(
    bn_web_client_download_decoded(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.DownloadDecoded",
    |ctx| FileTransfer { client, url, path, headers: None, maximum }.download(ctx, DownloadMode::Decoded)
);

member!(
    bn_web_client_download_decoded_with_headers(
        client: u64,
        url: *const c_char,
        path: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.DownloadDecodedWithHeaders",
    |ctx| FileTransfer { client, url, path, headers: Some(headers), maximum }.download(ctx, DownloadMode::Decoded)
);
