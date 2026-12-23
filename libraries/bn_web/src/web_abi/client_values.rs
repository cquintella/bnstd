// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The C ABI of the values the `BNWeb` client exchanges: `ClientReply`,
//! `Headers`, `Query`, `Fields` and `Form`.

use super::{
    BN_WEB_FAILED, BN_WEB_OK, CLIENT_REPLY_ARC_CLASS, FIELDS_ARC_CLASS, FORM_ARC_CLASS,
    HEADERS_ARC_CLASS, QUERY_ARC_CLASS, WebFailure, arc_register, bn_ctx,
    bn_web_client_reply_destroy, bn_web_fields_destroy, bn_web_form_destroy,
    bn_web_headers_destroy, bn_web_query_destroy, c_char, c_string, guarded, record_failure,
    register_crypto_bytes, string_text, with_arc, write_handle, write_string,
};

// ---- ClientReply C ABI ---------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            CLIENT_REPLY_ARC_CLASS,
            crate::web::ClientReply::default(),
            bn_web_client_reply_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_status(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            i32::from(r.status)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_http_version(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            c_string(ctx, r.http_version())
        })
        .unwrap_or_else(|| c_string(ctx, "HTTP/1.1"))
    })
    .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_body_size(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            i32::try_from(r.body_size).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_total_ms(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            i32::try_from(r.total_ms).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_connect_ms(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            i32::try_from(r.connect_ms).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "ClientReply.Header",
                &WebFailure::InvalidArgument("invalid_name".into()),
            );
        };
        let Some(val) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |reply| {
                reply.header(&name_str).map(str::to_owned)
            })
        else {
            return record_failure(
                ctx,
                "ClientReply.Header",
                &WebFailure::InvalidArgument("invalid_reply".into()),
            );
        };
        if let Some(val) = val {
            write_string(ctx, out, &val)
        } else {
            record_failure(
                ctx,
                "ClientReply.Header",
                &WebFailure::HeaderNotFound(name_str),
            )
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_header_count(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
            i32::try_from(r.header_count()).unwrap_or(0)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_header_name(
    ctx: *const bn_ctx,
    handle: u64,
    index: i32,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let idx = usize::try_from(index).unwrap_or(usize::MAX);
        let Some(res) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |reply| {
                reply.header_name(idx).map(str::to_owned).ok_or_else(|| {
                    WebFailure::IndexOutOfRange {
                        index: i128::from(index),
                        count: reply.header_count(),
                    }
                })
            })
        else {
            return BN_WEB_FAILED;
        };
        match res {
            Ok(name) => write_string(ctx, out, &name),
            Err(err) => record_failure(ctx, "ClientReply.HeaderName", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_header_value(
    ctx: *const bn_ctx,
    handle: u64,
    index: i32,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let idx = usize::try_from(index).unwrap_or(usize::MAX);
        let Some(res) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |reply| {
                reply.header_value(idx).map(str::to_owned).ok_or_else(|| {
                    WebFailure::IndexOutOfRange {
                        index: i128::from(index),
                        count: reply.header_count(),
                    }
                })
            })
        else {
            return BN_WEB_FAILED;
        };
        match res {
            Ok(val) => write_string(ctx, out, &val),
            Err(err) => record_failure(ctx, "ClientReply.HeaderValue", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_body_text(
    ctx: *const bn_ctx,
    handle: u64,
    maximum: i32,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(reply) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
                r.clone()
            })
        else {
            return BN_WEB_FAILED;
        };
        match reply.body_text(i64::from(maximum)) {
            Ok(text) => write_string(ctx, out, &text),
            Err(err) => record_failure(ctx, "ClientReply.BodyText", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_body_bytes(
    ctx: *const bn_ctx,
    handle: u64,
    maximum: i32,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(reply) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
                r.clone()
            })
        else {
            return record_failure(
                ctx,
                "ClientReply.BodyBytes",
                &WebFailure::InvalidArgument("invalid_reply".into()),
            );
        };
        match reply.body_bytes(i64::from(maximum)) {
            Ok(bytes) => {
                let byte_handle = register_crypto_bytes(ctx, bytes.to_vec());
                write_handle(ctx, out_handle, byte_handle)
            }
            Err(err) => record_failure(ctx, "ClientReply.BodyBytes", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_body_decoded_text(
    ctx: *const bn_ctx,
    handle: u64,
    maximum: i32,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(reply) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
                r.clone()
            })
        else {
            return BN_WEB_FAILED;
        };
        match reply.body_decoded_text(i64::from(maximum)) {
            Ok(text) => write_string(ctx, out, &text),
            Err(err) => record_failure(ctx, "ClientReply.BodyDecodedText", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_body_decoded_bytes(
    ctx: *const bn_ctx,
    handle: u64,
    maximum: i32,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(reply) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |r| {
                r.clone()
            })
        else {
            return record_failure(
                ctx,
                "ClientReply.BodyDecodedBytes",
                &WebFailure::InvalidArgument("invalid_reply".into()),
            );
        };
        match reply.body_decoded_bytes(i64::from(maximum)) {
            Ok(bytes) => {
                let byte_handle = register_crypto_bytes(ctx, bytes);
                write_handle(ctx, out_handle, byte_handle)
            }
            Err(err) => record_failure(ctx, "ClientReply.BodyDecodedBytes", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_peer_address(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(addr) =
            with_arc::<crate::web::ClientReply, _>(ctx, handle, CLIENT_REPLY_ARC_CLASS, |reply| {
                reply.peer_address()
            })
        else {
            return BN_WEB_FAILED;
        };
        if let Some(addr) = addr {
            write_string(ctx, out, &addr.to_string())
        } else {
            record_failure(
                ctx,
                "ClientReply.PeerAddress",
                &WebFailure::NotFound("peer_address_not_found".into()),
            )
        }
    })
}

// ---- Headers C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            HEADERS_ARC_CLASS,
            crate::web::Headers::default(),
            bn_web_headers_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_new(ctx: *const bn_ctx, out_handle: *mut u64) -> i32 {
    guarded(|| {
        let handle = bn_web_headers_create(ctx);
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_add(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val))
        else {
            return record_failure(
                ctx,
                "Headers.Add",
                &WebFailure::InvalidArgument("invalid_header".into()),
            );
        };
        if with_arc::<crate::web::Headers, _>(ctx, handle, HEADERS_ARC_CLASS, |headers| {
            headers.add(name_str, val_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Headers.Add",
                &WebFailure::InvalidArgument("invalid_headers_handle".into()),
            );
        }
        BN_WEB_OK
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_set(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val))
        else {
            return record_failure(
                ctx,
                "Headers.Set",
                &WebFailure::InvalidArgument("invalid_header".into()),
            );
        };
        if with_arc::<crate::web::Headers, _>(ctx, handle, HEADERS_ARC_CLASS, |headers| {
            headers.set(name_str, val_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Headers.Set",
                &WebFailure::InvalidArgument("invalid_headers_handle".into()),
            );
        }
        BN_WEB_OK
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_count(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::Headers, _>(ctx, handle, HEADERS_ARC_CLASS, |h| {
            i32::try_from(h.count()).unwrap_or(0)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_get(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return BN_WEB_FAILED;
        };
        let Some(val) =
            with_arc::<crate::web::Headers, _>(ctx, handle, HEADERS_ARC_CLASS, |headers| {
                headers.get(&name_str).map(str::to_owned)
            })
        else {
            return BN_WEB_FAILED;
        };
        if let Some(val) = val {
            write_string(ctx, out, &val)
        } else {
            record_failure(ctx, "Headers.Get", &WebFailure::HeaderNotFound(name_str))
        }
    })
}

// ---- Query C ABI ---------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            QUERY_ARC_CLASS,
            crate::web::Query::default(),
            bn_web_query_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_new(ctx: *const bn_ctx, out_handle: *mut u64) -> i32 {
    guarded(|| {
        let handle = bn_web_query_create(ctx);
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_add(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val))
        else {
            return record_failure(
                ctx,
                "Query.Add",
                &WebFailure::InvalidArgument("invalid_query".into()),
            );
        };
        if with_arc::<crate::web::Query, _>(ctx, handle, QUERY_ARC_CLASS, |query| {
            query.add(name_str, val_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Query.Add",
                &WebFailure::InvalidArgument("invalid_query_handle".into()),
            );
        }
        BN_WEB_OK
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_encode(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(enc) =
            with_arc::<crate::web::Query, _>(ctx, handle, QUERY_ARC_CLASS, |q| q.encode())
        else {
            return BN_WEB_FAILED;
        };
        write_string(ctx, out, &enc)
    })
}

// ---- Fields C ABI --------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_fields_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            FIELDS_ARC_CLASS,
            crate::web::Fields::default(),
            bn_web_fields_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_fields_new(ctx: *const bn_ctx, out_handle: *mut u64) -> i32 {
    guarded(|| {
        let handle = bn_web_fields_create(ctx);
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_fields_add(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val))
        else {
            return record_failure(
                ctx,
                "Fields.Add",
                &WebFailure::InvalidArgument("invalid_field".into()),
            );
        };
        if with_arc::<crate::web::Fields, _>(ctx, handle, FIELDS_ARC_CLASS, |fields| {
            fields.add(name_str, val_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Fields.Add",
                &WebFailure::InvalidArgument("invalid_fields_handle".into()),
            );
        }
        BN_WEB_OK
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_fields_encode(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(enc) =
            with_arc::<crate::web::Fields, _>(ctx, handle, FIELDS_ARC_CLASS, |f| f.encode())
        else {
            return BN_WEB_FAILED;
        };
        write_string(ctx, out, &enc)
    })
}

// ---- Form C ABI ----------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_form_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            FORM_ARC_CLASS,
            crate::web::Form::default(),
            bn_web_form_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_form_new(ctx: *const bn_ctx, out_handle: *mut u64) -> i32 {
    guarded(|| {
        let handle = bn_web_form_create(ctx);
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_form_add_field(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val))
        else {
            return record_failure(
                ctx,
                "Form.AddField",
                &WebFailure::InvalidArgument("invalid_field".into()),
            );
        };
        if with_arc::<crate::web::Form, _>(ctx, handle, FORM_ARC_CLASS, |form| {
            form.add_field(name_str, val_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Form.AddField",
                &WebFailure::InvalidArgument("invalid_form_handle".into()),
            );
        }
        BN_WEB_OK
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_form_add_file(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    path: *const c_char,
    content_type: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(path_str)) = (string_text(ctx, name), string_text(ctx, path))
        else {
            return record_failure(
                ctx,
                "Form.AddFile",
                &WebFailure::InvalidArgument("invalid_file_params".into()),
            );
        };
        let ct_str =
            string_text(ctx, content_type).unwrap_or_else(|| "application/octet-stream".into());
        if with_arc::<crate::web::Form, _>(ctx, handle, FORM_ARC_CLASS, |form| {
            form.add_file(name_str, path_str, ct_str);
        })
        .is_none()
        {
            return record_failure(
                ctx,
                "Form.AddFile",
                &WebFailure::InvalidArgument("invalid_form_handle".into()),
            );
        }
        BN_WEB_OK
    })
}
