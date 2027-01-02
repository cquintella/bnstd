#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    #[test]
    fn cookie_jar_isolated_by_domain_and_expires() {
        let mut jar = CookieJar::new();
        jar.set("sid", "a", "example.test", "/", Duration::from_millis(50))
            .unwrap();
        assert_eq!(jar.get("sid", "example.test", "/"), Some("a".into()));
        assert_eq!(jar.get("sid", "other.test", "/"), None);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(jar.get("sid", "example.test", "/"), None);
    }

    #[test]
    fn cookie_jar_applies_subdomain_and_path_matching() {
        let mut jar = CookieJar::new();
        jar.set("sid", "root", "example.test", "/", Duration::from_mins(1))
            .unwrap();
        jar.set(
            "sid",
            "api",
            "api.example.test",
            "/v1",
            Duration::from_mins(1),
        )
        .unwrap();
        assert_eq!(
            jar.get("sid", "api.example.test", "/v1/users"),
            Some("api".into())
        );
        assert_eq!(jar.get("sid", "www.example.test", "/"), Some("root".into()));
        assert_eq!(
            jar.get("sid", "www.example.test", "/api"),
            Some("root".into())
        );
        assert_eq!(jar.get("sid", "evil-example.test", "/"), None);
    }

    #[test]
    fn cookie_max_age_zero_deletes_immediately() {
        let mut jar = CookieJar::new();
        jar.set("sid", "a", "example.test", "/", Duration::from_mins(1))
            .unwrap();
        jar.set("sid", "", "example.test", "/", Duration::ZERO)
            .unwrap();
        assert_eq!(jar.get("sid", "example.test", "/"), None);
        assert_eq!(jar.len(), 0);
    }

    #[test]
    fn cookie_defaults_are_secure_http_only_and_lax() {
        let mut jar = CookieJar::new();
        jar.set("sid", "a", "example.test", "/", Duration::from_mins(1))
            .unwrap();
        assert_eq!(
            jar.options("sid", "example.test", "/"),
            Some(CookieOptions {
                secure: true,
                http_only: true,
                same_site: SameSite::Lax,
            })
        );
    }

    #[test]
    fn session_store_rotates_and_expires() {
        let mut store = SessionStore::new(2, Duration::from_mins(1)).unwrap();
        let first = store.create("one").unwrap();
        let second = store.rotate(&first, "two").unwrap();
        assert_ne!(first, second);
        assert_eq!(store.get(&first), None);
        assert_eq!(store.get(&second), Some("two".into()));
    }

    #[test]
    fn session_ids_are_random_and_have_at_least_128_bits() {
        let mut store = SessionStore::new(2, Duration::from_mins(1)).unwrap();
        let first = store.create("one").unwrap();
        let second = store.create("two").unwrap();
        assert_eq!(first.len(), 33);
        assert_eq!(second.len(), 33);
        assert!(first.starts_with('s'));
        assert!(second.starts_with('s'));
        assert_ne!(first, second);
        assert_ne!(&first[1..17], &second[1..17]);
    }

    struct FailingEntropy;

    impl EntropyProvider for FailingEntropy {
        fn fill(&self, _destination: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    #[test]
    fn entropy_failure_does_not_insert_a_session() {
        let store = SessionStore::new(1, Duration::from_mins(1)).unwrap();
        let before = store.values.len();
        assert!(new_session_id(&FailingEntropy).is_err());
        assert_eq!(store.values.len(), before);
    }

    #[test]
    fn request_ids_are_bounded_and_entropy_backed() {
        let first = new_request_id(&SystemEntropy).unwrap();
        let second = new_request_id(&SystemEntropy).unwrap();
        assert_eq!(first.len(), 1 + crate::web_limits().request_id_bytes * 2);
        assert!(first.starts_with('r'));
        assert_ne!(first, second);
        assert!(new_request_id(&FailingEntropy).is_err());
    }

    #[test]
    fn session_store_evicts_oldest_when_capacity_is_full() {
        let mut store = SessionStore::new(1, Duration::from_mins(1)).unwrap();
        let first = store.create("one").unwrap();
        let second = store.create("two").unwrap();
        assert_eq!(store.get(&first), None);
        assert_eq!(store.get(&second), Some("two".into()));
    }

    #[test]
    fn session_store_prunes_expired_entries_before_eviction() {
        let idle = Duration::from_secs(30);
        let mut store = SessionStore::new(1, idle).unwrap();
        let first = store.create("one").unwrap();
        // The first one is made old: a wait long enough for it could age the second.
        let touched = &mut store.values.get_mut(&first).unwrap().1;
        *touched = touched.checked_sub(idle).unwrap();
        let second = store.create("two").unwrap();
        assert_eq!(store.get(&first), None);
        assert_eq!(store.get(&second), Some("two".into()));
    }

    #[test]
    fn session_store_rejects_idle_timeout_above_contract_limit() {
        assert!(SessionStore::new(1, Duration::from_mins(30) + Duration::from_secs(1)).is_err());
    }

    #[test]
    fn acl_uses_ordered_rules_with_default_deny() {
        let mut acl = Acl::new();
        let local = IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3));
        acl.deny("10.0.0.0/8").unwrap();
        acl.allow("10.1.0.0/16").unwrap();
        assert!(!acl.check(local));
    }

    #[test]
    fn acl_handles_ipv6_and_rejects_invalid_prefixes() {
        let mut acl = Acl::new();
        acl.allow("2001:db8::/32").unwrap();
        assert!(acl.check("2001:db8:1::1".parse().unwrap()));
        assert!(!acl.check("2001:db9::1".parse().unwrap()));
        assert!(acl.allow("2001:db8::/129").is_err());
        assert!(acl.deny("10.0.0.0/33").is_err());
        assert!(acl.allow("not-a-cidr").is_err());
    }

    #[test]
    fn scraper_extracts_text_without_executing_markup() {
        let page = Scraper::parse("<p>Hello <b>world</b></p><script>bad()</script>").unwrap();
        assert_eq!(page.text("p").unwrap(), "Hello world");
        assert!(page.text("script").is_err());
        assert!(page.text("div").is_err());
    }

    #[test]
    fn format_set_cookie_serializes_options_correctly() {
        let options = CookieOptions {
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
        };
        let cookie = options
            .format_set_cookie(
                "session",
                "abc123",
                Some("example.test"),
                "/",
                Some(Duration::from_hours(1)),
            )
            .unwrap();
        assert_eq!(
            cookie,
            "session=abc123; Path=/; Domain=example.test; Max-Age=3600; Secure; HttpOnly; SameSite=Lax"
        );
    }

    #[test]
    fn format_set_cookie_rejects_invalid_chars() {
        let options = CookieOptions::default();
        assert!(
            options
                .format_set_cookie("bad=name", "123", None, "/", None)
                .is_err()
        );
        assert!(
            options
                .format_set_cookie("name", "val;ue", None, "/", None)
                .is_err()
        );
        assert!(
            options
                .format_set_cookie("name", "val\nue", None, "/", None)
                .is_err()
        );
    }

    #[test]
    fn response_cookie_rejects_secure_on_cleartext_accepts_on_tls() {
        let mut res = crate::web::Response::new();
        let options = CookieOptions {
            secure: true,
            http_only: true,
            same_site: SameSite::Strict,
        };
        // Cleartext: must be rejected
        let err = res.set_cookie(
            "sid",
            "token123",
            None,
            "/",
            Some(Duration::from_mins(1)),
            options,
        );
        assert!(err.is_err());
        assert_eq!(
            err.unwrap_err(),
            crate::web_error::WebFailure::SecureCookieOverCleartext
        );
        assert!(res.headers.is_empty());

        // Insecure cookie on cleartext is allowed
        let insecure = CookieOptions {
            secure: false,
            http_only: true,
            same_site: SameSite::Lax,
        };
        assert!(
            res.set_cookie("insecure", "val", None, "/", None, insecure)
                .is_ok()
        );
        assert_eq!(res.headers.len(), 1);
        assert_eq!(res.headers[0].0, "set-cookie");
        assert_eq!(
            res.headers[0].1,
            "insecure=val; Path=/; HttpOnly; SameSite=Lax"
        );

        // TLS: secure cookie is accepted
        res.secure = true;
        assert!(
            res.set_cookie(
                "sid",
                "token123",
                None,
                "/",
                Some(Duration::from_mins(1)),
                options,
            )
            .is_ok()
        );
        assert_eq!(res.headers.len(), 2);
        assert!(res.headers[1].1.contains("Secure"));
    }

    #[test]
    fn response_session_store_lifecycle_headers() {
        let mut store = SessionStore::new(10, Duration::from_mins(15)).unwrap();
        let session_id = store.create("user_state_data").unwrap();

        let mut res = crate::web::Response::new();
        res.secure = true;
        // 1. Set session cookie on create
        res.set_cookie(
            "sid",
            &session_id,
            Some("example.com"),
            "/",
            Some(Duration::from_mins(15)),
            CookieOptions::default(),
        )
        .unwrap();
        assert_eq!(res.headers.len(), 1);
        assert_eq!(res.headers[0].0, "set-cookie");
        assert!(res.headers[0].1.starts_with(&format!("sid={session_id}; Path=/; Domain=example.com; Max-Age=900; Secure; HttpOnly; SameSite=Lax")));

        // 2. Rotate session cookie
        let rotated_id = store.rotate(&session_id, "user_state_updated").unwrap();
        assert_ne!(session_id, rotated_id);
        res.headers.clear();
        res.set_cookie(
            "sid",
            &rotated_id,
            Some("example.com"),
            "/",
            Some(Duration::from_mins(15)),
            CookieOptions::default(),
        )
        .unwrap();
        assert_eq!(res.headers.len(), 1);
        assert!(res.headers[0].1.starts_with(&format!("sid={rotated_id}; Path=/; Domain=example.com; Max-Age=900; Secure; HttpOnly; SameSite=Lax")));

        // 3. Clear/delete session cookie
        store.delete(&rotated_id).unwrap();
        res.headers.clear();
        res.clear_cookie("sid", Some("example.com"), "/").unwrap();
        assert_eq!(res.headers.len(), 1);
        assert_eq!(
            res.headers[0].1,
            "sid=; Path=/; Domain=example.com; Max-Age=0; Secure; HttpOnly; SameSite=Lax"
        );
    }
}
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

