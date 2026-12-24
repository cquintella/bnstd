// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `Client.PutFile*` and `Client.Download*` (WEB-FILES-1).
//!
//! Every file read and atomic staged write goes strictly through
//! `bn_provider_abi::host_file` so `HOST.FileSystem` governs all paths and
//! failed transfers leave no partial file behind.

use crate::catalog::generated::web as txt;
use std::ffi::c_char;
use std::io::Write as _;

use bn_provider_abi::host_file::{HostFileError, HostHandle, with_host_io};

use super::client_transfer::{do_client_transfer, run_client_transfer_reply};
use super::{
    CLIENT_REPLY_ARC_CLASS, WebFailure, arc_register, bn_ctx, bn_web_client_reply_destroy, guarded,
    read_static_with_ctx, record_failure, string_text, with_ctx, write_handle,
};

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

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring PutFile export parameters"
)]
fn client_put_file(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    let (Some(url_str), Some(path_str)) = (string_text(ctx, url), string_text(ctx, path)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(txt::MSG_INVALID_URL_OR_PATH.into()),
        );
    };
    if let Err(err) = super::active_client(ctx, client_handle) {
        return record_failure(ctx, operation, &err);
    }
    let body_limit = crate::web_limits().max_body_bytes;
    let file_bytes = match with_ctx(ctx, |c| {
        let Some(c) = c else {
            return Err(WebFailure::FileFailed(txt::MSG_MISSING_HOST_CONTEXT.into()));
        };
        read_static_with_ctx(c, std::path::Path::new(&path_str), body_limit)
            .map(|file| file.bytes)
            .map_err(|err| match err {
                crate::web::static_files::StaticFileError::NotFound => WebFailure::NotFound(
                    crate::catalog::fill("msg.file_missing", &[("path", &path_str)]),
                ),
                crate::web::static_files::StaticFileError::TooLarge => WebFailure::TooLarge {
                    what: crate::web_error::SizeLimit::RequestBody,
                    limit: body_limit,
                },
                crate::web::static_files::StaticFileError::Forbidden => WebFailure::FileFailed(
                    crate::catalog::fill("msg.file_denied", &[("path", &path_str)]),
                ),
                crate::web::static_files::StaticFileError::Io(msg) => WebFailure::FileFailed(msg),
            })
    }) {
        Ok(bytes) => bytes,
        Err(err) => return record_failure(ctx, operation, &err),
    };
    let ct = string_text(ctx, content_type);
    do_client_transfer(
        ctx,
        operation,
        client_handle,
        "PUT",
        &url_str,
        &file_bytes,
        ct.as_deref(),
        headers,
        maximum,
        out_reply,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring Download* export parameters"
)]
fn client_download(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    headers: u64,
    maximum: i32,
    mode: DownloadMode,
    out_reply: *mut u64,
) -> i32 {
    let (Some(url_str), Some(path_str)) = (string_text(ctx, url), string_text(ctx, path)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(txt::MSG_INVALID_URL_OR_PATH.into()),
        );
    };
    let max_bytes = match crate::web::client::body_maximum(i64::from(maximum)) {
        Ok(m) => m,
        Err(err) => return record_failure(ctx, operation, &err),
    };
    let existing = if mode == DownloadMode::Resume {
        with_ctx(ctx, |c| {
            let c = c?;
            read_static_with_ctx(c, std::path::Path::new(&path_str), max_bytes)
                .ok()
                .map(|file| file.bytes)
        })
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let range_header = if mode == DownloadMode::Resume && !existing.is_empty() {
        Some(format!("bytes={}-", existing.len()))
    } else {
        None
    };
    let extra: Vec<(&str, &str)> = range_header
        .as_deref()
        .map(|val| vec![("range", val)])
        .unwrap_or_default();
    let reply = match run_client_transfer_reply(
        ctx,
        client_handle,
        "GET",
        &url_str,
        &[],
        None,
        headers,
        &extra,
        maximum,
        mode == DownloadMode::Decoded,
    ) {
        Ok(reply) => reply,
        Err(err) => return record_failure(ctx, operation, &err),
    };
    if !(200..=299).contains(&reply.status) {
        return record_failure(
            ctx,
            operation,
            &WebFailure::HttpStatus(i128::from(reply.status)),
        );
    }
    let replace = matches!(mode, DownloadMode::Replace | DownloadMode::Resume);
    let append_existing =
        mode == DownloadMode::Resume && reply.status == 206 && !existing.is_empty();
    let total_len = if append_existing {
        existing.len().saturating_add(reply.body.len())
    } else {
        reply.body.len()
    };
    if total_len > max_bytes {
        return record_failure(
            ctx,
            operation,
            &WebFailure::BodyLimitExceeded(format!("{total_len}/{max_bytes}")),
        );
    }
    let write_res = with_ctx(ctx, |c| {
        let Some(c) = c else {
            return Err(WebFailure::FileFailed(txt::MSG_MISSING_HOST_CONTEXT.into()));
        };
        if append_existing {
            write_staged_file(c, &path_str, true, &[&existing, &reply.body])
        } else {
            write_staged_file(c, &path_str, replace, &[&reply.body])
        }
    });
    if let Err(err) = write_res {
        return record_failure(ctx, operation, &err);
    }
    let reply_handle = arc_register(
        ctx,
        CLIENT_REPLY_ARC_CLASS,
        reply,
        bn_web_client_reply_destroy,
    );
    write_handle(ctx, out_reply, reply_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put_file(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_put_file(
            ctx,
            "Client.PutFile",
            client_handle,
            url,
            path,
            content_type,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put_file_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_put_file(
            ctx,
            "Client.PutFileWithHeaders",
            client_handle,
            url,
            path,
            content_type,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.Download",
            client_handle,
            url,
            path,
            0,
            maximum,
            DownloadMode::CreateNew,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadWithHeaders",
            client_handle,
            url,
            path,
            headers,
            maximum,
            DownloadMode::CreateNew,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_replace(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadReplace",
            client_handle,
            url,
            path,
            0,
            maximum,
            DownloadMode::Replace,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_replace_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadReplaceWithHeaders",
            client_handle,
            url,
            path,
            headers,
            maximum,
            DownloadMode::Replace,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_resume(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadResume",
            client_handle,
            url,
            path,
            0,
            maximum,
            DownloadMode::Resume,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_resume_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadResumeWithHeaders",
            client_handle,
            url,
            path,
            headers,
            maximum,
            DownloadMode::Resume,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_decoded(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadDecoded",
            client_handle,
            url,
            path,
            0,
            maximum,
            DownloadMode::Decoded,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_download_decoded_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    path: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_download(
            ctx,
            "Client.DownloadDecodedWithHeaders",
            client_handle,
            url,
            path,
            headers,
            maximum,
            DownloadMode::Decoded,
            out_reply,
        )
    })
}
