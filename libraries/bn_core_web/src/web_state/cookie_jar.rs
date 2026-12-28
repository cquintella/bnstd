// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The cookies a program sets and those a client receives (`bnweb.md`,
//! "Cookies a client receives").

use std::cmp::Reverse;
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{
    COOKIE_NAME_BYTES, COOKIE_VALUE_BYTES, CookieOptions, SameSite, check_cookie, cookie_date,
};
use crate::web_error::WebFailure;
use crate::web_limits::web_limits;

/// Name, domain, path.
type CookieKey = (String, String, String);

/// How long a received cookie without `Max-Age` and `Expires` lasts.
const DEFAULT_AGE: Duration = Duration::from_hours(1);

#[derive(Debug)]
struct StoredCookie {
    value: String,
    expiry: Instant,
    options: CookieOptions,
    /// Sent to its domain only, not to the subdomains.
    is_host_only: bool,
    /// The place in the order the cookies came in; the lowest is the oldest.
    order: u64,
}

#[derive(Debug, Default)]
pub struct CookieJar {
    values: HashMap<CookieKey, StoredCookie>,
    next_order: u64,
}

fn is_address(host: &str) -> bool {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok()
}

/// Whether `host` is under `domain` (RFC 6265, section 5.1.3); an address has
/// no parent.
fn is_subdomain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.ends_with('.') && rest.len() > 1)
        && !is_address(host)
}

/// RFC 6265, section 5.1.4.
fn path_matches(requested: &str, cookie: &str) -> bool {
    requested
        .strip_prefix(cookie)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || cookie.ends_with('/'))
}

fn path_of(target: &str) -> &str {
    target.split('?').next().unwrap_or("/")
}

/// The path of a cookie that names none: the directory of the request.
fn default_path(target: &str) -> &str {
    let path = path_of(target);
    match path.rfind('/') {
        Some(end) if end > 0 && path.starts_with('/') => &path[..end],
        _ => "/",
    }
}

/// The `Max-Age` text in seconds; a number too large to hold is a long time.
/// `None` for a text that is not a number, which RFC 6265 ignores.
fn age(text: &str) -> Option<Duration> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if digits.len() < text.len() {
        return Some(Duration::ZERO);
    }
    Some(digits.parse().map_or(Duration::MAX, Duration::from_secs))
}

/// How long a cookie lasts from now until the date `Expires` names; none for a
/// date that passed. `None` for a text that is not a date.
fn time_until(text: &str) -> Option<Duration> {
    let date = cookie_date::parse(text)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    // A date before 1970 passed too.
    let date = Duration::from_millis(u64::try_from(date).unwrap_or_default());
    Some(date.saturating_sub(now))
}

impl StoredCookie {
    fn goes_to(&self, domain: &str, host: &str) -> bool {
        domain == host || (!self.is_host_only && is_subdomain(host, domain))
    }
}

impl CookieJar {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores a cookie for `domain` and its subdomains, with the default
    /// policy.
    ///
    /// # Errors
    ///
    /// As [`Self::set_with_options`].
    pub fn set(
        &mut self,
        name: &str,
        value: &str,
        domain: &str,
        path: &str,
        max_age: Duration,
    ) -> Result<(), WebFailure> {
        self.set_with_options(name, value, domain, path, max_age, CookieOptions::default())
    }

    /// Stores a cookie for `domain` and its subdomains; a zero `max_age`
    /// removes it.
    ///
    /// # Errors
    ///
    /// `InvalidCookieBounds` for an empty or too long part, or one with a
    /// character that would end it, as in `Response.SetCookie`.
    pub fn set_with_options(
        &mut self,
        name: &str,
        value: &str,
        domain: &str,
        path: &str,
        max_age: Duration,
        options: CookieOptions,
    ) -> Result<(), WebFailure> {
        check_cookie(name, value, Some(domain), path)?;
        self.store((name, domain, path), value, max_age, options, false)
    }

    fn store(
        &mut self,
        (name, domain, path): (&str, &str, &str),
        value: &str,
        max_age: Duration,
        options: CookieOptions,
        is_host_only: bool,
    ) -> Result<(), WebFailure> {
        if name.is_empty()
            || name.len() > COOKIE_NAME_BYTES
            || value.len() > COOKIE_VALUE_BYTES
            || domain.is_empty()
            || path.is_empty()
        {
            return Err(WebFailure::InvalidCookieBounds);
        }
        let key = (name.into(), domain.to_ascii_lowercase(), path.into());
        if max_age.is_zero() {
            self.values.remove(&key);
            return Ok(());
        }
        let longest = Duration::from_secs(web_limits().cookie_age_seconds);
        self.make_room(&key);
        // A cookie set again keeps its place (RFC 6265, section 5.3).
        let order = self
            .values
            .get(&key)
            .map_or(self.next_order, |old| old.order);
        self.next_order += 1;
        self.values.insert(
            key,
            StoredCookie {
                value: value.into(),
                expiry: Instant::now() + max_age.min(longest),
                options,
                is_host_only,
                order,
            },
        );
        Ok(())
    }

    fn remove_expired(&mut self) {
        let now = Instant::now();
        self.values.retain(|_, cookie| now < cookie.expiry);
    }

    /// Leaves a place for `key`: the oldest cookie of its domain goes when the
    /// domain is full, the oldest of all when the jar is.
    fn make_room(&mut self, key: &CookieKey) {
        if self.values.contains_key(key) {
            return;
        }
        self.remove_expired();
        let limits = web_limits();
        let in_domain = self.values.keys().filter(|(_, domain, _)| *domain == key.1);
        if in_domain.count() >= limits.cookies_per_domain {
            self.remove_oldest(|domain| domain == key.1);
        } else if self.values.len() >= limits.cookies_per_jar {
            self.remove_oldest(|_| true);
        }
    }

