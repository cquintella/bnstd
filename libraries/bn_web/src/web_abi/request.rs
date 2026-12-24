// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `BNWeb.Request` and of the values it gives:
//! `HeaderValues`, `QueryValues` and `Session`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{member, stop_member, void_member};

use super::handles::{
    HeaderValuesValue, QueryValuesValue, RequestValue, SessionValue, publish, with, with_request,
};
use super::outcome::{Done, Fail, host_text, indexed, integer, text};
use crate::web::sessions::RequestSession;
use crate::web::{HeaderValues, QueryValues, Request};
use crate::web_error::WebFailure;

// ---- Request ----------------------------------------------------------------

stop_member!(bn_web_request_create() -> u64, |ctx| {
    publish(ctx, RequestValue(Request::default()))
});

/// The text `read` finds in the `Request` of `handle`.
fn request_text(
    ctx: &bn_ctx,
    handle: u64,
    read: impl FnOnce(&Request) -> Result<String, WebFailure>,
) -> Done<*mut c_char> {
    host_text(
        ctx,
        &with_request(Some(ctx), handle, |request| read(request))?,
    )
}

stop_member!(bn_web_request_method(handle: u64) -> *mut c_char, |ctx| {
    request_text(ctx, handle, |request| Ok(request.method.clone()))
});

stop_member!(bn_web_request_target(handle: u64) -> *mut c_char, |ctx| {
    request_text(ctx, handle, |request| Ok(request.target.path.clone()))
});

stop_member!(bn_web_request_peer_address(handle: u64) -> *mut c_char, |ctx| {
    request_text(ctx, handle, |request| Ok(request.peer_address().to_string()))
});

member!(
    bn_web_request_effective_client_address(handle: u64) -> *mut c_char,
    "Request.EffectiveClientAddress",
    |ctx| request_text(ctx, handle, |request| {
        Ok(request.effective_client_address(false).to_string())
    })
);

member!(
    bn_web_request_param(handle: u64, name: *const c_char) -> *mut c_char,
    "Request.Param",
    |ctx| {
        let name = text(ctx, name)?;
        request_text(ctx, handle, |request| {
            let value = request.param(name).ok_or(WebFailure::RouteParameterNotFound)?;
            Ok(value.to_owned())
        })
    }
);

member!(
    bn_web_request_cookie(handle: u64, name: *const c_char) -> *mut c_char,
    "Request.Cookie",
    |ctx| {
        let name = text(ctx, name)?;
        request_text(ctx, handle, |request| {
            let value = request.cookie(name).ok_or(WebFailure::RequestCookieNotFound)?;
            Ok(value.to_owned())
        })
    }
);

member!(
    bn_web_request_body(handle: u64, maximum: i32) -> *mut c_char,
    "Request.Body",
    |ctx| request_text(ctx, handle, |request| {
        request.body(i128::from(maximum)).map(str::to_owned)
    })
);

member!(
    bn_web_request_headers(handle: u64, name: *const c_char) -> u64,
    "Request.Headers",
    |ctx| {
        let name = text(ctx, name)?;
        let values = with_request(Some(ctx), handle, |request| request.header(name))?;
        publish(ctx, HeaderValuesValue(values))
    }
);

member!(
    bn_web_request_query(handle: u64, name: *const c_char) -> u64,
    "Request.Query",
    |ctx| {
        let name = text(ctx, name)?;
        let values = with_request(Some(ctx), handle, |request| request.query(name))?;
        publish(ctx, QueryValuesValue(values))
    }
);

member!(bn_web_request_session(handle: u64) -> u64, "Request.Session", |ctx| {
    let session = with_request(Some(ctx), handle, |request| {
        request.session.clone().ok_or(WebFailure::SessionsNotEnabled)
    })?;
    publish(ctx, SessionValue(Some(session)))
});

// ---- HeaderValues and QueryValues -------------------------------------------

stop_member!(bn_web_header_values_create() -> u64, |ctx| {
    publish(ctx, HeaderValuesValue(HeaderValues::default()))
});

stop_member!(bn_web_header_values_count(handle: u64) -> i64, |ctx| {
    Ok(with(ctx, handle, |values: &mut HeaderValuesValue| Ok(integer(values.0.count())))?)
});

member!(
    bn_web_header_values_get(handle: u64, index: i32) -> *mut c_char,
    "HeaderValues.Get",
    |ctx| {
        let value = with(ctx, handle, |values: &mut HeaderValuesValue| {
            indexed(index, values.0.count(), |at| values.0.get(at))
        })?;
        host_text(ctx, &value)
    }
);

stop_member!(bn_web_query_values_create() -> u64, |ctx| {
    publish(ctx, QueryValuesValue(QueryValues::default()))
});

stop_member!(bn_web_query_values_count(handle: u64) -> i64, |ctx| {
    Ok(with(ctx, handle, |values: &mut QueryValuesValue| Ok(integer(values.0.count())))?)
});

member!(
    bn_web_query_values_get(handle: u64, index: i32) -> *mut c_char,
    "QueryValues.Get",
    |ctx| {
        let value = with(ctx, handle, |values: &mut QueryValuesValue| {
            indexed(index, values.0.count(), |at| values.0.get(at))
        })?;
        host_text(ctx, &value)
    }
);

// ---- Session ----------------------------------------------------------------

stop_member!(bn_web_session_create() -> u64, |ctx| publish(ctx, SessionValue(None)));

/// Runs `operation` on the `Session` of `handle`; one made by `NEW` belongs
/// to no request.
fn session<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&RequestSession) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    with(ctx, handle, |session: &mut SessionValue| {
        operation(session.0.as_ref().ok_or(WebFailure::SessionsNotEnabled)?)
    })
}

stop_member!(bn_web_session_id(handle: u64) -> *mut c_char, |ctx| {
    // TODO (normative gap): `Id` has no `OR Error`, so a session made by `NEW`,
    // or one the system has no entropy for, answers the empty text.
    let id = with(ctx, handle, |session: &mut SessionValue| {
        Ok(session.0.as_ref().and_then(|session| session.id().ok()))
    })?;
    host_text(ctx, id.as_deref().unwrap_or_default())
});

member!(
    bn_web_session_get(handle: u64, key: *const c_char) -> *mut c_char,
    "Session.Get",
    |ctx| {
        let key = text(ctx, key)?;
        let value = session(ctx, handle, |session| {
            session.get(key)?.ok_or(WebFailure::SessionKeyNotFound)
        })?;
        host_text(ctx, &value)
    }
);

void_member!(
    bn_web_session_set(handle: u64, key: *const c_char, value: *const c_char),
    "Session.Set",
    |ctx| {
        let (key, value) = (text(ctx, key)?, text(ctx, value)?);
        Ok(session(ctx, handle, |session| session.set(key, value))?)
    }
);

void_member!(
    bn_web_session_remove(handle: u64, key: *const c_char),
    "Session.Remove",
    |ctx| {
        let key = text(ctx, key)?;
        Ok(session(ctx, handle, |session| {
            session.remove(key)?.then_some(()).ok_or(WebFailure::SessionKeyNotFound)
        })?)
    }
);

void_member!(bn_web_session_rotate(handle: u64), "Session.Rotate", |ctx| {
    Ok(session(ctx, handle, |session| session.rotate().map(drop))?)
});

void_member!(bn_web_session_end(handle: u64), "Session.End", |ctx| {
    Ok(session(ctx, handle, |session| {
        session.end();
        Ok(())
    })?)
});
