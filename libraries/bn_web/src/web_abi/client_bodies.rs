// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `BNWeb.Client` that send a body: `Post*`, `Put*` and
//! `Patch*`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host::host_allows;
use bn_provider_abi::member;
use bn_provider_abi::shared_bytes::read_shared_bytes;

use super::client_transfer::Sent;
use super::handles::{FieldsValue, FormValue, with};
use super::outcome::{Done, Fail, text};
use super::static_reader::read_static_with_ctx;
use crate::catalog::generated::web as txt;
use crate::web_error::WebFailure;

/// Where a body goes: the arguments the body members share.
#[derive(Clone, Copy)]
struct Target {
    client: u64,
    method: &'static str,
    url: *const c_char,
    headers: Option<u64>,
    maximum: i32,
}

impl Target {
    fn send(self, ctx: &bn_ctx, body: &[u8], content_type: &str) -> Done<u64> {
        let url = text(ctx, self.url)?;
        let sent = Sent::plain(self.client, self.method, url, self.headers, self.maximum);
        Sent {
            body,
            content_type: Some(content_type),
            ..sent
        }
        .send(ctx)
    }

    fn send_text(
        self,
        ctx: &bn_ctx,
        body: *const c_char,
        content_type: *const c_char,
    ) -> Done<u64> {
        self.send(ctx, text(ctx, body)?.as_bytes(), text(ctx, content_type)?)
    }

    /// Sends the `Crypto.Bytes` of `body`.
    fn send_bytes(self, ctx: &bn_ctx, body: u64, content_type: *const c_char) -> Done<u64> {
        let bytes = read_shared_bytes(ctx, body)
            .ok_or_else(|| WebFailure::Closed(txt::MSG_BYTES_HANDLE_IS_NOT_LIVE.into()))?;
        self.send(ctx, &bytes, text(ctx, content_type)?)
    }

    fn send_fields(self, ctx: &bn_ctx, fields: u64) -> Done<u64> {
        let body = with(ctx, fields, |fields: &mut FieldsValue| {
            Ok(fields.0.encode())
        })?;
        self.send(ctx, body.as_bytes(), "application/x-www-form-urlencoded")
    }

    fn send_json(self, ctx: &bn_ctx, json: *const c_char) -> Done<u64> {
        self.send(ctx, text(ctx, json)?.as_bytes(), "application/json")
    }

    fn send_form(self, ctx: &bn_ctx, form: u64) -> Done<u64> {
        let form = with(ctx, form, |form: &mut FormValue| Ok(form.0.clone()))?;
        if let Some((_, path, _)) = form.files.first()
            && !host_allows(ctx, c"FileSystem")
        {
            let denied = crate::catalog::fill("client.form_file_denied", &[("path", path)]);
            return Err(WebFailure::InvalidArgument(denied).into());
        }
        let (body, content_type) = form.multipart_with(|path, remaining| {
            read_static_with_ctx(ctx, std::path::Path::new(path), remaining)
                .map(|file| file.bytes)
                .map_err(|error| crate::web::client::map_form_file_error(path, error))
        })?;
        self.send(ctx, &body, &content_type)
    }
}

member!(
    bn_web_client_post(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.Post",
    |ctx| Target { client, method: "POST", url, headers: None, maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_post_with_headers(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PostWithHeaders",
    |ctx| Target { client, method: "POST", url, headers: Some(headers), maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_post_bytes(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.PostBytes",
    |ctx| Target { client, method: "POST", url, headers: None, maximum }.send_bytes(ctx, body, content_type)
);

member!(
    bn_web_client_post_bytes_with_headers(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PostBytesWithHeaders",
    |ctx| Target { client, method: "POST", url, headers: Some(headers), maximum }.send_bytes(ctx, body, content_type)
);

member!(
    bn_web_client_post_fields(
        client: u64,
        url: *const c_char,
        fields: u64,
        maximum: i32
    ) -> u64,
    "Client.PostFields",
    |ctx| Target { client, method: "POST", url, headers: None, maximum }.send_fields(ctx, fields)
);

member!(
    bn_web_client_post_fields_with_headers(
        client: u64,
        url: *const c_char,
        fields: u64,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PostFieldsWithHeaders",
    |ctx| Target { client, method: "POST", url, headers: Some(headers), maximum }.send_fields(ctx, fields)
);

member!(
    bn_web_client_post_form(
        client: u64,
        url: *const c_char,
        form: u64,
        maximum: i32
    ) -> u64,
    "Client.PostForm",
    |ctx| Target { client, method: "POST", url, headers: None, maximum }.send_form(ctx, form)
);

member!(
    bn_web_client_post_form_with_headers(
        client: u64,
        url: *const c_char,
        form: u64,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PostFormWithHeaders",
    |ctx| Target { client, method: "POST", url, headers: Some(headers), maximum }.send_form(ctx, form)
);

member!(
    bn_web_client_post_json(
        client: u64,
        url: *const c_char,
        json: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.PostJson",
    |ctx| Target { client, method: "POST", url, headers: None, maximum }.send_json(ctx, json)
);

member!(
    bn_web_client_post_json_with_headers(
        client: u64,
        url: *const c_char,
        json: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PostJsonWithHeaders",
    |ctx| Target { client, method: "POST", url, headers: Some(headers), maximum }.send_json(ctx, json)
);

member!(
    bn_web_client_put(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.Put",
    |ctx| Target { client, method: "PUT", url, headers: None, maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_put_with_headers(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PutWithHeaders",
    |ctx| Target { client, method: "PUT", url, headers: Some(headers), maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_put_bytes(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.PutBytes",
    |ctx| Target { client, method: "PUT", url, headers: None, maximum }.send_bytes(ctx, body, content_type)
);

member!(
    bn_web_client_put_bytes_with_headers(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PutBytesWithHeaders",
    |ctx| Target { client, method: "PUT", url, headers: Some(headers), maximum }.send_bytes(ctx, body, content_type)
);

member!(
    bn_web_client_patch(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.Patch",
    |ctx| Target { client, method: "PATCH", url, headers: None, maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_patch_with_headers(
        client: u64,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PatchWithHeaders",
    |ctx| Target { client, method: "PATCH", url, headers: Some(headers), maximum }.send_text(ctx, body, content_type)
);

member!(
    bn_web_client_patch_bytes(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        maximum: i32
    ) -> u64,
    "Client.PatchBytes",
    |ctx| Target { client, method: "PATCH", url, headers: None, maximum }.send_bytes(ctx, body, content_type)
);

member!(
    bn_web_client_patch_bytes_with_headers(
        client: u64,
        url: *const c_char,
        body: u64,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.PatchBytesWithHeaders",
    |ctx| Target { client, method: "PATCH", url, headers: Some(headers), maximum }.send_bytes(ctx, body, content_type)
);