    fn remove_oldest(&mut self, is_candidate: impl Fn(&str) -> bool) {
        let oldest = self
            .values
            .iter()
            .filter(|((_, domain, _), _)| is_candidate(domain))
            .min_by_key(|(_, cookie)| cookie.order)
            .map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            self.values.remove(&key);
        }
    }

    pub fn get(&mut self, name: &str, domain: &str, path: &str) -> Option<String> {
        self.remove_expired();
        let host = domain.to_ascii_lowercase();
        self.values
            .iter()
            .filter(|((cookie_name, cookie_domain, cookie_path), cookie)| {
                cookie_name == name
                    && cookie.goes_to(cookie_domain, &host)
                    && path_matches(path, cookie_path)
            })
            .max_by_key(|((_, _, cookie_path), _)| cookie_path.len())
            .map(|(_, cookie)| cookie.value.clone())
    }

    #[cfg(test)]
    #[must_use]
    pub fn options(&self, name: &str, domain: &str, path: &str) -> Option<CookieOptions> {
        self.values
            .get(&(name.into(), domain.to_ascii_lowercase(), path.into()))
            .map(|cookie| cookie.options)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn delete(&mut self, name: &str, domain: &str, path: &str) {
        self.values
            .remove(&(name.into(), domain.to_ascii_lowercase(), path.into()));
    }

    /// Formats a `Cookie` request header for `(host, target, is_https)`,
    /// pruning expired entries: the longest path first, then the oldest cookie
    /// (RFC 6265, section 5.4).
    pub fn header_for(&mut self, host: &str, target: &str, is_https: bool) -> Option<String> {
        self.remove_expired();
        let host = host.to_ascii_lowercase();
        let path = path_of(target);
        let mut sent: Vec<(&CookieKey, &StoredCookie)> = self
            .values
            .iter()
            .filter(|((_, cookie_domain, cookie_path), cookie)| {
                (!cookie.options.secure || is_https)
                    && cookie.goes_to(cookie_domain, &host)
                    && path_matches(path, cookie_path)
            })
            .collect();
        if sent.is_empty() {
            return None;
        }
        sent.sort_unstable_by_key(|((_, _, path), cookie)| (Reverse(path.len()), cookie.order));
        let pairs: Vec<String> = sent
            .into_iter()
            .map(|((name, _, _), cookie)| format!("{name}={}", cookie.value))
            .collect();
        Some(pairs.join("; "))
    }

    /// Whether the jar holds a `Secure` cookie that one of `name` for `domain`
    /// and `path` would hide (rfc6265bis, section 5.7, step 16).
    fn holds_secure(&self, name: &str, domain: &str, path: &str) -> bool {
        self.values
            .iter()
            .any(|((held_name, held_domain, held_path), held)| {
                held.options.secure
                    && held_name == name
                    && (held_domain == domain
                        || is_subdomain(held_domain, domain)
                        || is_subdomain(domain, held_domain))
                    && path_matches(path, held_path)
            })
    }

    /// Stores one `Set-Cookie` header of the reply `host` gave to `target`; a
    /// cookie the host may not set is ignored, and so is one that came over
    /// `http` and is `Secure` or would hide a `Secure` one.
    pub fn ingest_set_cookie(&mut self, header: &str, host: &str, target: &str, is_https: bool) {
        let mut parts = header.split(';');
        let Some((name, value)) = parts.next().and_then(|first| first.split_once('=')) else {
            return;
        };
        let host = host.to_ascii_lowercase();
        let mut named_domain = None;
        let mut path = default_path(target).to_owned();
        let (mut max_age, mut until_date) = (None, None);
        let mut options = CookieOptions {
            secure: false,
            http_only: false,
            same_site: SameSite::Lax,
        };
        for part in parts {
            let (attribute, text) = part.split_once('=').unwrap_or((part, ""));
            let text = text.trim();
            match attribute.trim().to_ascii_lowercase().as_str() {
                "secure" => options.secure = true,
                "httponly" => options.http_only = true,
                "domain" => {
                    let named = text.strip_prefix('.').unwrap_or(text);
                    named_domain = (!named.is_empty()).then(|| named.to_ascii_lowercase());
                }
                "path" => {
                    let named = if text.starts_with('/') {
                        text
                    } else {
                        default_path(target)
                    };
                    named.clone_into(&mut path);
                }
                "max-age" => max_age = age(text).or(max_age),
                "expires" => until_date = time_until(text).or(until_date),
                "samesite" => {
                    options.same_site = match text.to_ascii_lowercase().as_str() {
                        "strict" => SameSite::Strict,
                        "none" => SameSite::None,
                        _ => SameSite::Lax,
                    };
                }
                _ => {}
            }
        }
        let has_subdomains = host.contains('.') && !is_address(&host);
        let is_host_only = match &named_domain {
            None => true,
            Some(named) if *named == host => !has_subdomains,
            Some(named) if named.contains('.') && is_subdomain(&host, named) => false,
            Some(_) => return,
        };
        let domain = named_domain.unwrap_or(host);
        let name = name.trim();
        self.remove_expired();
        if !is_https && (options.secure || self.holds_secure(name, &domain, &path)) {
            return;
        }
        // A part out of bounds: the cookie is ignored too.
        let _ = self.store(
            (name, &domain, &path),
            value.trim(),
            max_age.or(until_date).unwrap_or(DEFAULT_AGE),
            options,
            is_host_only,
        );
    }
}
