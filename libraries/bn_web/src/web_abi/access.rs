// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The access records a `Client` and a `Server` keep for their logger.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{member, stop_member, void_stop_member};

use super::handles::{AccessRecordValue, ClientEntry, ClientValue, publish, server_state, with};
use super::outcome::{Done, Fail, host_text, integer};
use crate::catalog::generated::web as txt;
use crate::web::AccessLogRecord;
use crate::web_error::WebFailure;

// ---- AccessRecord -----------------------------------------------------------

stop_member!(bn_web_access_record_create() -> u64, |ctx| {
    publish(ctx, AccessRecordValue(AccessLogRecord::default()))
});

/// What `read` finds in the `AccessRecord` of `handle`.
fn record<R>(ctx: &bn_ctx, handle: u64, read: impl FnOnce(&AccessLogRecord) -> R) -> Done<R> {
    Ok(with(ctx, handle, |record: &mut AccessRecordValue| {
        Ok(read(&record.0))
    })?)
}

stop_member!(bn_web_access_record_remote(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.remote.clone())?)
});

stop_member!(bn_web_access_record_method(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.method.clone())?)
});

stop_member!(bn_web_access_record_path(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.path.clone())?)
});

stop_member!(bn_web_access_record_protocol(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.protocol.clone())?)
});

stop_member!(bn_web_access_record_status(handle: u64) -> i64, |ctx| {
    record(ctx, handle, |record| integer(record.status))
});

stop_member!(bn_web_access_record_bytes(handle: u64) -> i64, |ctx| {
    record(ctx, handle, |record| integer(record.bytes))
});

stop_member!(bn_web_access_record_referrer(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.referrer.clone())?)
});

stop_member!(bn_web_access_record_agent(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.agent.clone())?)
});

stop_member!(bn_web_access_record_duration_ms(handle: u64) -> i64, |ctx| {
    record(ctx, handle, |record| integer(record.duration_ms))
});

stop_member!(bn_web_access_record_request_id(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.request_id.clone())?)
});

stop_member!(bn_web_access_record_headers(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &record(ctx, handle, |record| record.headers.clone())?)
});

/// The oldest record of a queue, which must hold one.
fn oldest(record: Option<AccessLogRecord>) -> Result<AccessLogRecord, WebFailure> {
    record.ok_or_else(|| WebFailure::NotFound(txt::MSG_NO_ACCESS_RECORD.into()))
}

// ---- Client -----------------------------------------------------------------

fn client<R>(ctx: &bn_ctx, handle: u64, use_it: impl FnOnce(&mut ClientEntry) -> R) -> Done<R> {
    Ok(with(ctx, handle, |client: &mut ClientValue| {
        Ok(use_it(&mut client.0))
    })?)
}

void_stop_member!(bn_web_client_attach_logger_slot(handle: u64, slot: i32), |ctx| {
    client(ctx, handle, |client| client.access_logs.attach_slot(slot))
});

stop_member!(bn_web_client_logger_slot(handle: u64) -> i64, |ctx| {
    client(ctx, handle, |client| i64::from(client.access_logs.slot()))
});

stop_member!(bn_web_client_has_access_log(handle: u64) -> i32, |ctx| {
    client(ctx, handle, |client| i32::from(client.access_logs.has_records()))
});

member!(bn_web_client_take_access_log(handle: u64) -> u64, "Client.TakeAccessLog", |ctx| {
    let record = client(ctx, handle, |client| client.access_logs.pop())?;
    publish(ctx, AccessRecordValue(oldest(record)?))
});

/// Keeps the record of a transfer the `Client` of `handle` made.
pub(super) fn log_client_access(
    ctx: &bn_ctx,
    handle: u64,
    method: &str,
    url: &str,
    access: &crate::web::ClientAccess,
) -> Done<()> {
    let (remote, path) = crate::web::sanitized_url_parts(url);
    let record = AccessLogRecord {
        remote,
        method: method.to_owned(),
        path,
        protocol: "HTTP/1.1".to_owned(),
        status: access.status,
        bytes: access.bytes,
        duration_ms: access.duration_ms,
        headers: crate::web::logged_headers(&access.headers),
        ..AccessLogRecord::default()
    };
    client(ctx, handle, |client| client.access_logs.push(record))
}

// ---- Server -----------------------------------------------------------------

void_stop_member!(bn_web_server_attach_logger_slot(handle: u64, slot: i32), |ctx| {
    Ok(server_state(ctx, handle, |state| {
        state.attach_logger_slot(slot);
        Ok(())
    })?)
});

stop_member!(bn_web_server_logger_slot(handle: u64) -> i64, |ctx| {
    Ok(server_state(ctx, handle, |state| Ok(i64::from(state.logger_slot())))?)
});

stop_member!(bn_web_server_has_access_log(handle: u64) -> i32, |ctx| {
    Ok(server_state(ctx, handle, |state| Ok(i32::from(state.has_access_log())))?)
});

member!(bn_web_server_take_access_log(handle: u64) -> u64, "Server.TakeAccessLog", |ctx| {
    let record = server_state(ctx, handle, |state| oldest(state.take_access_log()))?;
    publish(ctx, AccessRecordValue(record))
});
