// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of the values the `BNWeb` client exchanges: `ClientReply`,
//! `Headers`, `Query`, `Fields` and `Form`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::shared_bytes::publish_shared_bytes;
use bn_provider_abi::{member, stop_member, void_member};

use super::handles::{FieldsValue, FormValue, HeadersValue, QueryValue, ReplyValue, publish, with};
use super::outcome::{Done, Fail, host_text, indexed, integer, text};
use crate::catalog::generated::web as txt;
use crate::web::{ClientReply, Fields, Form, Headers, Query};
use crate::web_error::WebFailure;

// ---- ClientReply ------------------------------------------------------------

stop_member!(bn_web_client_reply_create() -> u64, |ctx| {
    publish(ctx, ReplyValue(ClientReply::default()))
});

/// What `read` finds in the `ClientReply` of `handle`.
fn reply<R>(
    ctx: &bn_ctx,
    handle: u64,
    read: impl FnOnce(&ClientReply) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    with(ctx, handle, |reply: &mut ReplyValue| read(&reply.0))
}

/// `bytes` as a `Crypto.Bytes` result.
fn crypto_bytes(ctx: &bn_ctx, bytes: Vec<u8>) -> Done<u64> {
    publish_shared_bytes(ctx, bytes).ok_or_else(|| {
        WebFailure::Unavailable(txt::MSG_HOST_HANDLE_REGISTRATION_FAILED.into()).into()
    })
}

stop_member!(bn_web_client_reply_status(handle: u64) -> i64, |ctx| {
    Ok(reply(ctx, handle, |reply| Ok(i64::from(reply.status)))?)
});

stop_member!(bn_web_client_reply_http_version(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &reply(ctx, handle, |reply| Ok(reply.http_version().to_owned()))?)
});

stop_member!(bn_web_client_reply_body_size(handle: u64) -> i64, |ctx| {
    Ok(reply(ctx, handle, |reply| Ok(integer(reply.body_size)))?)
});

stop_member!(bn_web_client_reply_total_ms(handle: u64) -> i64, |ctx| {
    Ok(reply(ctx, handle, |reply| Ok(integer(reply.total_ms)))?)
});

stop_member!(bn_web_client_reply_connect_ms(handle: u64) -> i64, |ctx| {
    Ok(reply(ctx, handle, |reply| Ok(integer(reply.connect_ms)))?)
});

stop_member!(bn_web_client_reply_header_count(handle: u64) -> i64, |ctx| {
    Ok(reply(ctx, handle, |reply| Ok(integer(reply.header_count())))?)
});

member!(
    bn_web_client_reply_header(handle: u64, name: *const c_char) -> *mut c_char,
    "ClientReply.Header",
    |ctx| {
        let name = text(ctx, name)?;
        let value = reply(ctx, handle, |reply| {
            let value = reply.header(name);
            value.map(str::to_owned).ok_or_else(|| WebFailure::HeaderNotFound(name.to_owned()))
        })?;
        host_text(ctx, &value)
    }
);

member!(
    bn_web_client_reply_header_name(handle: u64, index: i32) -> *mut c_char,
    "ClientReply.HeaderName",
    |ctx| {
        let name = reply(ctx, handle, |reply| {
            indexed(index, reply.header_count(), |at| reply.header_name(at))
        })?;
        host_text(ctx, &name)
    }
);

member!(
    bn_web_client_reply_header_value(handle: u64, index: i32) -> *mut c_char,
    "ClientReply.HeaderValue",
    |ctx| {
        let value = reply(ctx, handle, |reply| {
            indexed(index, reply.header_count(), |at| reply.header_value(at))
        })?;
        host_text(ctx, &value)
    }
);

member!(
    bn_web_client_reply_body_text(handle: u64, maximum: i32) -> *mut c_char,
    "ClientReply.BodyText",
    |ctx| host_text(ctx, &reply(ctx, handle, |reply| reply.body_text(maximum.into()))?)
);

member!(
    bn_web_client_reply_body_bytes(handle: u64, maximum: i32) -> u64,
    "ClientReply.BodyBytes",
    |ctx| {
        let bytes = reply(ctx, handle, |reply| {
            reply.body_bytes(maximum.into()).map(<[u8]>::to_vec)
        })?;
        crypto_bytes(ctx, bytes)
    }
);

member!(
    bn_web_client_reply_body_decoded_text(handle: u64, maximum: i32) -> *mut c_char,
    "ClientReply.BodyDecodedText",
    |ctx| host_text(ctx, &reply(ctx, handle, |reply| reply.body_decoded_text(maximum.into()))?)
);

member!(
    bn_web_client_reply_body_decoded_bytes(handle: u64, maximum: i32) -> u64,
    "ClientReply.BodyDecodedBytes",
    |ctx| {
        crypto_bytes(ctx, reply(ctx, handle, |reply| reply.body_decoded_bytes(maximum.into()))?)
    }
);

