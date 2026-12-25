// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNWeb.Client` transfer every verb uses, the verbs without a body,
//! `Request` and `RequestMethod`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{member, stop_member, void_member};

use super::access::log_client_access;
use super::handles::{
    ClientEntry, ClientValue, HeadersValue, QueryValue, ReplyValue, ResponseValue, active_client,
    publish, with,
};
use super::outcome::{Done, Fail, text};
use crate::catalog::generated::web as txt;
use crate::web::ClientReply;

/// Turns the access log of a closed client off.
const NO_LOGGER_SLOT: i32 = -1;

/// One request of a `Client`.
#[derive(Clone, Copy)]
pub(super) struct Sent<'a> {
    pub(super) client: u64,
    pub(super) method: &'a str,
    pub(super) url: &'a str,
    pub(super) body: &'a [u8],
    pub(super) content_type: Option<&'a str>,
    /// The `Headers` handle of a `WithHeaders` member.
    pub(super) headers: Option<u64>,
    /// Headers the member adds unless the program set them.
    pub(super) defaults: &'a [(&'a str, &'a str)],
    pub(super) maximum: i32,
    /// Whether the member gives the body decoded.
    pub(super) decoded: bool,
}

impl<'a> Sent<'a> {
    /// A request of `method` with no body.
    pub(super) const fn plain(
        client: u64,
        method: &'a str,
        url: &'a str,
        headers: Option<u64>,
        maximum: i32,
    ) -> Self {
        Self {
            client,
            method,
            url,
            body: &[],
            content_type: None,
            headers,
            defaults: &[],
            maximum,
            decoded: false,
        }
    }

    /// Sends the request and gives its reply.
    pub(super) fn reply(self, ctx: &bn_ctx) -> Done<ClientReply> {
        let options = active_client(ctx, self.client)?;
        let mut headers = match self.headers {
            Some(handle) => with(ctx, handle, |headers: &mut HeadersValue| {
                Ok(headers.0.entries.clone())
            })?,
            None => Vec::new(),
        };
        let encoding = [("accept-encoding", txt::MSG_GZIP_DEFLATE)];
        let encoding: &[(&str, &str)] = if self.decoded { &encoding } else { &[] };
        for (name, value) in self.defaults.iter().chain(encoding) {
            if !headers
                .iter()
                .any(|(set, _)| set.eq_ignore_ascii_case(name))
            {
                headers.push(((*name).to_owned(), (*value).to_owned()));
            }
        }
        let outcome = crate::web::Transfer {
            method: self.method,
            url: self.url,
            body: self.body,
            content_type: self.content_type,
            headers,
            maximum: i64::from(self.maximum),
            policy: None,
            options: Some(&options),
        }
        .run();
        if let Some(access) = &outcome.access {
            log_client_access(ctx, self.client, self.method, self.url, access)?;
        }
        let mut reply = outcome.result?;
        if self.decoded {
            reply.decode_body_in_place(i64::from(self.maximum))?;
        }
        Ok(reply)
    }

    /// Sends the request and gives the handle of its reply.
    pub(super) fn send(self, ctx: &bn_ctx) -> Done<u64> {
        let reply = self.reply(ctx)?;
        publish(ctx, ReplyValue(reply))
    }
}

// ---- Client -----------------------------------------------------------------

stop_member!(bn_web_client_create() -> u64, |ctx| {
    crate::host_facts::learn(ctx);
    publish(ctx, ClientValue(ClientEntry::default()))
});

void_member!(bn_web_client_close(client: u64), "Client.Close", |ctx| {
    Ok(with(ctx, client, |client: &mut ClientValue| {
        client.0.closed = true;
        client.0.access_logs.attach_slot(NO_LOGGER_SLOT);
        Ok(())
    })?)
});

member!(
    bn_web_client_request(
        client: u64,
        method: *const c_char,
        url: *const c_char,
        body: *const c_char
    ) -> u64,
    "Client.Request",
    |ctx| {
        let (method, url, body) = (text(ctx, method)?, text(ctx, url)?, text(ctx, body)?);
        let options = active_client(ctx, client)?;
        let outcome = crate::web::client::request(method, url, body, Some(&options));
        if let Some(access) = &outcome.access {
            log_client_access(ctx, client, method, url, access)?;
        }
        publish(ctx, ResponseValue(outcome.result?))
    }
);