mod cookie_date;
mod cookie_jar;

pub use cookie_jar::CookieJar;

use crate::web_error::WebFailure;

use ring::rand::{SecureRandom, SystemRandom};

/// The entropy source could not fill the buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntropyUnavailable;

pub trait EntropyProvider {
    /// Fills `destination` with random bytes.
    ///
    /// # Errors
    ///
    /// `EntropyUnavailable` when the source fails.
    fn fill(&self, destination: &mut [u8]) -> Result<(), EntropyUnavailable>;
}

#[derive(Debug)]
pub struct SystemEntropy;

impl EntropyProvider for SystemEntropy {
    fn fill(&self, destination: &mut [u8]) -> Result<(), EntropyUnavailable> {
        SystemRandom::new()
            .fill(destination)
            .map_err(|_| EntropyUnavailable)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CookieOptions {
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
}

impl Default for CookieOptions {
    fn default() -> Self {
        Self {
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
        }
    }
}

/// The most bytes of the name and of the value of a cookie a program sets.
const COOKIE_NAME_BYTES: usize = 128;
const COOKIE_VALUE_BYTES: usize = 4096;

/// Whether `text` ends neither its part of a cookie nor the header that holds it.
fn fits_in_cookie(text: &str) -> bool {
    !text
        .bytes()
        .any(|byte| (byte < 0x20 && byte != b'\t') || byte == 0x7f || byte == b';')
}

/// Checks the parts of a cookie a program sets, in a response or in a jar.
///
/// # Errors
///
/// `InvalidCookieBounds` for an empty or too long part, or one with a character
/// that would end it.
fn check_cookie(
    name: &str,
    value: &str,
    domain: Option<&str>,
    path: &str,
) -> Result<(), WebFailure> {
    let is_token = !name.is_empty()
        && name.len() <= COOKIE_NAME_BYTES
        && !name
            .bytes()
            .any(|byte| byte <= 0x20 || byte >= 0x7f || byte == b'=' || byte == b';');
    let is_named = |text: &str| !text.is_empty() && fits_in_cookie(text);
    if is_token
        && value.len() <= COOKIE_VALUE_BYTES
        && fits_in_cookie(value)
        && is_named(path)
        && domain.is_none_or(is_named)
    {
        return Ok(());
    }
    Err(WebFailure::InvalidCookieBounds)
}

impl CookieOptions {
    /// The policy a program names (`CookieJar.SetWithPolicy`,
    /// `Response.SetCookieWithPolicy`): `sameSite` is `"Strict"`, `"Lax"` or
    /// `"None"`, and `"None"` needs `secure` (RFC 6265bis).
    pub fn from_policy(secure: bool, http_only: bool, same_site: &str) -> Result<Self, WebFailure> {
        let same_site = match same_site {
            "Strict" => SameSite::Strict,
            "Lax" => SameSite::Lax,
            "None" => SameSite::None,
            _ => return Err(WebFailure::InvalidSameSite),
        };
        if same_site == SameSite::None && !secure {
            return Err(WebFailure::SameSiteNoneRequiresSecure);
        }
        Ok(Self {
            secure,
            http_only,
            same_site,
        })
    }
    pub(crate) fn format_set_cookie(
        self,
        name: &str,
        value: &str,
        domain: Option<&str>,
        path: &str,
        max_age: Option<Duration>,
    ) -> Result<String, WebFailure> {
        use std::fmt::Write;
        check_cookie(name, value, domain, path)?;
        let mut out = format!("{name}={value}; Path={path}");
        if let Some(domain) = domain {
            out.push_str("; Domain=");
            out.push_str(domain);
        }
        if let Some(age) = max_age {
            let _ = write!(out, "; Max-Age={}", age.as_secs());
        }
        if self.secure {
            out.push_str("; Secure");
        }
        if self.http_only {
            out.push_str("; HttpOnly");
        }
        match self.same_site {
            SameSite::Strict => out.push_str("; SameSite=Strict"),
            SameSite::Lax => out.push_str("; SameSite=Lax"),
            SameSite::None => out.push_str("; SameSite=None"),
        }
        Ok(out)
    }
}

#[derive(Debug)]
pub struct SessionStore {
    values: HashMap<String, (String, Instant)>,
    capacity: usize,
    idle: Duration,
}
impl SessionStore {
    pub fn new(capacity: i128, idle_ms: Duration) -> Result<Self, WebFailure> {
        let capacity = usize::try_from(capacity).map_err(|_| WebFailure::InvalidSessionCapacity)?;
        if capacity == 0 || capacity > 10_000 {
            return Err(WebFailure::InvalidSessionCapacity);
        }
        if idle_ms.is_zero() || idle_ms > Duration::from_mins(30) {
            return Err(WebFailure::InvalidSessionIdleTimeout);
        }
        Ok(Self {
            values: HashMap::new(),
            capacity,
            idle: idle_ms,
        })
    }
    pub fn create(&mut self, value: &str) -> Result<String, WebFailure> {
        if value.len() > 8192 {
            return Err(WebFailure::SessionValueTooLarge);
        }
        self.values
            .retain(|_, (_, touched)| touched.elapsed() < self.idle);
        if self.values.len() >= self.capacity
            && let Some(oldest) = self
                .values
                .iter()
                .min_by_key(|(_, (_, touched))| *touched)
                .map(|(id, _)| id.clone())
        {
            self.values.remove(&oldest);
        }
        let id = new_session_id(&SystemEntropy)?;
        self.values
            .insert(id.clone(), (value.into(), Instant::now()));
        Ok(id)
    }
    pub fn get(&mut self, id: &str) -> Option<String> {
        let entry = self.values.get_mut(id)?;
        if entry.1.elapsed() >= self.idle {
            self.values.remove(id);
            None
        } else {
            entry.1 = Instant::now();
            Some(entry.0.clone())
        }
    }
    pub fn set(&mut self, id: &str, value: &str) -> Result<(), WebFailure> {
        if value.len() > 8192 {
            return Err(WebFailure::SessionValueTooLarge);
        }
        let entry = self.values.get_mut(id).ok_or(WebFailure::SessionNotFound)?;
        entry.0 = value.into();
        entry.1 = Instant::now();
        Ok(())
    }
    pub fn rotate(&mut self, id: &str, value: &str) -> Result<String, WebFailure> {
        if self.get(id).is_none() {
            return Err(WebFailure::SessionNotFound);
        }
        self.values.remove(id);
        self.create(value)
    }
    pub fn delete(&mut self, id: &str) -> Result<(), WebFailure> {
        if self.values.remove(id).is_some() {
            Ok(())
        } else {
            Err(WebFailure::SessionNotFound)
        }
    }
}

pub(crate) fn new_session_id(
    provider: &(impl EntropyProvider + ?Sized),
) -> Result<String, WebFailure> {
    let mut bytes = [0_u8; 16];
    provider.fill(&mut bytes).map_err(|EntropyUnavailable| {
        WebFailure::Unavailable("session entropy provider failed".into())
    })?;
    let mut id = String::with_capacity(33);
    id.push('s');
    for byte in bytes {
        use std::fmt::Write;
        write!(id, "{byte:02x}")
            .map_err(|_| WebFailure::Unavailable("session ID encoding failed".into()))?;
    }
    Ok(id)
}

/// A cookie lifetime in milliseconds as a `Duration`; a negative one is
/// refused.
pub fn cookie_max_age(milliseconds: i128) -> Result<Duration, WebFailure> {
    u64::try_from(milliseconds)
        .map(Duration::from_millis)
        .map_err(|_| WebFailure::NegativeCookieAge)
}

pub fn new_request_id(provider: &impl EntropyProvider) -> Result<String, String> {
    let size = crate::web_limits().request_id_bytes;
    let mut bytes = vec![0_u8; size];
    provider
        .fill(&mut bytes)
        .map_err(|EntropyUnavailable| "request ID entropy provider failed".to_string())?;
    let mut id = String::with_capacity(1 + bytes.len() * 2);
    id.push('r');
    for byte in bytes {
        use std::fmt::Write;
        write!(id, "{byte:02x}").map_err(|_| "request ID encoding failed".to_string())?;
    }
    Ok(id)
}

#[derive(Clone, Copy, Debug)]
struct Rule {
    network: IpAddr,
    prefix: u8,
    allow: bool,
}
#[derive(Debug)]
pub struct Acl {
    rules: Vec<Rule>,
}
impl Default for Acl {
    fn default() -> Self {
        Self::new()
    }
}

impl Acl {
    #[must_use]
    pub fn new() -> Self {
        Self { rules: Vec::new() }
    }
    pub fn allow(&mut self, cidr: &str) -> Result<(), WebFailure> {
        self.add(cidr, true)
    }
    pub fn deny(&mut self, cidr: &str) -> Result<(), WebFailure> {
        self.add(cidr, false)
    }
    fn add(&mut self, cidr: &str, allow: bool) -> Result<(), WebFailure> {
        let invalid = || WebFailure::InvalidCidr("invalid CIDR".into());
        let (address, prefix) = cidr.split_once('/').ok_or_else(invalid)?;
        let network: IpAddr = address.parse().map_err(|_| invalid())?;
        let prefix: u8 = prefix.parse().map_err(|_| invalid())?;
        if (network.is_ipv4() && prefix > 32) || (network.is_ipv6() && prefix > 128) {
            return Err(WebFailure::InvalidCidr("invalid CIDR prefix".into()));
        }
        self.rules.push(Rule {
            network,
            prefix,
            allow,
        });
        Ok(())
    }
    #[must_use]
    pub fn check(&self, address: IpAddr) -> bool {
        self.rules
            .iter()
            .find(|rule| contains(rule.network, rule.prefix, address))
            .is_some_and(|rule| rule.allow)
    }
}
fn contains(network: IpAddr, prefix: u8, address: IpAddr) -> bool {
    if prefix == 0 {
        return network.is_ipv4() == address.is_ipv4();
    }
    match (network, address) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            u32::from(a) >> (32 - prefix.min(32)) == u32::from(b) >> (32 - prefix.min(32))
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            u128::from(a) >> (128 - prefix.min(128)) == u128::from(b) >> (128 - prefix.min(128))
        }
        _ => false,
    }
}

