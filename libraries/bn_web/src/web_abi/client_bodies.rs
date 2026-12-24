// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The C ABI of the `BNWeb.Client` verbs that send a body: `Post*`, `Put*` and `Patch*`.

use super::{
    FIELDS_ARC_CLASS, FORM_ARC_CLASS, WebFailure, bn_ctx, c_char, guarded, read_crypto_bytes,
    record_failure, string_text, with_arc,
};
use crate::catalog::generated::web as txt;

use super::client_transfer::do_client_transfer;

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring the verb export parameters"
)]
fn send_text(
    ctx: *const bn_ctx,
    operation: &str,
    method: &str,
    invalid_key: &str,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument(invalid_key.into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            operation,
            client_handle,
            method,
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring the verb export parameters"
)]
fn send_bytes(
    ctx: *const bn_ctx,
    operation: &str,
    method: &str,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let Some(bytes) = read_crypto_bytes(ctx, body_handle) else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::Closed(txt::MSG_BYTES_HANDLE_IS_NOT_LIVE.into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            operation,
            client_handle,
            method,
            &url_str,
            &bytes,
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring the verb export parameters"
)]
fn send_fields(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    fields: u64,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let Some(enc) =
            with_arc::<crate::web::Fields, _>(ctx, fields, FIELDS_ARC_CLASS, |f| f.encode())
        else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::Closed(txt::MSG_FIELDS_HANDLE_IS_NOT_LIVE.into()),
            );
        };
        do_client_transfer(
            ctx,
            operation,
            client_handle,
            "POST",
            &url_str,
            enc.as_bytes(),
            Some("application/x-www-form-urlencoded"),
            headers,
            maximum,
            out_reply,
        )
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring the verb export parameters"
)]
fn send_json(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    json: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let (Some(url_str), Some(json_str)) = (string_text(ctx, url), string_text(ctx, json))
        else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument("invalid_post".into()),
            );
        };
        do_client_transfer(
            ctx,
            operation,
            client_handle,
            "POST",
            &url_str,
            json_str.as_bytes(),
            Some("application/json"),
            headers,
            maximum,
            out_reply,
        )
    })
}

/// `PostForm` and `PostFormWithHeaders`; `operation` names the member called.
#[allow(
    clippy::too_many_arguments,
    reason = "shared C ABI helper mirroring the form export parameters"
)]
fn client_post_form(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    url: *const c_char,
    form: u64,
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
    let Some(form_value) =
        with_arc::<crate::web::Form, _>(ctx, form, FORM_ARC_CLASS, |f| f.clone())
    else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed(txt::MSG_FORM_HANDLE_IS_NOT_LIVE.into()),
        );
    };
    if !form_value.files.is_empty() && !super::allows_filesystem(ctx) {
        let path = form_value
            .files
            .first()
            .map_or("", |(_, path, _)| path.as_str());
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(crate::catalog::fill(
                "client.form_file_denied",
                &[("path", &path)],
            )),
        );
    }
    let (body, content_type) = match form_value.multipart_with(|path, remaining| {
        super::with_ctx(ctx, |c| {
            let Some(c) = c else {
                return Err(crate::web::client::map_form_file_error(
                    path,
                    crate::web::static_files::StaticFileError::Forbidden,
                ));
            };
            super::read_static_with_ctx(c, std::path::Path::new(path), remaining)
                .map(|file| file.bytes)
                .map_err(|err| crate::web::client::map_form_file_error(path, err))
        })
    }) {
        Ok(encoded) => encoded,
        Err(failure) => return record_failure(ctx, operation, &failure),
    };
    do_client_transfer(
        ctx,
        operation,
        client_handle,
        "POST",
        &url_str,
        &body,
        Some(&content_type),
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.Post",
        "POST",
        "invalid_post",
        client_handle,
        url,
        body,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.PostWithHeaders",
        "POST",
        "invalid_post",
        client_handle,
        url,
        body,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_bytes(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PostBytes",
        "POST",
        client_handle,
        url,
        body_handle,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_bytes_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PostBytesWithHeaders",
        "POST",
        client_handle,
        url,
        body_handle,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_fields(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    fields: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_fields(
        ctx,
        "Client.PostFields",
        client_handle,
        url,
        fields,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_fields_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    fields: u64,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_fields(
        ctx,
        "Client.PostFieldsWithHeaders",
        client_handle,
        url,
        fields,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_form(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    form: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_post_form(
            ctx,
            "Client.PostForm",
            client_handle,
            url,
            form,
            0,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_form_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    form: u64,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        client_post_form(
            ctx,
            "Client.PostFormWithHeaders",
            client_handle,
            url,
            form,
            headers,
            maximum,
            out_reply,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_json(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    json: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_json(
        ctx,
        "Client.PostJson",
        client_handle,
        url,
        json,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_post_json_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    json: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_json(
        ctx,
        "Client.PostJsonWithHeaders",
        client_handle,
        url,
        json,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.Put",
        "PUT",
        "invalid_put",
        client_handle,
        url,
        body,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.PutWithHeaders",
        "PUT",
        "invalid_put",
        client_handle,
        url,
        body,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put_bytes(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PutBytes",
        "PUT",
        client_handle,
        url,
        body_handle,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_put_bytes_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PutBytesWithHeaders",
        "PUT",
        client_handle,
        url,
        body_handle,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_patch(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.Patch",
        "PATCH",
        "invalid_patch",
        client_handle,
        url,
        body,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_patch_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body: *const c_char,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_text(
        ctx,
        "Client.PatchWithHeaders",
        "PATCH",
        "invalid_patch",
        client_handle,
        url,
        body,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_patch_bytes(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PatchBytes",
        "PATCH",
        client_handle,
        url,
        body_handle,
        content_type,
        0,
        maximum,
        out_reply,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_patch_bytes_with_headers(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    body_handle: u64,
    content_type: *const c_char,
    headers: u64,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    send_bytes(
        ctx,
        "Client.PatchBytesWithHeaders",
        "PATCH",
        client_handle,
        url,
        body_handle,
        content_type,
        headers,
        maximum,
        out_reply,
    )
}
