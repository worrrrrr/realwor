//! Browser-style HTTP cookie storage for the Realwor web engine.
//!
//! [`CookieJar`] implements the cookie halves of RFC 6265 that matter for a
//! browsing session:
//!
//! * `Set-Cookie` parsing: `name=value` plus `Path`, `Domain`, `Expires`,
//!   `Max-Age`, `Secure` and `HttpOnly` attributes (unknown attributes are
//!   ignored, and so is `SameSite`, which has no meaning without a site/
//!   third-party model here).
//! * Matching for outgoing requests: host-only and domain cookies, path
//!   scoping with the RFC 6265 boundary rule, `Secure` cookies only over
//!   `https://`, and expiry (removed lazily on store and filtered on send).
//! * Ordering: longer paths first, then creation order, joined with `"; "`.
//!
//! `HttpOnly` is stored as a flag only. There is no `document.cookie` in the
//! JavaScript runtime yet, so the flag has no observable scripting effect to
//! enforce; the flag survives so a future `document.cookie` can hide those
//! cookies from scripts.
//!
//! Ports are deliberately not part of cookie identity (RFC 6265), so a cookie
//! set on `http://localhost:8080/` is sent to `http://localhost:9090/`.
//!
//! Unlike a browser, a `Secure` cookie is *accepted* from a plain-HTTP
//! response; it is simply never sent back over HTTP. See [`CookieJar`] docs.
//! (Browsers reject `Secure` cookies set by insecure origins, with exceptions
//! such as loopback.)
//!
//! Also unlike a browser, there is no public-suffix list: a `Domain` attribute
//! is accepted whenever it domain-matches the response host, so a server on
//! `app.example.com` could set `Domain=com`. This is acceptable for the
//! engine's current single-user, no-CORS model but should be revisited before
//! untrusted third-party content is supported.
//!
//! The jar is explicit state: nothing here is global, so tests and separate
//! [`crate::net::Client`] instances never share cookies unless they share a
//! jar handle ([`CookieJar::share`]).

use std::net::IpAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::url::Url;

/// Longest lifetime accepted from `Max-Age` (400 days). RFC 6265bis
/// recommends capping cookie lifetimes, and major browsers cap at 400 days.
const MAX_COOKIE_AGE_SECONDS: u64 = 400 * 24 * 60 * 60;

/// One stored cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Lower-cased domain (no leading dot).
    pub domain: String,
    /// `true` when the cookie had no `Domain` attribute and is therefore only
    /// sent to the exact host that set it.
    pub host_only: bool,
    pub path: String,
    /// Only send the cookie over `https://`.
    pub secure: bool,
    /// Storage flag only: the JavaScript runtime has no `document.cookie` yet.
    pub http_only: bool,
    /// Absolute expiry; `None` for a session cookie (kept until the jar or
    /// process goes away).
    pub expires: Option<SystemTime>,
    /// Monotonic store order, used to order cookies with equally long paths.
    pub creation: u64,
}

impl Cookie {
    fn is_expired(&self, now: SystemTime) -> bool {
        self.expires.is_some_and(|expiry| expiry <= now)
    }

    fn matches_request(&self, url: &Url, now: SystemTime) -> bool {
        if self.is_expired(now) {
            return false;
        }
        if self.secure && url.scheme != "https" {
            return false;
        }
        let host = url.host.to_ascii_lowercase();
        let host_matches = if self.host_only || is_ip_address(&host) {
            host == self.domain
        } else {
            host == self.domain || host.ends_with(&format!(".{}", self.domain))
        };
        if !host_matches {
            return false;
        }
        path_matches(&url.path, &self.path)
    }
}

/// A set of cookies, matched against request URLs.
///
/// A jar is plain state and holds no networking. [`crate::net::Client`] uses
/// one behind an `Arc<Mutex<CookieJar>>`; use [`CookieJar::share`] to hand the
/// same jar to several clients (or to share a [`crate::page::PageLoader`]'s jar
/// with a `fetch` client).
#[derive(Debug, Clone, Default)]
pub struct CookieJar {
    cookies: Vec<Cookie>,
    next_creation: u64,
}

