// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The C ABI of the `BNWeb.Client` verbs that send a body: `Post*`, `Put*` and `Patch*`.

use super::{
    FIELDS_ARC_CLASS, FORM_ARC_CLASS, WebFailure, bn_ctx, c_char, guarded, read_crypto_bytes,
    record_failure, string_text, with_arc,
};

use super::client_transfer::do_client_transfer;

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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.Post",
                &WebFailure::InvalidArgument("invalid_post".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.Post",
            client_handle,
            "POST",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.PostWithHeaders",
                &WebFailure::InvalidArgument("invalid_post".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PostWithHeaders",
            client_handle,
            "POST",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PostBytes",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PostBytes",
            client_handle,
            "POST",
            &url_str,
            &bytes,
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PostBytesWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PostBytesWithHeaders",
            client_handle,
            "POST",
            &url_str,
            &bytes,
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PostFields",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let enc = with_arc::<crate::web::Fields, _>(ctx, fields, FIELDS_ARC_CLASS, |f| f.encode())
            .unwrap_or_default();
        do_client_transfer(
            ctx,
            "Client.PostFields",
            client_handle,
            "POST",
            &url_str,
            enc.as_bytes(),
            Some("application/x-www-form-urlencoded"),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PostFieldsWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let enc = with_arc::<crate::web::Fields, _>(ctx, fields, FIELDS_ARC_CLASS, |f| f.encode())
            .unwrap_or_default();
        do_client_transfer(
            ctx,
            "Client.PostFieldsWithHeaders",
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

/// `PostForm` and `PostFormWithHeaders`; `operation` names the member called.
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
    let form_value = with_arc::<crate::web::Form, _>(ctx, form, FORM_ARC_CLASS, |f| f.clone())
        .unwrap_or_default();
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
pub extern "C" fn bn_web_client_post_json(
    ctx: *const bn_ctx,
    client_handle: u64,
    url: *const c_char,
    json: *const c_char,
    maximum: i32,
    out_reply: *mut u64,
) -> i32 {
    guarded(|| {
        let (Some(url_str), Some(json_str)) = (string_text(ctx, url), string_text(ctx, json))
        else {
            return record_failure(
                ctx,
                "Client.PostJson",
                &WebFailure::InvalidArgument("invalid_post".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.PostJson",
            client_handle,
            "POST",
            &url_str,
            json_str.as_bytes(),
            Some("application/json"),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let (Some(url_str), Some(json_str)) = (string_text(ctx, url), string_text(ctx, json))
        else {
            return record_failure(
                ctx,
                "Client.PostJsonWithHeaders",
                &WebFailure::InvalidArgument("invalid_post".into()),
            );
        };
        do_client_transfer(
            ctx,
            "Client.PostJsonWithHeaders",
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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.Put",
                &WebFailure::InvalidArgument("invalid_put".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.Put",
            client_handle,
            "PUT",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.PutWithHeaders",
                &WebFailure::InvalidArgument("invalid_put".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PutWithHeaders",
            client_handle,
            "PUT",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PutBytes",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PutBytes",
            client_handle,
            "PUT",
            &url_str,
            &bytes,
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PutBytesWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PutBytesWithHeaders",
            client_handle,
            "PUT",
            &url_str,
            &bytes,
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.Patch",
                &WebFailure::InvalidArgument("invalid_patch".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.Patch",
            client_handle,
            "PATCH",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let (Some(url_str), Some(body_str)) = (string_text(ctx, url), string_text(ctx, body))
        else {
            return record_failure(
                ctx,
                "Client.PatchWithHeaders",
                &WebFailure::InvalidArgument("invalid_patch".into()),
            );
        };
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PatchWithHeaders",
            client_handle,
            "PATCH",
            &url_str,
            body_str.as_bytes(),
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PatchBytes",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PatchBytes",
            client_handle,
            "PATCH",
            &url_str,
            &bytes,
            ct.as_deref(),
            0,
            maximum,
            out_reply,
        )
    })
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
    guarded(|| {
        let Some(url_str) = string_text(ctx, url) else {
            return record_failure(
                ctx,
                "Client.PatchBytesWithHeaders",
                &WebFailure::InvalidArgument("invalid_url".into()),
            );
        };
        let bytes = read_crypto_bytes(ctx, body_handle).unwrap_or_default();
        let ct = string_text(ctx, content_type);
        do_client_transfer(
            ctx,
            "Client.PatchBytesWithHeaders",
            client_handle,
            "PATCH",
            &url_str,
            &bytes,
            ct.as_deref(),
            headers,
            maximum,
            out_reply,
        )
    })
}