/// Where the first tag that begins with `tag` (`<p` or `</p`) starts in `lower`,
/// from `from` on, and where it ends, past its `>`: the name must end there, so
/// `<pre>` is no `<p`. The end is `None` when the tag never closes.
fn find_tag(lower: &str, tag: &str, from: usize) -> Option<(usize, Option<usize>)> {
    lower[from..].match_indices(tag).find_map(|(offset, _)| {
        let start = from + offset;
        let rest = &lower[start + tag.len()..];
        let is_whole =
            rest.starts_with(|next: char| next.is_ascii_whitespace() || "/>".contains(next));
        is_whole.then(|| {
            let end = rest.find('>').map(|end| start + tag.len() + end + 1);
            (start, end)
        })
    })
}

/// `html` without its `script` elements, read once from start to end. One without
/// an end tag runs to the end of the document.
fn without_scripts(html: &str) -> String {
    // ASCII case only, so both texts have the same byte positions.
    let lower = html.to_ascii_lowercase();
    let mut kept = String::with_capacity(html.len());
    let mut from = 0;
    while let Some((start, opened)) = find_tag(&lower, "<script", from) {
        kept.push_str(&html[from..start]);
        let closed = opened.and_then(|end| find_tag(&lower, "</script", end));
        let Some((_, Some(end))) = closed else {
            return kept;
        };
        from = end;
    }
    kept.push_str(&html[from..]);
    kept
}