impl CookieJar {
    /// Create an empty jar.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wrap this jar in a shared, cloneable, thread-safe handle. Clones of the
    /// handle see the same cookies; cloning the `CookieJar` itself makes a deep
    /// copy.
    pub fn share(self) -> std::sync::Arc<std::sync::Mutex<Self>> {
        std::sync::Arc::new(std::sync::Mutex::new(self))
    }

    /// All stored cookies, in store order, including any that have expired but
    /// have not yet been purged. Use [`CookieJar::cookies_at`] to filter by
    /// time, or [`CookieJar::purge_expired`].
    pub fn cookies(&self) -> &[Cookie] {
        &self.cookies
    }

    /// Stored cookies that are not expired at `now`.
    pub fn cookies_at(&self, now: SystemTime) -> Vec<&Cookie> {
        self.cookies
            .iter()
            .filter(|cookie| !cookie.is_expired(now))
            .collect()
    }

    /// Number of stored cookies (expired ones are removed on store and purge).
    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    /// Remove every stored cookie.
    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    /// Remove cookies whose expiry has passed at `now`.
    pub fn purge_expired(&mut self, now: SystemTime) -> usize {
        let before = self.cookies.len();
        self.cookies.retain(|cookie| !cookie.is_expired(now));
        before - self.cookies.len()
    }

    /// Store one `Set-Cookie` header value received in a response from `url`.
    ///
    /// Returns `true` when the header was a syntactically valid cookie that
    /// the jar accepted (stored, or accepted as a deletion of an existing
    /// cookie). Invalid headers and cookies whose `Domain` does not cover the
    /// response host are ignored and return `false`.
    pub fn store_set_cookie(&mut self, url: &Url, set_cookie: &str) -> bool {
        self.store_set_cookie_at(url, set_cookie, SystemTime::now())
    }