// ---- Verbs without a body ---------------------------------------------------

member!(
    bn_web_client_get(client: u64, url: *const c_char, maximum: i32) -> u64,
    "Client.Get",
    |ctx| Sent::plain(client, "GET", text(ctx, url)?, None, maximum).send(ctx)
);

member!(
    bn_web_client_get_with_headers(
        client: u64,
        url: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.GetWithHeaders",
    |ctx| Sent::plain(client, "GET", text(ctx, url)?, Some(headers), maximum).send(ctx)
);

member!(
    bn_web_client_get_decoded(client: u64, url: *const c_char, maximum: i32) -> u64,
    "Client.GetDecoded",
    |ctx| {
        let sent = Sent::plain(client, "GET", text(ctx, url)?, None, maximum);
        Sent { decoded: true, ..sent }.send(ctx)
    }
);

member!(
    bn_web_client_get_decoded_with_headers(
        client: u64,
        url: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.GetDecodedWithHeaders",
    |ctx| {
        let sent = Sent::plain(client, "GET", text(ctx, url)?, Some(headers), maximum);
        Sent { decoded: true, ..sent }.send(ctx)
    }
);

/// `url` with the encoded `Query` of `query` added.
fn url_with_query(ctx: &bn_ctx, url: *const c_char, query: u64) -> Done<String> {
    let url = text(ctx, url)?;
    let query = with(ctx, query, |query: &mut QueryValue| Ok(query.0.encode()))?;
    if query.is_empty() {
        return Ok(url.to_owned());
    }
    let separator = if url.contains('?') { '&' } else { '?' };
    Ok(format!("{url}{separator}{query}"))
}

member!(
    bn_web_client_get_query(client: u64, url: *const c_char, query: u64, maximum: i32) -> u64,
    "Client.GetQuery",
    |ctx| {
        let url = url_with_query(ctx, url, query)?;
        Sent::plain(client, "GET", &url, None, maximum).send(ctx)
    }
);

member!(
    bn_web_client_get_query_with_headers(
        client: u64,
        url: *const c_char,
        query: u64,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.GetQueryWithHeaders",
    |ctx| {
        let url = url_with_query(ctx, url, query)?;
        Sent::plain(client, "GET", &url, Some(headers), maximum).send(ctx)
    }
);

member!(
    bn_web_client_head(client: u64, url: *const c_char, maximum: i32) -> u64,
    "Client.Head",
    |ctx| Sent::plain(client, "HEAD", text(ctx, url)?, None, maximum).send(ctx)
);

member!(
    bn_web_client_head_with_headers(
        client: u64,
        url: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.HeadWithHeaders",
    |ctx| Sent::plain(client, "HEAD", text(ctx, url)?, Some(headers), maximum).send(ctx)
);

member!(
    bn_web_client_delete(client: u64, url: *const c_char, maximum: i32) -> u64,
    "Client.Delete",
    |ctx| Sent::plain(client, "DELETE", text(ctx, url)?, None, maximum).send(ctx)
);

member!(
    bn_web_client_delete_with_headers(
        client: u64,
        url: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.DeleteWithHeaders",
    |ctx| Sent::plain(client, "DELETE", text(ctx, url)?, Some(headers), maximum).send(ctx)
);

member!(
    bn_web_client_options(client: u64, url: *const c_char, maximum: i32) -> u64,
    "Client.Options",
    |ctx| Sent::plain(client, "OPTIONS", text(ctx, url)?, None, maximum).send(ctx)
);

member!(
    bn_web_client_options_with_headers(
        client: u64,
        url: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.OptionsWithHeaders",
    |ctx| Sent::plain(client, "OPTIONS", text(ctx, url)?, Some(headers), maximum).send(ctx)
);

member!(
    bn_web_client_request_method(
        client: u64,
        method: *const c_char,
        url: *const c_char,
        body: *const c_char,
        content_type: *const c_char,
        headers: u64,
        maximum: i32
    ) -> u64,
    "Client.RequestMethod",
    |ctx| {
        let (method, url) = (text(ctx, method)?, text(ctx, url)?);
        let sent = Sent::plain(client, method, url, Some(headers), maximum);
        Sent {
            body: text(ctx, body)?.as_bytes(),
            content_type: Some(text(ctx, content_type)?),
            ..sent
        }
        .send(ctx)
    }
);