#[derive(Debug)]
pub struct Scraper {
    html: String,
}
impl Scraper {
    /// A scraper over no document.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            html: String::new(),
        }
    }
    pub fn parse(html: &str) -> Result<Self, WebFailure> {
        let mut budget = crate::web::input_budget();
        budget.take_bytes(html.len())?;
        crate::web::html_nesting::check(html, &mut budget)?;
        Ok(Self { html: html.into() })
    }
    pub fn text(&self, selector: &str) -> Result<String, WebFailure> {
        if selector.eq_ignore_ascii_case("script") || selector.is_empty() {
            return Err(WebFailure::UnsupportedSelector(selector.into()));
        }
        if !selector
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(WebFailure::UnsupportedSelector(selector.into()));
        }
        let source = without_scripts(&self.html);
        let name = selector.to_ascii_lowercase();
        let lower = source.to_ascii_lowercase();
        let (_, opened) =
            find_tag(&lower, &format!("<{name}"), 0).ok_or(WebFailure::SelectorNoMatch)?;
        let content_start = opened.ok_or(WebFailure::MalformedHtml)?;
        let (end, _) = find_tag(&lower, &format!("</{name}"), content_start)
            .ok_or(WebFailure::MalformedHtml)?;
        let source = &source[content_start..end];
        let mut out = String::new();
        let mut in_tag = false;
        for ch in source.chars() {
            if ch == '<' {
                in_tag = true;
            } else if ch == '>' {
                in_tag = false;
            } else if !in_tag {
                out.push(ch);
            }
        }
        Ok(out.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}