    /// [`CookieJar::store_set_cookie`] with an explicit clock, for tests and
    /// deterministic expiry handling.
    ///
    /// Attribute rules:
    /// * `Max-Age` takes precedence over `Expires`; a non-positive `Max-Age`
    ///   or an `Expires` date in the past deletes an existing matching cookie
    ///   (same name, domain and path) and stores nothing.
    /// * A missing `Path` defaults to the directory of the request path.
    /// * `Domain` must domain-match the request host; a cookie without it is
    ///   host-only. A leading dot is ignored.
    /// * `Secure` and `HttpOnly` are boolean flags.
    /// * `Secure` cookies are accepted from HTTP responses too; they are only
    ///   *sent* over HTTPS.
    pub fn store_set_cookie_at(&mut self, url: &Url, set_cookie: &str, now: SystemTime) -> bool {
        let mut attributes = set_cookie.split(';');
        let Some(pair) = attributes.next() else {
            return false;
        };
        let Some((name, value)) = pair.split_once('=') else {
            return false;
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() || !name.bytes().all(is_cookie_token_byte) {
            return false;
        }
        if value
            .bytes()
            .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        {
            return false;
        }

        let host = url.host.to_ascii_lowercase();
        let mut domain = host.clone();
        let mut host_only = true;
        let mut path = default_cookie_path(&url.path).to_string();
        let mut secure = false;
        let mut http_only = false;
        let mut expires: Option<SystemTime> = None;
        let mut max_age: Option<i64> = None;

        for attribute in attributes {
            let attribute = attribute.trim();
            if attribute.is_empty() {
                continue;
            }
            let (key, attribute_value) = match attribute.split_once('=') {
                Some((key, value)) => (key.trim(), value.trim()),
                None => (attribute, ""),
            };
            match key.to_ascii_lowercase().as_str() {
                "path" => {
                    if attribute_value.starts_with('/') {
                        path = attribute_value.to_string();
                    }
                }
                "domain" => {
                    let candidate = attribute_value.trim_start_matches('.').to_ascii_lowercase();
                    if candidate.is_empty() {
                        continue;
                    }
                    let matches = if is_ip_address(&host) {
                        candidate == host
                    } else {
                        host == candidate || host.ends_with(&format!(".{candidate}"))
                    };
                    if !matches {
                        // A cookie cannot be set for an unrelated domain.
                        return false;
                    }
                    domain = candidate;
                    host_only = false;
                }
                "max-age" => {
                    if let Ok(seconds) = attribute_value.parse::<i64>() {
                        max_age = Some(seconds);
                    }
                }
                "expires" => {
                    if let Some(date) = parse_cookie_date(attribute_value) {
                        expires = Some(date);
                    }
                }
                "secure" => secure = true,
                "httponly" => http_only = true,
                _ => {}
            }
        }

        // Max-Age wins over Expires regardless of attribute order.
        let expires = match max_age {
            Some(seconds) if seconds <= 0 => Some(now),
            Some(seconds) => now.checked_add(Duration::from_secs(
                seconds.min(MAX_COOKIE_AGE_SECONDS as i64) as u64,
            )),
            None => expires,
        };

        self.purge_expired(now);
        // A new cookie with the same name/domain/path replaces the old one
        // (including its creation order).
        self.cookies.retain(|cookie| {
            !(cookie.name == name && cookie.domain == domain && cookie.path == path)
        });
        if expires.is_some_and(|expiry| expiry <= now) {
            // Accepted and treated as a deletion.
            return true;
        }

        let creation = self.next_creation;
        self.next_creation += 1;
        self.cookies.push(Cookie {
            name: name.to_string(),
            value: value.to_string(),
            domain,
            host_only,
            path,
            secure,
            http_only,
            expires,
            creation,
        });
        true
    }

    /// Store every `Set-Cookie` header value in `headers` (for example the
    /// headers of an [`crate::net::HttpResponse`]) for a response from `url`.
    ///
    /// Header names are matched case-insensitively. Returns the number of
    /// headers the jar accepted.
    pub fn store_response_cookies(&mut self, url: &Url, headers: &[(String, String)]) -> usize {
        let now = SystemTime::now();
        let mut accepted = 0;
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("set-cookie") && self.store_set_cookie_at(url, value, now)
            {
                accepted += 1;
            }
        }
        accepted
    }

    /// Value for an outgoing `Cookie` request header for `url`, or `None` when
    /// no stored cookie matches. Cookies are ordered longest path first, then
    /// by creation order, and joined with `"; "`.
    pub fn cookie_header(&self, url: &Url) -> Option<String> {
        self.cookie_header_at(url, SystemTime::now())
    }