member!(
    bn_web_client_reply_peer_address(handle: u64) -> *mut c_char,
    "ClientReply.PeerAddress",
    |ctx| {
        let address = reply(ctx, handle, |reply| {
            reply.peer_address().ok_or_else(|| {
                WebFailure::NotFound(crate::catalog::text("reply.peer_missing").into())
            })
        })?;
        host_text(ctx, &address.to_string())
    }
);

// ---- Headers ----------------------------------------------------------------

stop_member!(bn_web_headers_create() -> u64, |ctx| {
    publish(ctx, HeadersValue(Headers::default()))
});

member!(bn_web_headers_new() -> u64, "Headers.New", |ctx| {
    publish(ctx, HeadersValue(Headers::default()))
});

void_member!(
    bn_web_headers_add(handle: u64, name: *const c_char, value: *const c_char),
    "Headers.Add",
    |ctx| {
        let (name, value) = (text(ctx, name)?.to_owned(), text(ctx, value)?.to_owned());
        Ok(with(ctx, handle, |headers: &mut HeadersValue| {
            headers.0.add(name, value);
            Ok(())
        })?)
    }
);

void_member!(
    bn_web_headers_set(handle: u64, name: *const c_char, value: *const c_char),
    "Headers.Set",
    |ctx| {
        let (name, value) = (text(ctx, name)?.to_owned(), text(ctx, value)?.to_owned());
        Ok(with(ctx, handle, |headers: &mut HeadersValue| {
            headers.0.set(name, value);
            Ok(())
        })?)
    }
);

stop_member!(bn_web_headers_count(handle: u64) -> i64, |ctx| {
    Ok(with(ctx, handle, |headers: &mut HeadersValue| Ok(integer(headers.0.count())))?)
});

member!(
    bn_web_headers_get(handle: u64, name: *const c_char) -> *mut c_char,
    "Headers.Get",
    |ctx| {
        let name = text(ctx, name)?;
        let value = with(ctx, handle, |headers: &mut HeadersValue| {
            let value = headers.0.get(name);
            value.map(str::to_owned).ok_or_else(|| WebFailure::HeaderNotFound(name.to_owned()))
        })?;
        host_text(ctx, &value)
    }
);

// ---- Query ------------------------------------------------------------------

stop_member!(bn_web_query_create() -> u64, |ctx| publish(ctx, QueryValue(Query::default())));

member!(bn_web_query_new() -> u64, "Query.New", |ctx| {
    publish(ctx, QueryValue(Query::default()))
});

void_member!(
    bn_web_query_add(handle: u64, name: *const c_char, value: *const c_char),
    "Query.Add",
    |ctx| {
        let (name, value) = (text(ctx, name)?.to_owned(), text(ctx, value)?.to_owned());
        Ok(with(ctx, handle, |query: &mut QueryValue| {
            query.0.add(name, value);
            Ok(())
        })?)
    }
);

member!(bn_web_query_encode(handle: u64) -> *mut c_char, "Query.Encode", |ctx| {
    host_text(ctx, &with(ctx, handle, |query: &mut QueryValue| Ok(query.0.encode()))?)
});

// ---- Fields -----------------------------------------------------------------

stop_member!(bn_web_fields_create() -> u64, |ctx| publish(ctx, FieldsValue(Fields::default())));

member!(bn_web_fields_new() -> u64, "Fields.New", |ctx| {
    publish(ctx, FieldsValue(Fields::default()))
});

void_member!(
    bn_web_fields_add(handle: u64, name: *const c_char, value: *const c_char),
    "Fields.Add",
    |ctx| {
        let (name, value) = (text(ctx, name)?.to_owned(), text(ctx, value)?.to_owned());
        Ok(with(ctx, handle, |fields: &mut FieldsValue| {
            fields.0.add(name, value);
            Ok(())
        })?)
    }
);

member!(bn_web_fields_encode(handle: u64) -> *mut c_char, "Fields.Encode", |ctx| {
    host_text(ctx, &with(ctx, handle, |fields: &mut FieldsValue| Ok(fields.0.encode()))?)
});

// ---- Form -------------------------------------------------------------------

stop_member!(bn_web_form_create() -> u64, |ctx| publish(ctx, FormValue(Form::default())));

member!(bn_web_form_new() -> u64, "Form.New", |ctx| publish(ctx, FormValue(Form::default())));

void_member!(
    bn_web_form_add_field(handle: u64, name: *const c_char, value: *const c_char),
    "Form.AddField",
    |ctx| {
        let (name, value) = (text(ctx, name)?.to_owned(), text(ctx, value)?.to_owned());
        Ok(with(ctx, handle, |form: &mut FormValue| {
            form.0.add_field(name, value);
            Ok(())
        })?)
    }
);

void_member!(
    bn_web_form_add_file(
        handle: u64,
        name: *const c_char,
        path: *const c_char,
        content_type: *const c_char
    ),
    "Form.AddFile",
    |ctx| {
        let (name, path) = (text(ctx, name)?.to_owned(), text(ctx, path)?.to_owned());
        let content_type = text(ctx, content_type)?.to_owned();
        Ok(with(ctx, handle, |form: &mut FormValue| {
            form.0.add_file(name, path, content_type);
            Ok(())
        })?)
    }
);
