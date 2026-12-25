// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `BNWeb.Response`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{member, stop_member, void_member};

use super::BN_FALSE;
use super::handles::{ResponseValue, publish, with_response};
use super::outcome::{Done, Fail, host_text, invalid, text};
use crate::web::Response;
use crate::web_error::WebFailure;
use crate::web_state::{CookieOptions, cookie_max_age};

/// Runs `change` on the `Response` of `handle`, which must be open.
fn change(
    ctx: &bn_ctx,
    handle: u64,
    change: impl FnOnce(&mut Response) -> Result<(), WebFailure>,
) -> Done<()> {
    Ok(with_response(Some(ctx), handle, |response| {
        response.ensure_open()?;
        change(response)
    })?)
}

stop_member!(bn_web_response_create() -> u64, |ctx| {
    publish(ctx, ResponseValue(Response::default()))
});

stop_member!(bn_web_response_status(handle: u64) -> i64, |ctx| {
    Ok(with_response(Some(ctx), handle, |response| Ok(i64::from(response.status)))?)
});

void_member!(bn_web_response_set_status(handle: u64, status: i32), "Response.SetStatus", |ctx| {
    let status = u16::try_from(status).map_err(|_| invalid("response.status_range"))?;
    change(ctx, handle, |response| response.set_status(status))
});

void_member!(
    bn_web_response_set_header(handle: u64, name: *const c_char, value: *const c_char),
    "Response.SetHeader",
    |ctx| {
        let (name, value) = (text(ctx, name)?, text(ctx, value)?);
        change(ctx, handle, |response| response.set_header(name, value))
    }
);

member!(
    bn_web_response_header(handle: u64, name: *const c_char) -> *mut c_char,
    "Response.Header",
    |ctx| {
        let name = text(ctx, name)?;
        let value = with_response(Some(ctx), handle, |response| {
            response.header(name).map(str::to_owned).ok_or_else(|| {
                WebFailure::HeaderNotFound(
                    crate::catalog::text("response.header_missing").into(),
                )
            })
        })?;
        host_text(ctx, &value)
    }
);

/// The policy the arguments of a `WithPolicy` member name.
pub(super) fn cookie_policy(
    ctx: &bn_ctx,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> Result<CookieOptions, WebFailure> {
    CookieOptions::from_policy(
        secure != BN_FALSE,
        http_only != BN_FALSE,
        text(ctx, same_site)?,
    )
}

/// The texts of a cookie as its member receives them.
#[derive(Clone, Copy)]
struct CookieArguments {
    name: *const c_char,
    value: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i32,
}

fn set_cookie(
    ctx: &bn_ctx,
    handle: u64,
    cookie: CookieArguments,
    options: CookieOptions,
) -> Done<()> {
    let (name, value) = (text(ctx, cookie.name)?, text(ctx, cookie.value)?);
    let (domain, path) = (text(ctx, cookie.domain)?, text(ctx, cookie.path)?);
    let age = cookie_max_age(cookie.max_age_ms.into())?;
    let max_age = (!age.is_zero()).then_some(age);
    let domain = (!domain.is_empty()).then_some(domain);
    change(ctx, handle, |response| {
        response.set_cookie(name, value, domain, path, max_age, options)
    })
}

void_member!(
    bn_web_response_set_cookie(
        handle: u64,
        name: *const c_char,
        value: *const c_char,
        domain: *const c_char,
        path: *const c_char,
        max_age_ms: i32
    ),
    "Response.SetCookie",
    |ctx| {
        let cookie = CookieArguments { name, value, domain, path, max_age_ms };
        set_cookie(ctx, handle, cookie, CookieOptions::default())
    }
);

void_member!(
    bn_web_response_set_cookie_with_policy(
        handle: u64,
        name: *const c_char,
        value: *const c_char,
        domain: *const c_char,
        path: *const c_char,
        max_age_ms: i32,
        secure: i32,
        http_only: i32,
        same_site: *const c_char
    ),
    "Response.SetCookieWithPolicy",
    |ctx| {
        let cookie = CookieArguments { name, value, domain, path, max_age_ms };
        let options = cookie_policy(ctx, secure, http_only, same_site)?;
        set_cookie(ctx, handle, cookie, options)
    }
);

void_member!(
    bn_web_response_clear_cookie(
        handle: u64,
        name: *const c_char,
        domain: *const c_char,
        path: *const c_char
    ),
    "Response.ClearCookie",
    |ctx| {
        let (name, domain, path) = (text(ctx, name)?, text(ctx, domain)?, text(ctx, path)?);
        let domain = (!domain.is_empty()).then_some(domain);
        change(ctx, handle, |response| response.clear_cookie(name, domain, path))
    }
);

void_member!(
    bn_web_response_write(handle: u64, body: *const c_char),
    "Response.Write",
    |ctx| {
        let body = text(ctx, body)?;
        change(ctx, handle, |response| response.write(body))
    }
);

void_member!(bn_web_response_commit(handle: u64), "Response.Commit", |ctx| {
    change(ctx, handle, Response::commit)
});

stop_member!(bn_web_response_is_committed(handle: u64) -> i32, |ctx| {
    Ok(with_response(Some(ctx), handle, |response| Ok(i32::from(response.is_committed())))?)
});

void_member!(bn_web_response_close(handle: u64), "Response.Close", |ctx| {
    Ok(with_response(Some(ctx), handle, |response| {
        response.close();
        Ok(())
    })?)
});
