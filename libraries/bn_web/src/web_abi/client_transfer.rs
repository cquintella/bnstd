// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The C ABI of the `BNWeb.Client` transfer: the one transfer every verb uses,
//! the verbs without a body and `RequestMethod`.

use super::{
    CLIENT_REPLY_ARC_CLASS, HEADERS_ARC_CLASS, QUERY_ARC_CLASS, WebFailure, arc_register, bn_ctx,
    bn_web_client_reply_destroy, c_char, guarded, log_client_access, record_failure, string_text,
    with_arc, write_handle,
};

// ---- Client Transfer C ABI -----------------------------------------------

pub(crate) fn do_client_transfer(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    method: &str,
    url: &str,
    body: &[u8],
    content_type: Option<&str>,
    headers_handle: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    let (logger, options) = match super::active_client(ctx, client_handle) {
        Ok(pair) => pair,
        Err(failure) => return record_failure(ctx, operation, &failure),
    };
    let mut headers = if headers_handle == 0 {
        Vec::new()
    } else if let Some(entries) =
        with_arc::<crate::web::Headers, _>(ctx, headers_handle, HEADERS_ARC_CLASS, |h| {
            h.entries.clone()
        })
    {
        entries
    } else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed("headers handle is not live".into()),
        );
    };
    if let Some(jar_arc) = &options.cookie_jar
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("cookie"))
        && let Ok(parsed) = crate::web::url::ClientUrl::parse(url)
    {
        let mut jar = jar_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cookie_hdr) = jar.header_for(
            parsed.host(),
            parsed.target(),
            parsed.scheme() == crate::web::url::Scheme::Https,
        ) {
            headers.push(("cookie".into(), cookie_hdr));
        }
    }
    let outcome = crate::web::Transfer {
        method,
        url,
        body,
        content_type,
        headers,
        maximum: i64::from(maximum),
        policy: None,
        options: Some(&options),
    }
    .run();
    if let Ok(reply) = &outcome.result
        && let Some(jar_arc) = &options.cookie_jar
        && let Ok(parsed) = crate::web::url::ClientUrl::parse(url)
    {
        let mut jar = jar_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (name, value) in &reply.headers {
            if name.eq_ignore_ascii_case("set-cookie") {
                jar.ingest_set_cookie(value, parsed.host(), parsed.target());
            }
        }
    }
    if let Some(access) = &outcome.access {
        log_client_access(ctx, logger, method, url, access);
    }
    match outcome.result {
        Ok(reply) => {
            let reply_handle = arc_register(
                ctx,
                CLIENT_REPLY_ARC_CLASS,
                reply,
                bn_web_client_reply_destroy,
            );
            write_handle(ctx, out_reply, reply_handle)
        }
        Err(failure) => record_failure(ctx, operation, &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| client_get(ctx, "Client.Get", client_handle, url, 0, maximum, out_reply))
}

/// The four `GET` members; `operation` names the one called.
fn client_get(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    let Some(url_str) = string_text(ctx, url) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid_url".into()),
        );
    };
    do_client_transfer(
        ctx,
        operation,
        client_handle,
        "GET",
        &url_str,
        &[],
        None,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_get(
            ctx,
            "Client.GetWithHeaders",
            client_handle,
            url,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get_decoded(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_get(
            ctx,
            "Client.GetDecoded",
            client_handle,
            url,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get_decoded_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_get(
            ctx,
            "Client.GetDecodedWithHeaders",
            client_handle,
            url,
            headers,
            maximum,
            out_reply,
        )
    })
}

fn append_query(url: &str, query_str: &str) -> String {
    if query_str.is_empty() {
        return url.to_owned();
    }
    if url.contains('?') {
        format!("{url}&{query_str}")
    } else {
        format!("{url}?{query_str}")
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring GetQuery export parameters"
)]
fn client_get_query(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    query: u64,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    let Some(url_str) = string_text(ctx, url) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid_url".into()),
        );
    };
    let Some(q_enc) = with_arc::<crate::web::Query, _>(ctx, query, QUERY_ARC_CLASS, |q| q.encode())
    else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed("query handle is not live".into()),
        );
    };
    let full_url = append_query(&url_str, &q_enc);
    do_client_transfer(
        ctx,
        operation,
        client_handle,
        "GET",
        &full_url,
        &[],
        None,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get_query(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    query: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_get_query(
            ctx,
            "Client.GetQuery",
            client_handle,
            url,
            query,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_get_query_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    query: u64,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_get_query(
            ctx,
            "Client.GetQueryWithHeaders",
            client_handle,
            url,
            query,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_head(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.Head",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.Head",
            client_handle,
            "HEAD",
            &url_str,
            &[],
            None,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_head_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.HeadWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.HeadWithHeaders",
            client_handle,
            "HEAD",
            &url_str,
            &[],
            None,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_delete(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.Delete",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.Delete",
            client_handle,
            "DELETE",
            &url_str,
            &[],
            None,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_delete_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.DeleteWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.DeleteWithHeaders",
            client_handle,
            "DELETE",
            &url_str,
            &[],
            None,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_options(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.Options",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.Options",
            client_handle,
            "OPTIONS",
            &url_str,
            &[],
            None,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_options_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.OptionsWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.OptionsWithHeaders",
            client_handle,
            "OPTIONS",
            &url_str,
            &[],
            None,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_request_method(
    ctx: *const bn_ctx,
    client_handle: u64,
    method: *const c_char,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let (Some(method_str), Some(url_str)) = (string_text(ctx, method), string_text(ctx, url))
        else {
            return record_failure(
                ctx,
                "Client.RequestMethod",
                &WebFailure::InvalidArgument("invalid_params".into()),
            );
        };
        let body_str = string_text(ctx, body).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.RequestMethod",
            client_handle,
            &method_str,
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
}