    /// [`CookieJar::cookie_header`] with an explicit clock for expiry checks.
    pub fn cookie_header_at(&self, url: &Url, now: SystemTime) -> Option<String> {
        let mut matching: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.matches_request(url, now))
            .collect();
        // Longest path first; ties broken by creation order. `sort_by` is
        // stable, so the creation order is also the store order.
        matching.sort_by(|left, right| right.path.len().cmp(&left.path.len()));
        if matching.is_empty() {
            return None;
        }
        Some(
            matching
                .iter()
                .map(|cookie| format!("{}={}", cookie.name, cookie.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

fn is_cookie_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn is_ip_address(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok()
}

/// Default cookie path for a request path (RFC 6265 section 5.1.4).
fn default_cookie_path(request_path: &str) -> &str {
    if request_path.is_empty() || !request_path.starts_with('/') {
        return "/";
    }
    match request_path.rfind('/') {
        None | Some(0) => "/",
        Some(index) => &request_path[..index],
    }
}

/// RFC 6265 path-match: equal, or cookie-path is a prefix ending at a `/`
/// boundary.
fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    let Some(rest) = request_path.strip_prefix(cookie_path) else {
        return false;
    };
    cookie_path.ends_with('/') || rest.starts_with('/')
}

/// Parse an HTTP-date used by cookie `Expires` attributes.
///
/// Supports the three formats required by RFC 6265: IMF-fixdate
/// (`Sun, 06 Nov 1994 08:49:37 GMT`), RFC 850
/// (`Sunday, 06-Nov-94 08:49:37 GMT`) and asctime
/// (`Sun Nov  6 08:49:37 1994`). Two-digit years map 0-69 to 2000-2069 and
/// 70-99 to 1970-1999. Returns `None` for anything else.
pub fn parse_cookie_date(input: &str) -> Option<SystemTime> {
    let cleaned = input.replace(',', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let (time_index, time) = tokens
        .iter()
        .enumerate()
        .find_map(|(index, token)| parse_time_of_day(token).map(|time| (index, time)))?;
    let (hour, minute, second) = time;

    // RFC 850 puts day-month-year in a single "06-Nov-94" token.
    for token in &tokens {
        let pieces: Vec<&str> = token.split('-').collect();
        if pieces.len() == 3 {
            if let (Some(day), Some(month), Some(year)) = (
                parse_day(pieces[0]),
                month_number(pieces[1]),
                parse_year(pieces[2]),
            ) {
                return civil_to_system_time(year, month, day, hour, minute, second);
            }
        }
    }

    // IMF-fixdate and asctime keep the month name as its own token. The day is
    // the numeric token adjacent to the month (before it for IMF-fixdate,
    // after it for asctime); the year is the next numeric token that is not
    // the time-of-day.
    let month_index = tokens
        .iter()
        .position(|token| month_number(token).is_some())?;
    let month = month_number(tokens[month_index])?;
    let (day, day_index) = if let Some(day) = month_index
        .checked_sub(1)
        .and_then(|index| parse_day(tokens[index]))
    {
        (day, month_index - 1)
    } else {
        let day = tokens
            .get(month_index + 1)
            .and_then(|token| parse_day(token))?;
        (day, month_index + 1)
    };
    let year = tokens
        .iter()
        .enumerate()
        .skip(day_index + 1)
        .filter(|(index, _)| *index != time_index)
        .find_map(|(_, token)| parse_year(token))?;

    civil_to_system_time(year, month, day, hour, minute, second)
}

fn parse_time_of_day(value: &str) -> Option<(u32, u32, u32)> {
    let mut parts = value.split(':');
    let hour = parts.next()?.parse::<u32>().ok()?;
    let minute = parts.next()?.parse::<u32>().ok()?;
    let second = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some((hour, minute, second))
}

fn parse_day(token: &str) -> Option<u32> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let day = token.parse::<u32>().ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn parse_year(token: &str) -> Option<u32> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value = token.parse::<u32>().ok()?;
    match token.len() {
        2 => Some(if value >= 70 {
            1900 + value
        } else {
            2000 + value
        }),
        4 if value >= 1601 => Some(value),
        _ => None,
    }
}

fn month_number(token: &str) -> Option<u32> {
    match token.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

/// Convert a UTC civil date/time to a [`SystemTime`]. Uses Howard Hinnant's
/// `days_from_civil` algorithm for dates before/after the Unix epoch.
fn civil_to_system_time(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<SystemTime> {
    if !(1..=12).contains(&month)
        || hour > 23
        || minute > 59
        || second > 60
        || !(1601..=9999).contains(&year)
    {
        return None;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > days_in_month {
        return None;
    }

    let year = year as i64;
    let month = month as i64;
    let day = day as i64;
    let adjusted_year = year - if month <= 2 { 1 } else { 0 };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days_since_epoch = era * 146_097 + day_of_era - 719_468;
    let seconds_since_epoch =
        days_since_epoch * 86_400 + hour as i64 * 3_600 + minute as i64 * 60 + second as i64;
    if seconds_since_epoch >= 0 {
        UNIX_EPOCH.checked_add(Duration::from_secs(seconds_since_epoch as u64))
    } else {
        UNIX_EPOCH.checked_sub(Duration::from_secs(seconds_since_epoch.unsigned_abs()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_SECS: u64 = 1_700_000_000; // 2023-11-14T22:13:20Z

    fn url(input: &str) -> Url {
        Url::parse(input).unwrap()
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn stores_basic_cookie_with_attributes_and_default_path() {
        let mut jar = CookieJar::new();
        let now = at(NOW_SECS);
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/a/b/page"),
            "session=abc; Path=/; HttpOnly; SameSite=Lax; Unknown=ignored",
            now
        ));
        assert!(jar.store_set_cookie_at(&url("http://example.com/a/b/page"), "scoped=1", now));

        assert_eq!(jar.len(), 2);
        let session = jar.cookies().iter().find(|c| c.name == "session").unwrap();
        assert_eq!(session.value, "abc");
        assert_eq!(session.domain, "example.com");
        assert_eq!(session.path, "/");
        assert!(session.host_only);
        assert!(session.http_only);
        assert!(!session.secure);
        assert_eq!(session.expires, None);

        let scoped = jar.cookies().iter().find(|c| c.name == "scoped").unwrap();
        assert_eq!(scoped.path, "/a/b");
        assert_eq!(scoped.value, "1");

        // Root path: only the root-scoped cookie matches.
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), now)
                .as_deref(),
            Some("session=abc")
        );
        // Longer path comes first.
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/a/b/other"), now)
                .as_deref(),
            Some("scoped=1; session=abc")
        );
        // Path boundary: /a/b must not match /a/bc.
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/a/bc"), now)
                .as_deref(),
            Some("session=abc")
        );
        // Different host: no match.
        assert_eq!(jar.cookie_header(&url("http://other.example/")), None);
        // Default path is the directory of the request path.
        assert_eq!(default_cookie_path("/a/b/c"), "/a/b");
        assert_eq!(default_cookie_path("/a"), "/");
        assert_eq!(default_cookie_path("/"), "/");
    }

    #[test]
    fn scopes_domain_cookies_to_subdomains_and_rejects_foreign_domains() {
        let mut jar = CookieJar::new();
        let now = at(NOW_SECS);
        let host = url("http://app.example.com/");
        assert!(jar.store_set_cookie_at(&host, "hostonly=1", now));
        assert!(jar.store_set_cookie_at(&host, "domainwide=1; Domain=.Example.COM", now));
        // Unrelated Domain is rejected and stores nothing.
        assert!(!jar.store_set_cookie_at(&host, "foreign=1; Domain=other.example", now));
        // Note: there is no public-suffix list, so a domain that merely
        // domain-matches the host (such as "com") is accepted; only unrelated
        // domains are rejected. This is documented as a limitation.
        assert!(jar.store_set_cookie_at(&host, "public=1; Domain=com", now));
        jar.store_set_cookie_at(&host, "public=1; Domain=com; Max-Age=0", now);

        let stored: Vec<&str> = jar.cookies().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(stored, vec!["hostonly", "domainwide"]);
        let domainwide = jar
            .cookies()
            .iter()
            .find(|c| c.name == "domainwide")
            .unwrap();
        assert!(!domainwide.host_only);
        assert_eq!(domainwide.domain, "example.com");

        // Exact host gets both, in creation order for equal path lengths.
        assert_eq!(
            jar.cookie_header_at(&host, now).as_deref(),
            Some("hostonly=1; domainwide=1")
        );
        // Subdomain gets only the Domain cookie.
        assert_eq!(
            jar.cookie_header_at(&url("http://sub.app.example.com/"), now)
                .as_deref(),
            Some("domainwide=1")
        );
        // The parent domain also gets it.
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), now)
                .as_deref(),
            Some("domainwide=1")
        );
        // A host that merely ends in the same letters is not a subdomain.
        assert_eq!(jar.cookie_header(&url("http://notexample.com/")), None);

        // IP hosts only accept exactly matching Domain attributes.
        assert!(!jar.store_set_cookie_at(
            &url("http://127.0.0.1:8080/"),
            "ip=1; Domain=example.com",
            now
        ));
        assert!(jar.store_set_cookie_at(
            &url("http://127.0.0.1:8080/"),
            "ip=1; Domain=127.0.0.1",
            now
        ));
        assert_eq!(
            jar.cookie_header_at(&url("http://127.0.0.1:9090/x"), now)
                .as_deref(),
            Some("ip=1")
        );
    }

