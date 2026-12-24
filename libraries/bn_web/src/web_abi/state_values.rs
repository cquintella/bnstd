// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of the state a program keeps: `CookieJar`, `SessionStore` and
//! `Scraper`.

use std::ffi::c_char;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{member, stop_member, void_member};

use super::handles::{CookieJarValue, ScraperValue, SessionStoreValue, cookie_jar, publish, with};
use super::outcome::{Done, Fail, host_text, integer, text};
use super::response::cookie_policy;
use crate::web_error::WebFailure;
use crate::web_state::{CookieJar, CookieOptions, Scraper, SessionStore, cookie_max_age};

// ---- CookieJar --------------------------------------------------------------

stop_member!(bn_web_cookie_jar_create() -> u64, |ctx| {
    publish(ctx, CookieJarValue(Arc::new(Mutex::new(CookieJar::default()))))
});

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
    Ok(cookie_jar(ctx, handle, |jar| {
        jar.set_with_options(name, value, domain, path, age, options)
    })?)
}

void_member!(
    bn_web_cookie_jar_set(
        handle: u64,
        name: *const c_char,
        value: *const c_char,
        domain: *const c_char,
        path: *const c_char,
        max_age_ms: i32
    ),
    "CookieJar.Set",
    |ctx| {
        let cookie = CookieArguments { name, value, domain, path, max_age_ms };
        set_cookie(ctx, handle, cookie, CookieOptions::default())
    }
);

void_member!(
    bn_web_cookie_jar_set_with_policy(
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
    "CookieJar.SetWithPolicy",
    |ctx| {
        let cookie = CookieArguments { name, value, domain, path, max_age_ms };
        let options = cookie_policy(ctx, secure, http_only, same_site)?;
        set_cookie(ctx, handle, cookie, options)
    }
);

member!(
    bn_web_cookie_jar_get(
        handle: u64,
        name: *const c_char,
        domain: *const c_char,
        path: *const c_char
    ) -> *mut c_char,
    "CookieJar.Get",
    |ctx| {
        let (name, domain, path) = (text(ctx, name)?, text(ctx, domain)?, text(ctx, path)?);
        let value = cookie_jar(ctx, handle, |jar| {
            jar.get(name, domain, path).ok_or(WebFailure::CookieNotFound)
        })?;
        host_text(ctx, &value)
    }
);

void_member!(
    bn_web_cookie_jar_delete(
        handle: u64,
        name: *const c_char,
        domain: *const c_char,
        path: *const c_char
    ),
    "CookieJar.Delete",
    |ctx| {
        let (name, domain, path) = (text(ctx, name)?, text(ctx, domain)?, text(ctx, path)?);
        Ok(cookie_jar(ctx, handle, |jar| {
            jar.delete(name, domain, path);
            Ok(())
        })?)
    }
);

stop_member!(bn_web_cookie_jar_count(handle: u64) -> i64, |ctx| {
    Ok(cookie_jar(ctx, handle, |jar| Ok(integer(jar.len())))?)
});

// ---- SessionStore -----------------------------------------------------------

/// The bounds the constructor holds its values to: it has no `OR Error`.
const CONSTRUCTOR_IDLE_MS: std::ops::RangeInclusive<i32> = 1..=1_800_000;
const CONSTRUCTOR_CAPACITY: std::ops::RangeInclusive<i32> = 1..=10_000;

/// A negative idle time becomes zero, which the store refuses.
fn idle(milliseconds: i32) -> Duration {
    Duration::from_millis(u64::try_from(milliseconds).unwrap_or(0))
}

fn store<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut SessionStore) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    with(ctx, handle, |store: &mut SessionStoreValue| {
        operation(&mut store.0)
    })
}

// TODO (normative gap): the constructor has no `OR Error`, and `bnweb.md` does
// not say what it does with a value out of range; it takes the nearest bound.
stop_member!(bn_web_session_store_construct(capacity: i32, idle_ms: i32) -> u64, |ctx| {
    let capacity = capacity.clamp(*CONSTRUCTOR_CAPACITY.start(), *CONSTRUCTOR_CAPACITY.end());
    let idle_ms = idle_ms.clamp(*CONSTRUCTOR_IDLE_MS.start(), *CONSTRUCTOR_IDLE_MS.end());
    publish(ctx, SessionStoreValue(SessionStore::new(capacity.into(), idle(idle_ms))?))
});

member!(
    bn_web_session_store_new(capacity: i32, idle_ms: i32) -> u64,
    "SessionStore.New",
    |ctx| publish(ctx, SessionStoreValue(SessionStore::new(capacity.into(), idle(idle_ms))?))
);

member!(
    bn_web_session_store_create(handle: u64, value: *const c_char) -> *mut c_char,
    "SessionStore.Create",
    |ctx| {
        let value = text(ctx, value)?;
        host_text(ctx, &store(ctx, handle, |store| store.create(value))?)
    }
);

member!(
    bn_web_session_store_get(handle: u64, id: *const c_char) -> *mut c_char,
    "SessionStore.Get",
    |ctx| {
        let id = text(ctx, id)?;
        let value = store(ctx, handle, |store| {
            store.get(id).ok_or(WebFailure::SessionNotFound)
        })?;
        host_text(ctx, &value)
    }
);

void_member!(
    bn_web_session_store_set(handle: u64, id: *const c_char, value: *const c_char),
    "SessionStore.Set",
    |ctx| {
        let (id, value) = (text(ctx, id)?, text(ctx, value)?);
        Ok(store(ctx, handle, |store| store.set(id, value))?)
    }
);

member!(
    bn_web_session_store_rotate(
        handle: u64,
        id: *const c_char,
        value: *const c_char
    ) -> *mut c_char,
    "SessionStore.Rotate",
    |ctx| {
        let (id, value) = (text(ctx, id)?, text(ctx, value)?);
        host_text(ctx, &store(ctx, handle, |store| store.rotate(id, value))?)
    }
);

void_member!(
    bn_web_session_store_delete(handle: u64, id: *const c_char),
    "SessionStore.Delete",
    |ctx| {
        let id = text(ctx, id)?;
        Ok(store(ctx, handle, |store| store.delete(id))?)
    }
);

// ---- Scraper ----------------------------------------------------------------

stop_member!(bn_web_scraper_create(html: *const c_char) -> u64, |ctx| {
    // The constructor has no `OR Error`: `Text` reports what `html` lacks.
    let parsed = text(ctx, html).and_then(Scraper::parse);
    publish(ctx, ScraperValue(parsed))
});

member!(bn_web_scraper_parse(html: *const c_char) -> u64, "Scraper.Parse", |ctx| {
    let parsed = Scraper::parse(text(ctx, html)?)?;
    publish(ctx, ScraperValue(Ok(parsed)))
});

member!(
    bn_web_scraper_text(handle: u64, selector: *const c_char) -> *mut c_char,
    "Scraper.Text",
    |ctx| {
        let selector = text(ctx, selector)?;
        let found = with(ctx, handle, |scraper: &mut ScraperValue| {
            scraper.0.as_ref().map_err(Clone::clone)?.text(selector)
        })?;
        host_text(ctx, &found)
    }
);