    #[test]
    fn enforces_expiry_max_age_and_deletion() {
        let now = at(NOW_SECS);

        // Max-Age takes precedence over Expires, whatever the attribute order.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/"),
            "a=1; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            now
        ));
        assert_eq!(jar.cookies()[0].expires, Some(at(NOW_SECS + 60)));
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), at(NOW_SECS + 59))
                .as_deref(),
            Some("a=1")
        );
        // Expiry is exclusive: at exactly expiry time the cookie is gone.
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), at(NOW_SECS + 60)),
            None
        );

        // A non-positive Max-Age deletes an existing cookie and stores nothing.
        assert!(jar.store_set_cookie_at(&url("http://example.com/"), "a=1; Max-Age=0", now));
        assert!(jar.cookies().is_empty());
        assert!(jar
            .cookie_header_at(&url("http://example.com/"), now)
            .is_none());
        assert_eq!(jar.purge_expired(now), 0);

        // An Expires date in the past is rejected/expires immediately.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/"),
            "old=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT",
            now
        ));
        assert!(jar.is_empty());

        // A future Expires date is stored and later filtered out.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/"),
            "c=3; Expires=Tue, 14 Nov 2023 22:14:20 GMT",
            now
        ));
        assert_eq!(jar.cookies()[0].expires, Some(at(NOW_SECS + 60)));
        assert!(jar
            .cookie_header_at(&url("http://example.com/"), at(NOW_SECS + 59))
            .is_some());
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), at(NOW_SECS + 60)),
            None
        );
        assert!(jar.cookies_at(at(NOW_SECS + 60)).is_empty());
        assert_eq!(jar.purge_expired(at(NOW_SECS + 60)), 1);
        assert!(jar.is_empty());
    }

    #[test]
    fn secure_cookies_are_only_sent_over_https() {
        let mut jar = CookieJar::new();
        let now = at(NOW_SECS);
        assert!(jar.store_set_cookie_at(
            &url("https://example.com/"),
            "sid=secret; Secure; Path=/",
            now
        ));
        assert!(jar.store_set_cookie_at(&url("http://example.com/"), "plain=1; Path=/", now));
        assert_eq!(
            jar.cookie_header_at(&url("https://example.com/"), now)
                .as_deref(),
            Some("sid=secret; plain=1")
        );
        assert_eq!(
            jar.cookie_header_at(&url("http://example.com/"), now)
                .as_deref(),
            Some("plain=1")
        );
        let sid = jar.cookies().iter().find(|c| c.name == "sid").unwrap();
        assert!(sid.secure);
        // A Secure cookie is accepted from a plain-HTTP response too; the flag,
        // not the source scheme, decides whether it is ever sent.
        assert!(jar.store_set_cookie_at(&url("http://example.com/"), "x=1; Secure", now));
        assert!(jar.cookies().iter().any(|c| c.name == "x" && c.secure));
        assert!(!jar
            .cookie_header_at(&url("http://example.com/"), now)
            .unwrap()
            .contains("x=1"));
    }

    #[test]
    fn shared_jar_handle_is_observed_by_clones() {
        let shared = CookieJar::new().share();
        let clone = shared.clone();
        shared.lock().unwrap().store_set_cookie_at(
            &url("http://example.com/"),
            "shared=1",
            at(NOW_SECS),
        );
        assert_eq!(
            clone
                .lock()
                .unwrap()
                .cookie_header_at(&url("http://example.com/"), at(NOW_SECS))
                .as_deref(),
            Some("shared=1")
        );
    }

    #[test]
    fn parses_cookie_expiry_dates_in_all_three_http_date_formats() {
        // RFC 2616 / RFC 6265 example dates.
        assert_eq!(
            parse_cookie_date("Thu, 01 Jan 1970 00:00:00 GMT"),
            Some(at(0))
        );
        assert_eq!(
            parse_cookie_date("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(at(1_445_412_480))
        );
        assert_eq!(
            parse_cookie_date("Sunday, 06-Nov-94 08:49:37 GMT"),
            Some(at(784_111_777))
        );
        assert_eq!(
            parse_cookie_date("Sun Nov  6 08:49:37 1994"),
            Some(at(784_111_777))
        );
        // Two-digit year mapping: 70-99 => 1900s, 0-69 => 2000s.
        assert_eq!(
            parse_cookie_date("Tue, 14 Nov 23 22:13:20 GMT"),
            Some(at(NOW_SECS))
        );
        assert_eq!(
            parse_cookie_date("Thu, 01 Jan 70 00:00:00 GMT"),
            Some(at(0))
        );
        // Leap day is accepted in leap years only.
        assert!(parse_cookie_date("Wed, 29 Feb 2024 00:00:00 GMT").is_some());
        assert!(parse_cookie_date("Thu, 29 Feb 2023 00:00:00 GMT").is_none());
        // Invalid input is rejected rather than defaulting to the epoch.
        assert_eq!(parse_cookie_date("not a date"), None);
        assert_eq!(parse_cookie_date("Thu, 32 Jan 2020 00:00:00 GMT"), None);
        assert_eq!(parse_cookie_date("Thu, 01 Foo 2020 00:00:00 GMT"), None);
        assert_eq!(parse_cookie_date(""), None);

        // The dates are actually used as cookie expiry values.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/"),
            "rfc850=1; Expires=Sunday, 06-Nov-94 08:49:37 GMT",
            at(0)
        ));
        assert_eq!(jar.cookies()[0].expires, Some(at(784_111_777)));
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &url("http://example.com/"),
            "garbage=1; Expires=whenever",
            at(NOW_SECS)
        ));
        assert_eq!(jar.cookies()[0].expires, None);
    }

    #[test]
    fn ignores_malformed_set_cookie_headers() {
        let mut jar = CookieJar::new();
        let now = at(NOW_SECS);
        let target = url("http://example.com/");
        for header in [
            "",
            "noequals",
            "=value",
            "bad name=1",
            "; Path=/",
            "token=1\r\nEvil: x",
            "token=1; Path=/; Secure; Domain=",
        ] {
            let accepted = jar.store_set_cookie_at(&target, header, now);
            if header == "token=1; Path=/; Secure; Domain=" {
                // An empty Domain attribute is ignored; the cookie is otherwise valid.
                assert!(accepted, "{header:?}");
            } else {
                assert!(!accepted, "{header:?} should be rejected");
            }
        }
        let names: Vec<&str> = jar.cookies().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["token"]);

        // Attribute names are case-insensitive.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(
            &target,
            "mixed=1; pAtH=/x; sEcUrE; hTtPoNlY; mAx-AgE=10",
            now
        ));
        assert!(jar.cookies()[0].secure);
        assert!(jar.cookies()[0].http_only);
        assert_eq!(jar.cookies()[0].path, "/x");

        // Same name/domain/path replaces the value and moves to the end.
        let mut jar = CookieJar::new();
        assert!(jar.store_set_cookie_at(&target, "a=1", now));
        assert!(jar.store_set_cookie_at(&target, "b=2", now));
        assert!(jar.store_set_cookie_at(&target, "a=3", now));
        assert_eq!(jar.len(), 2);
        assert_eq!(
            jar.cookie_header_at(&target, now).as_deref(),
            Some("b=2; a=3")
        );
    }

    #[test]
    fn stores_cookies_from_response_headers_case_insensitively() {
        let mut jar = CookieJar::new();
        let headers = vec![
            ("Set-Cookie".to_string(), "one=1; Path=/".to_string()),
            ("set-cookie".to_string(), "two=2; Path=/".to_string()),
            ("Content-Type".to_string(), "text/plain".to_string()),
            ("SET-COOKIE".to_string(), "bad".to_string()),
        ];
        assert_eq!(
            jar.store_response_cookies(&url("http://example.com/"), &headers),
            2
        );
        assert_eq!(
            jar.cookie_header(&url("http://example.com/")).as_deref(),
            Some("one=1; two=2")
        );
        jar.clear();
        assert!(jar.is_empty());
    }
}
