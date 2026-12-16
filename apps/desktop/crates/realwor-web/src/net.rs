//! HTTP/1.1 networking foundation for the Realwor web engine.
//!
//! * `http://` runs over plain `std::net::TcpStream`.
//! * `https://` runs over a pure-Rust TLS stack: `rustls` 0.23 with the `ring`
//!   crypto provider. Server certificates are validated against the Mozilla
//!   root program bundled by `webpki-roots`, or against a caller-supplied
//!   [`TrustStore`] (private CAs, tests). No OpenSSL, `native-tls` or system
//!   certificate store is used.
//!
//! Both transports share the same HTTP/1.1 request writer and response parser,
//! which handles Content-Length, chunked transfer encoding and connection-close
//! bodies. HTTPS negotiates HTTP/1.1 only (no ALPN / HTTP/2).
//!
//! Timeouts are applied per network operation: one budget for TCP connect, and
//! the same duration for TLS handshake, request write and each response read.
//! A peer that trickles bytes forever is not cut off by a whole-request
//! deadline.
//!
//! Two layers sit on top of this transport:
//!
//! * The low-level functions ([`http_get`], [`fetch_url`], [`send`],
//!   [`send_with_trust`], ...) send exactly one request and return the
//!   response as it came off the wire: no redirects, no cookies and no
//!   content decoding. They are kept for API compatibility and for callers
//!   that want the raw HTTP exchange.
//! * [`Client`] is the browser-style HTTP client used by the page loader and
//!   JavaScript `fetch`: it follows redirects (301/302/303/307/308, bounded by
//!   [`DEFAULT_MAX_REDIRECTS`]), resolves relative `Location` headers, applies
//!   the method/body rewrite rules, keeps a [`CookieJar`] across requests,
//!   sends `Accept-Encoding: gzip, deflate` and decodes `Content-Encoding:
//!   gzip` / `deflate` response bodies. The final URL is reported as
//!   [`ClientResponse::final_url`].
//!
//! Not implemented here: HTTP/2, chunked trailers, CORS, `Set-Cookie` from
//! scripts, brotli/zstd content encodings, and a proxy.

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use rustls::client::ClientConnection;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore, StreamOwned};

pub use crate::cookies::CookieJar;
use crate::url::{Url, UrlError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    pub message: String,
}

impl HttpError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HTTP error: {}", self.message)
    }
}

impl std::error::Error for HttpError {}

impl From<UrlError> for HttpError {
    fn from(error: UrlError) -> Self {
        Self::new(error.to_string())
    }
}

impl From<std::io::Error> for HttpError {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// Trust anchors used to authenticate HTTPS servers.
#[derive(Clone, Default)]
pub enum TrustStore {
    /// The Mozilla root program bundled into the binary by `webpki-roots`.
    #[default]
    WebpkiRoots,
    /// Caller-provided trust anchors (a private CA, or a test CA).
    ///
    /// A custom store must contain at least one certificate; an empty store is
    /// rejected as a configuration error instead of silently trusting nothing.
    Custom(Arc<RootCertStore>),
}

impl fmt::Debug for TrustStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WebpkiRoots => f.write_str("TrustStore::WebpkiRoots"),
            Self::Custom(roots) => f
                .debug_tuple("TrustStore::Custom")
                .field(&format_args!("{} roots", roots.len()))
                .finish(),
        }
    }
}

impl TrustStore {
    /// Build a custom trust store from DER-encoded CA certificates.
    ///
    /// Every certificate must be a parsable X.509 certificate; an empty list or
    /// an invalid certificate is reported as an [`HttpError`].
    pub fn from_der<I, B>(certificates: I) -> Result<Self, HttpError>
    where
        I: IntoIterator<Item = B>,
        B: AsRef<[u8]>,
    {
        let mut roots = RootCertStore::empty();
        for certificate in certificates {
            let der = CertificateDer::from(certificate.as_ref().to_vec());
            roots.add(der).map_err(|error| {
                HttpError::new(format!(
                    "invalid trust anchor certificate: {error} (expected DER-encoded X.509)"
                ))
            })?;
        }
        if roots.is_empty() {
            return Err(HttpError::new(
                "custom trust store is empty: at least one CA certificate is required",
            ));
        }
        Ok(Self::Custom(Arc::new(roots)))
    }
}

/// Build a rustls client configuration with the `ring` provider and the roots
/// selected by `trust`.
///
/// The configuration offers no ALPN protocols, so an HTTPS server speaks
/// HTTP/1.1 (the only protocol this module implements).
fn tls_client_config(trust: &TrustStore) -> Result<Arc<ClientConfig>, HttpError> {
    let roots = match trust {
        TrustStore::WebpkiRoots => RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        },
        TrustStore::Custom(roots) => {
            if roots.is_empty() {
                return Err(HttpError::new(
                    "TLS configuration error: custom trust store is empty",
                ));
            }
            (**roots).clone()
        }
    };
    if roots.is_empty() {
        return Err(HttpError::new(
            "TLS configuration error: no trust anchors are available",
        ));
    }

    let provider = ring_provider();
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| HttpError::new(format!("TLS configuration error: {error}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    // Send SNI for DNS names (rustls never sends an IP literal in SNI).
    config.enable_sni = true;
    Ok(Arc::new(config))
}

/// The rustls `ring` crypto provider.
///
/// Upstream deprecates `ring::default_provider` in favour of the `aws-lc-rs`
/// provider, which adds post-quantum key exchange but pulls in a C/CMake
/// build. This crate deliberately stays on `ring`.
#[allow(deprecated)]
pub(crate) fn ring_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// An HTTP/1.x request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl HttpRequest {
    pub fn get(url: &str) -> Result<Self, HttpError> {
        Ok(Self {
            method: "GET".to_string(),
            url: Url::parse(url)?,
            headers: Vec::new(),
            body: None,
        })
    }
}

/// A parsed HTTP/1.x response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Perform a synchronous GET, dispatching on the URL scheme (`http` or
/// `https`). HTTPS uses the bundled Mozilla roots.
pub fn http_get(url: &str, timeout: Duration) -> Result<HttpResponse, HttpError> {
    fetch_url(url, timeout)
}

/// Fetch an `http://` or `https://` URL using the bundled Mozilla roots.
///
/// This is the HTTPS-capable successor of [`http_get`], which is kept as an
/// alias for API compatibility. Other schemes are rejected with a clear error.
pub fn fetch_url(url: &str, timeout: Duration) -> Result<HttpResponse, HttpError> {
    let request = HttpRequest::get(url)?;
    send(&request, timeout)
}

/// Fetch an `http://` or `https://` URL with a caller-supplied trust store.
///
/// Plain HTTP requests ignore `trust`; HTTPS requests validate the server
/// certificate chain and hostname against it.
pub fn fetch_url_with_trust(
    url: &str,
    timeout: Duration,
    trust: &TrustStore,
) -> Result<HttpResponse, HttpError> {
    let request = HttpRequest::get(url)?;
    send_with_trust(&request, timeout, trust)
}

/// Fetch an `http://` or `https://` URL with a caller-supplied trust store,
/// aborting once the raw response (headers + body) exceeds `max_response_bytes`.
///
/// The limit is enforced while reading the socket, so a server cannot make
/// the client buffer more than the limit plus one read chunk. This is used by
/// the page loader to bound image downloads; other resources keep the
/// unlimited [`fetch_url_with_trust`] behavior.
pub fn fetch_url_with_trust_limited(
    url: &str,
    timeout: Duration,
    trust: &TrustStore,
    max_response_bytes: usize,
) -> Result<HttpResponse, HttpError> {
    let request = HttpRequest::get(url)?;
    send_with_trust_limited(&request, timeout, trust, Some(max_response_bytes))
}

/// Send an HTTP request over `http` or `https` using the bundled Mozilla roots.
pub fn send(request: &HttpRequest, timeout: Duration) -> Result<HttpResponse, HttpError> {
    send_with_trust(request, timeout, &TrustStore::default())
}

/// Send an HTTP request over `http` or `https` with a caller-supplied trust store.
///
/// Returns an error for unsupported URL schemes (`file`, `data`, ...), because
/// [`Url`] only represents HTTP(S) URLs.
pub fn send_with_trust(
    request: &HttpRequest,
    timeout: Duration,
    trust: &TrustStore,
) -> Result<HttpResponse, HttpError> {
    send_with_trust_limited(request, timeout, trust, None)
}

fn send_with_trust_limited(
    request: &HttpRequest,
    timeout: Duration,
    trust: &TrustStore,
    max_response_bytes: Option<usize>,
) -> Result<HttpResponse, HttpError> {
    if timeout.is_zero() {
        return Err(HttpError::new(
            "invalid timeout: the timeout must be greater than zero",
        ));
    }
    let wire = encode_request(request);
    match request.url.scheme.as_str() {
        "http" => send_http(request, &wire, timeout, max_response_bytes),
        "https" => send_https(request, &wire, timeout, trust, max_response_bytes),
        other => Err(HttpError::new(format!(
            "unsupported URL scheme '{other}': only http and https are supported"
        ))),
    }
}

/// Maximum number of redirects a [`Client`] follows by default.
pub const DEFAULT_MAX_REDIRECTS: usize = 10;

/// Result of a browser-style request through [`Client`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientResponse {
    /// The final, non-redirect response.
    ///
    /// `response.body` is the *decoded* body: any `Content-Encoding` (gzip /
    /// deflate) has already been undone, so callers must not decode it again.
    /// The headers are left exactly as the server sent them, which means a
    /// `Content-Length` header describes the transferred (possibly compressed)
    /// length, not `response.body.len()`. `Content-Encoding` is kept for
    /// observability.
    pub response: HttpResponse,
    /// URL the final response came from, after following redirects. Redirect
    /// targets have no fragment. Without redirects this is the request URL.
    pub final_url: Url,
    /// How many redirects were followed to reach `final_url`.
    pub redirects: usize,
}

impl ClientResponse {
    /// Lossy UTF-8 text of the decoded final body (see [`HttpResponse::text`]).
    pub fn text(&self) -> String {
        self.response.text()
    }
}

/// Browser-style HTTP/1.1 client: redirects, cookies and content decoding.
///
/// A `Client` is cheap to clone and shares its cookie jar with every clone;
/// create a fresh `Client` (or an explicit [`CookieJar`]) for isolated
/// sessions. Nothing in this module is global state.
///
/// # Redirects
///
/// `301`, `302`, `303`, `307` and `308` responses with a `Location` header are
/// followed, up to [`Client::max_redirects`] hops (default
/// [`DEFAULT_MAX_REDIRECTS`]). `Location` is resolved against the current URL
/// (relative references, absolute paths, `//authority` and absolute
/// `http(s)://` URLs). Only `http` and `https` targets are followed; other
/// schemes and unparsable locations are errors.
///
/// Method/body rules match browser fetch:
/// * `303` rewrites any method other than `GET`/`HEAD` to `GET` and drops the
///   body; `HEAD` stays `HEAD`.
/// * `301`/`302` rewrite `POST` to `GET` and drop the body; other methods keep
///   their method and body.
/// * `307`/`308` keep the method and body unchanged.
///
/// When the body is dropped, `Content-Length`, `Content-Type`,
/// `Transfer-Encoding` and `Content-Encoding` request headers are dropped
/// with it. On a cross-origin redirect, `Authorization`, `Proxy-Authorization`
/// and any caller-supplied `Cookie` header are not forwarded; jar cookies are
/// recomputed for the new URL. A redirect loop (a previously visited URL is
/// reached again) is reported as a "redirect loop" error, and exceeding the
/// hop limit is reported as a "too many redirects" error.
///
/// A 3xx response without `Location` is returned as the final response.
///
/// # Cookies
///
/// Every `Set-Cookie` header (including those on redirect responses) is stored
/// in the client's [`CookieJar`]. A matching `Cookie` header is generated for
/// each request, combined with any caller-supplied `Cookie` header. The jar
/// is shared by clones, so several requests through the same client behave
/// like one browsing session.
///
/// # Content-Encoding
///
/// Unless the caller already set `Accept-Encoding`, requests advertise
/// `Accept-Encoding: gzip, deflate`. After redirect handling, a final body is
/// decoded exactly once when its `Content-Encoding` says `gzip` (also
/// `x-gzip`) or `deflate` (zlib-wrapped, or raw DEFLATE as sent by some
/// servers); `identity` is a no-op. Unknown encodings (for example `br`) and
/// malformed compressed bodies produce a clear [`HttpError`]. A body is never
/// decoded without a matching `Content-Encoding` header. `Content-Length` is
/// enforced by the transport on the transferred bytes; it is not rewritten
/// after decoding.
///
/// # Limits
///
/// Per-operation timeouts are used exactly like the low-level functions.
/// `max_response_bytes`, when set with [`Client::with_response_limit`], bounds
/// the *wire* response (headers + encoded body) of each hop, checked while
/// reading the socket, like [`fetch_url_with_trust_limited`]. Decoded bodies
/// are not separately size-capped here; image decoding has its own pixel and
/// decoded-byte guards.
#[derive(Debug, Clone)]
pub struct Client {
    trust: TrustStore,
    timeout: Duration,
    cookies: Arc<Mutex<CookieJar>>,
    max_redirects: usize,
    max_response_bytes: Option<usize>,
}

impl Default for Client {
    /// A client that trusts the bundled Mozilla roots, uses a 15 second
    /// per-operation timeout, keeps its own empty cookie jar and follows up to
    /// [`DEFAULT_MAX_REDIRECTS`] redirects.
    fn default() -> Self {
        Self::new(TrustStore::default(), Duration::from_secs(15))
    }
}

impl Client {
    /// Create a client with a fresh, empty cookie jar.
    pub fn new(trust: TrustStore, timeout: Duration) -> Self {
        Self {
            trust,
            timeout,
            cookies: Arc::new(Mutex::new(CookieJar::new())),
            max_redirects: DEFAULT_MAX_REDIRECTS,
            max_response_bytes: None,
        }
    }

    /// Use a caller-supplied cookie jar. Sharing the same
    /// `Arc<Mutex<CookieJar>>` between clients shares their cookies;
    /// [`CookieJar::share`] is a convenient way to create one.
    pub fn with_cookie_jar(mut self, jar: Arc<Mutex<CookieJar>>) -> Self {
        self.cookies = jar;
        self
    }

    /// Set the redirect hop limit (0 disables following redirects; a redirect
    /// then fails with "too many redirects").
    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    /// Bound the wire response (headers + encoded body) of each hop to
    /// `max_response_bytes` bytes. See [`fetch_url_with_trust_limited`].
    pub fn with_response_limit(mut self, max_response_bytes: usize) -> Self {
        self.max_response_bytes = Some(max_response_bytes);
        self
    }

    pub fn trust(&self) -> &TrustStore {
        &self.trust
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn max_redirects(&self) -> usize {
        self.max_redirects
    }

    pub fn max_response_bytes(&self) -> Option<usize> {
        self.max_response_bytes
    }

    /// The shared cookie jar, as a cloneable handle to the same state.
    pub fn cookie_jar(&self) -> Arc<Mutex<CookieJar>> {
        self.cookies.clone()
    }

    /// Replace the trust store used for HTTPS requests from now on.
    pub fn set_trust(&mut self, trust: TrustStore) {
        self.trust = trust;
    }

    /// Replace the default per-operation timeout from now on.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// GET `url` using the client's timeout, following redirects and applying
    /// cookies/decoding.
    pub fn get(&self, url: &str) -> Result<ClientResponse, HttpError> {
        let request = HttpRequest::get(url)?;
        self.send_with_timeout(&request, self.timeout)
    }

    /// Send `request` using the client's default timeout.
    pub fn send(&self, request: &HttpRequest) -> Result<ClientResponse, HttpError> {
        self.send_with_timeout(request, self.timeout)
    }

    /// Send `request` with an explicit per-operation timeout, following
    /// redirects and applying cookies/decoding. The JavaScript `fetch`
    /// `timeout` option goes through this method.
    pub fn send_with_timeout(
        &self,
        request: &HttpRequest,
        timeout: Duration,
    ) -> Result<ClientResponse, HttpError> {
        if timeout.is_zero() {
            return Err(HttpError::new(
                "invalid timeout: the timeout must be greater than zero",
            ));
        }

        let original_url = request.url.clone();
        let mut method = request.method.clone();
        let mut url = request.url.clone();
        let mut body = request.body.clone();
        // Headers that survive redirects (except for the per-hop Cookie /
        // Accept-Encoding headers added below and the security filters).
        let mut carried_headers: Vec<(String, String)> = request.headers.clone();
        let add_default_accept_encoding = !request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("accept-encoding"));
        let mut visited: Vec<String> = vec![url_key(&url)];
        let mut redirects = 0usize;

        loop {
            let origin = origin_key(&url);
            // Assemble this hop's headers: carried headers minus Cookie (which
            // is regenerated below), plus the default Accept-Encoding, plus a
            // single Cookie header combining caller-provided values and jar
            // cookies.
            let mut headers: Vec<(String, String)> = carried_headers
                .iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case("cookie"))
                .cloned()
                .collect();
            if add_default_accept_encoding {
                headers.push(("Accept-Encoding".to_string(), "gzip, deflate".to_string()));
            }
            let mut cookie_values: Vec<String> = carried_headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("cookie"))
                .map(|(_, value)| value.clone())
                .collect();
            let jar_cookies = {
                let jar = self
                    .cookies
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                jar.cookie_header(&url)
            };
            if let Some(jar_cookies) = jar_cookies {
                cookie_values.push(jar_cookies);
            }
            if !cookie_values.is_empty() {
                headers.push(("Cookie".to_string(), cookie_values.join("; ")));
            }

            let hop_request = HttpRequest {
                method: method.clone(),
                url: url.clone(),
                headers,
                body: body.clone(),
            };
            let mut response = send_with_trust_limited(
                &hop_request,
                timeout,
                &self.trust,
                self.max_response_bytes,
            )?;

            // Store cookies from every hop (including redirect responses)
            // before deciding whether to follow it.
            {
                let mut jar = self
                    .cookies
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                for (name, value) in &response.headers {
                    if name.eq_ignore_ascii_case("set-cookie") {
                        jar.store_set_cookie(&url, value);
                    }
                }
            }

            let location = if is_redirect_status(response.status) {
                response
                    .header("location")
                    .map(|location| location.trim().to_string())
            } else {
                None
            };
            let Some(location) = location else {
                // Final response: decode its body exactly once if needed.
                decode_response_body(&mut response, &url)?;
                return Ok(ClientResponse {
                    response,
                    final_url: url,
                    redirects,
                });
            };

            let target = resolve_redirect_url(&url, &location)?;
            if visited.iter().any(|seen| seen == &url_key(&target)) {
                return Err(HttpError::new(format!(
                    "redirect loop detected while fetching '{}': '{}' was already visited",
                    original_url.as_string(),
                    target.as_string()
                )));
            }
            if redirects >= self.max_redirects {
                return Err(HttpError::new(format!(
                    "too many redirects (limit {}) while fetching '{}'",
                    self.max_redirects,
                    original_url.as_string()
                )));
            }

            let target_origin = origin_key(&target);
            let mut drop_body_headers = false;
            match response.status {
                303 => {
                    if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("HEAD") {
                        method = "GET".to_string();
                        body = None;
                        drop_body_headers = true;
                    }
                }
                301 | 302 => {
                    if method.eq_ignore_ascii_case("POST") {
                        method = "GET".to_string();
                        body = None;
                        drop_body_headers = true;
                    }
                }
                // 307 and 308 preserve the method and body.
                _ => {}
            }
            if drop_body_headers {
                carried_headers.retain(|(name, _)| !is_body_header(name));
            }
            if target_origin != origin {
                carried_headers.retain(|(name, _)| !is_sensitive_header(name));
            }

            redirects += 1;
            visited.push(url_key(&target));
            url = target;
        }
    }
}

fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn is_body_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("content-length")
        || name.eq_ignore_ascii_case("content-type")
        || name.eq_ignore_ascii_case("transfer-encoding")
        || name.eq_ignore_ascii_case("content-encoding")
}

fn is_sensitive_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("host")
}

/// Loop-detection key: URL without fragment, with scheme and host lowercased.
fn url_key(url: &Url) -> String {
    let mut key = url.clone();
    key.scheme = key.scheme.to_ascii_lowercase();
    key.host = key.host.to_ascii_lowercase();
    key.fragment = None;
    key.as_string()
}

/// Origin key used to decide whether a redirect is cross-origin.
fn origin_key(url: &Url) -> String {
    format!(
        "{}://{}:{}",
        url.scheme.to_ascii_lowercase(),
        url.host.to_ascii_lowercase(),
        url.port_or_default()
    )
}

/// Resolve a redirect `Location` against the URL that returned it.
///
/// Absolute references must be `http`/`https`; relative references (including
/// `//authority/path`) are joined to `base` with [`Url::join`].
fn resolve_redirect_url(base: &Url, location: &str) -> Result<Url, HttpError> {
    if let Some(scheme) = referenced_scheme(location) {
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(HttpError::new(format!(
                "redirect from '{}' to '{}' uses unsupported URL scheme '{}': only http and https are followed",
                base.as_string(),
                location,
                scheme
            )));
        }
        return Url::parse(location).map_err(|error| {
            HttpError::new(format!(
                "invalid redirect Location '{}' from '{}': {error}",
                location,
                base.as_string()
            ))
        });
    }
    if location.is_empty() {
        let mut same = base.clone();
        same.fragment = None;
        return Ok(same);
    }
    base.join(location).map_err(|error| {
        HttpError::new(format!(
            "invalid redirect Location '{}' from '{}': {error}",
            location,
            base.as_string()
        ))
    })
}

/// Scheme of a URL reference when it begins with `scheme:`, following the
/// RFC 3986 scheme grammar. Returns `None` for relative references and for
/// strings like `//host:port/path` where the colon is part of the authority.
fn referenced_scheme(reference: &str) -> Option<&str> {
    let colon = reference.find(':')?;
    let scheme = &reference[..colon];
    if scheme.is_empty() || scheme.chars().any(|ch| matches!(ch, '/' | '?' | '#')) {
        return None;
    }
    let mut characters = scheme.chars();
    let first = characters.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !characters.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return None;
    }
    Some(scheme)
}

/// Undo `Content-Encoding` layers on a response body.
///
/// `content_encoding` is the header value: a comma-separated list of encodings
/// in the order they were applied. Decoding happens in reverse order.
/// `identity` and empty entries are no-ops. Supported: `gzip` (and `x-gzip`)
/// and `deflate` (zlib-wrapped, or raw DEFLATE as a fallback). Anything else,
/// and malformed compressed data, is an [`HttpError`].
pub fn decode_content_encoding(body: &[u8], content_encoding: &str) -> Result<Vec<u8>, HttpError> {
    let encodings: Vec<&str> = content_encoding
        .split(',')
        .map(str::trim)
        .filter(|encoding| !encoding.is_empty())
        .collect();
    let mut decoded = body.to_vec();
    for encoding in encodings.iter().rev() {
        decoded = decode_single_content_encoding(&decoded, encoding)?;
    }
    Ok(decoded)
}

fn decode_single_content_encoding(body: &[u8], encoding: &str) -> Result<Vec<u8>, HttpError> {
    let encoding = encoding.to_ascii_lowercase();
    match encoding.as_str() {
        "" | "identity" => Ok(body.to_vec()),
        "gzip" | "x-gzip" => {
            let mut decoder = MultiGzDecoder::new(body);
            let mut decoded = Vec::new();
            decoder
                .read_to_end(&mut decoded)
                .map_err(|error| HttpError::new(format!("invalid gzip body: {error}")))?;
            Ok(decoded)
        }
        "deflate" => {
            // RFC 7230 says "deflate" is zlib-wrapped, but some servers send a
            // raw DEFLATE stream; accept both, reporting the zlib error if
            // neither decodes.
            let mut decoder = ZlibDecoder::new(body);
            let mut decoded = Vec::new();
            match decoder.read_to_end(&mut decoded) {
                Ok(_) => Ok(decoded),
                Err(zlib_error) => {
                    let mut decoder = DeflateDecoder::new(body);
                    let mut raw_decoded = Vec::new();
                    match decoder.read_to_end(&mut raw_decoded) {
                        Ok(_) => Ok(raw_decoded),
                        Err(_) => Err(HttpError::new(format!(
                            "invalid deflate body (neither a zlib-wrapped nor a raw deflate stream): {zlib_error}"
                        ))),
                    }
                }
            }
        }
        other => Err(HttpError::new(format!(
            "unsupported content-encoding '{other}': only gzip, deflate and identity are supported"
        ))),
    }
}

/// Decode `response.body` according to its `Content-Encoding` headers, exactly
/// once. The headers are left untouched. Empty bodies (for example 204/304 or
/// a HEAD response) are never passed to a decoder.
fn decode_response_body(response: &mut HttpResponse, url: &Url) -> Result<(), HttpError> {
    let mut encodings: Vec<&str> = Vec::new();
    for (name, value) in &response.headers {
        if name.eq_ignore_ascii_case("content-encoding") {
            encodings.extend(
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|encoding| !encoding.is_empty()),
            );
        }
    }
    if encodings.is_empty()
        || encodings
            .iter()
            .all(|encoding| encoding.eq_ignore_ascii_case("identity"))
    {
        return Ok(());
    }
    if response.body.is_empty() {
        return Ok(());
    }
    let header = encodings.join(", ");
    let decoded = decode_content_encoding(&response.body, &header).map_err(|error| {
        HttpError::new(format!(
            "cannot decode Content-Encoding of the response from '{}': {}",
            url.as_string(),
            error.message
        ))
    })?;
    response.body = decoded;
    Ok(())
}

/// Serialize an HTTP/1.1 request with `Connection: close`.
fn encode_request(request: &HttpRequest) -> Vec<u8> {
    let mut wire = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: RealworWeb/0.1\r\nAccept: */*\r\n",
        request.method,
        request.url.request_target(),
        request.url.host_header()
    );
    for (name, value) in &request.headers {
        wire.push_str(name);
        wire.push_str(": ");
        wire.push_str(value);
        wire.push_str("\r\n");
    }
    if let Some(body) = &request.body {
        if !request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        {
            wire.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
    }
    wire.push_str("\r\n");
    let mut bytes = wire.into_bytes();
    if let Some(body) = &request.body {
        bytes.extend_from_slice(body);
    }
    bytes
}

/// Plain HTTP/1.1 over TCP.
fn send_http(
    request: &HttpRequest,
    wire: &[u8],
    timeout: Duration,
    max_response_bytes: Option<usize>,
) -> Result<HttpResponse, HttpError> {
    let host = request.url.host.as_str();
    let port = request.url.port_or_default();
    let mut stream = connect_tcp(host, port, timeout)?;
    apply_socket_timeouts(&stream, timeout, host)?;

    if let Err(error) = stream.write_all(wire).and_then(|_| stream.flush()) {
        return Err(write_error(&error, host, timeout));
    }
    // Signal the end of the request; servers may wait for it before answering.
    let _ = stream.shutdown(std::net::Shutdown::Write);

    let mut response_bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if response_limit_exceeded(&response_bytes, count, max_response_bytes) {
                    return Err(response_too_large(host, max_response_bytes));
                }
                response_bytes.extend_from_slice(&buffer[..count]);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if is_timeout(&error) => {
                return Err(timeout_error(host, "reading the response from", timeout));
            }
            Err(error) => return Err(map_io_error(&error, host, "reading the response from")),
        }
    }
    parse_response_checked(&response_bytes)
}

/// HTTPS/1.1 over a rustls client connection.
fn send_https(
    request: &HttpRequest,
    wire: &[u8],
    timeout: Duration,
    trust: &TrustStore,
    max_response_bytes: Option<usize>,
) -> Result<HttpResponse, HttpError> {
    let host = request.url.host.as_str();
    let port = request.url.port_or_default();

    // Configuration and server-name errors surface before any network I/O.
    let config = tls_client_config(trust)?;
    // DNS names are case-insensitive; use lower case for SNI and certificate
    // name checks (IP literals are unaffected).
    let server_name = ServerName::try_from(host.to_ascii_lowercase())
        .map_err(|error| HttpError::new(format!("invalid TLS server name '{host}': {error}")))?;

    let mut tcp = connect_tcp(host, port, timeout)?;
    apply_socket_timeouts(&tcp, timeout, host)?;

    let mut connection = ClientConnection::new(config, server_name)
        .map_err(|error| map_rustls_error(&error, host))?;
    loop {
        if let Err(error) = connection.complete_io(&mut tcp) {
            return Err(handshake_error(&error, host, timeout));
        }
        if !connection.is_handshaking() {
            break;
        }
    }

    // The handshake is complete; the TLS stream now carries plaintext HTTP/1.1.
    let mut stream = StreamOwned::new(connection, tcp);
    if let Err(error) = stream.write_all(wire).and_then(|_| stream.flush()) {
        return Err(write_error(&error, host, timeout));
    }

    let mut response_bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if response_limit_exceeded(&response_bytes, count, max_response_bytes) {
                    return Err(response_too_large(host, max_response_bytes));
                }
                response_bytes.extend_from_slice(&buffer[..count]);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) if is_timeout(&error) => {
                return Err(timeout_error(host, "reading the response from", timeout));
            }
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
                // rustls reports a peer that closes TCP without a TLS
                // close_notify as UnexpectedEof after delivering all plaintext.
                // We asked for `Connection: close`, so treat that as end of body.
                break;
            }
            Err(error) => return Err(map_io_error(&error, host, "reading the response from")),
        }
    }

    // Polite TLS shutdown; failures here do not affect the parsed response.
    stream.conn.send_close_notify();
    let _ = stream.flush();

    parse_response_checked(&response_bytes)
}

fn parse_response_checked(bytes: &[u8]) -> Result<HttpResponse, HttpError> {
    parse_response(bytes)
        .map_err(|error| HttpError::new(format!("invalid HTTP response: {}", error.message)))
}

fn response_limit_exceeded(read: &[u8], chunk: usize, max_response_bytes: Option<usize>) -> bool {
    max_response_bytes.is_some_and(|max| read.len().saturating_add(chunk) > max)
}

fn response_too_large(host: &str, max_response_bytes: Option<usize>) -> HttpError {
    HttpError::new(format!(
        "response from '{host}' exceeds the {}-byte response limit",
        max_response_bytes.unwrap_or(0)
    ))
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

fn timeout_error(host: &str, action: &str, timeout: Duration) -> HttpError {
    HttpError::new(format!(
        "timed out {action} '{host}' after {} ms",
        timeout.as_millis()
    ))
}

fn write_error(error: &std::io::Error, host: &str, timeout: Duration) -> HttpError {
    if is_timeout(error) {
        return timeout_error(host, "sending the request to", timeout);
    }
    map_io_error(error, host, "sending the request to")
}

/// Map an I/O error from a TLS stream, unwrapping the `rustls::Error` that
/// rustls embeds in `io::Error` when a protocol or certificate check fails.
fn map_io_error(error: &std::io::Error, host: &str, action: &str) -> HttpError {
    if let Some(tls_error) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        return map_rustls_error(tls_error, host);
    }
    HttpError::new(format!("error while {action} '{host}': {error}"))
}

fn handshake_error(error: &std::io::Error, host: &str, timeout: Duration) -> HttpError {
    if let Some(tls_error) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        return map_rustls_error(tls_error, host);
    }
    if is_timeout(error) {
        return timeout_error(host, "during the TLS handshake with", timeout);
    }
    if error.kind() == ErrorKind::UnexpectedEof {
        return HttpError::new(format!(
            "TLS handshake with '{host}' failed: the server closed the connection during the handshake"
        ));
    }
    HttpError::new(format!("TLS handshake with '{host}' failed: {error}"))
}

/// Turn a rustls error into a user-facing [`HttpError`], distinguishing
/// certificate verification failures from other TLS failures.
fn map_rustls_error(error: &rustls::Error, host: &str) -> HttpError {
    match error {
        rustls::Error::InvalidCertificate(certificate_error) => HttpError::new(format!(
            "TLS certificate verification failed for '{host}': invalid peer certificate: {certificate_error}"
        )),
        rustls::Error::NoCertificatesPresented => HttpError::new(format!(
            "TLS certificate verification failed for '{host}': the server presented no certificates"
        )),
        other => HttpError::new(format!("TLS handshake with '{host}' failed: {other}")),
    }
}

fn apply_socket_timeouts(
    stream: &TcpStream,
    timeout: Duration,
    host: &str,
) -> Result<(), HttpError> {
    stream.set_read_timeout(Some(timeout)).map_err(|error| {
        HttpError::new(format!("could not set read timeout for '{host}': {error}"))
    })?;
    stream.set_write_timeout(Some(timeout)).map_err(|error| {
        HttpError::new(format!("could not set write timeout for '{host}': {error}"))
    })?;
    Ok(())
}

/// Resolve a host to socket addresses, reporting DNS failures distinctly.
fn resolve_host(host: &str, port: u16) -> Result<Vec<SocketAddr>, HttpError> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|error| HttpError::new(format!("DNS lookup failed for '{host}': {error}")))?
        .collect();
    if addresses.is_empty() {
        return Err(HttpError::new(format!(
            "DNS lookup failed for '{host}': no addresses were returned"
        )));
    }
    Ok(addresses)
}

/// Open a TCP connection with a bounded connect timeout. Multiple addresses
/// (for example IPv6 and IPv4 for `localhost`) are tried in order, each with a
/// fair share of the remaining budget.
fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, HttpError> {
    let addresses = resolve_host(host, port)?;
    let started = Instant::now();
    let total = addresses.len();
    let mut last_error: Option<std::io::Error> = None;

    for (index, address) in addresses.into_iter().enumerate() {
        let Some(remaining) = timeout.checked_sub(started.elapsed()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let attempts_left = (total - index) as u32;
        let attempt_timeout = remaining / attempts_left;
        if attempt_timeout.is_zero() {
            last_error = Some(std::io::Error::new(
                ErrorKind::TimedOut,
                "connect timed out",
            ));
            break;
        }
        match TcpStream::connect_timeout(&address, attempt_timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = Some(error),
        }
    }

    let timed_out =
        last_error.as_ref().is_some_and(|error| is_timeout(error)) || started.elapsed() >= timeout;
    if timed_out {
        return Err(HttpError::new(format!(
            "timed out connecting to {host}:{port} after {} ms",
            timeout.as_millis()
        )));
    }
    match last_error {
        Some(error) => Err(HttpError::new(format!(
            "could not connect to {host}:{port}: {error}"
        ))),
        None => Err(HttpError::new(format!(
            "could not connect to {host}:{port}: no address could be tried"
        ))),
    }
}

/// Parse an HTTP/1.x response byte stream.
pub fn parse_response(input: &[u8]) -> Result<HttpResponse, HttpError> {
    let Some(header_end) = find_header_end(input) else {
        return Err(HttpError::new("response has no header terminator"));
    };
    let header_text = String::from_utf8_lossy(&input[..header_end]);
    let mut lines = header_text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| HttpError::new("missing status line"))?;
    let mut status_parts = status_line.splitn(3, ' ');
    let version = status_parts.next().unwrap_or("");
    if !version.starts_with("HTTP/") {
        return Err(HttpError::new("invalid HTTP status line"));
    }
    let status = status_parts
        .next()
        .ok_or_else(|| HttpError::new("missing status code"))?
        .parse::<u16>()
        .map_err(|_| HttpError::new("invalid status code"))?;
    let reason = status_parts.next().unwrap_or("").to_string();

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::new(format!("invalid header line: {line}")));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    let body_start = header_end + 4;
    let body = if header_value(&headers, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(&input[body_start..])?
    } else if let Some(length) = header_value(&headers, "content-length") {
        let length = length
            .parse::<usize>()
            .map_err(|_| HttpError::new("invalid content-length"))?;
        let available = input.len().saturating_sub(body_start);
        input[body_start..body_start + length.min(available)].to_vec()
    } else {
        input[body_start..].to_vec()
    };

    Ok(HttpResponse {
        status,
        reason,
        headers,
        body,
    })
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn find_header_end(input: &[u8]) -> Option<usize> {
    input.windows(4).position(|window| window == b"\r\n\r\n")
}

fn decode_chunked(input: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut output = Vec::new();
    let mut cursor = 0usize;
    loop {
        let Some(line_end) = input[cursor..]
            .windows(2)
            .position(|window| window == b"\r\n")
        else {
            return Err(HttpError::new("truncated chunk header"));
        };
        let line_end = cursor + line_end;
        let line = String::from_utf8_lossy(&input[cursor..line_end]);
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| HttpError::new(format!("invalid chunk size '{size_text}'")))?;
        cursor = line_end + 2;
        if size == 0 {
            break;
        }
        if cursor + size > input.len() {
            return Err(HttpError::new("truncated chunk body"));
        }
        output.extend_from_slice(&input[cursor..cursor + size]);
        cursor += size;
        if input.get(cursor..cursor + 2) == Some(b"\r\n") {
            cursor += 2;
        } else {
            return Err(HttpError::new("missing chunk terminator"));
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        ca_certificate, issue_server_certificate, raw_response, raw_response_bytes, server_config,
        spawn_http_server, spawn_tls_server, trust_for, CapturedRequest, TlsFixture,
    };
    use std::net::TcpListener;

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    fn https_fixture(dns_names: &[&str], ip_sans: &[IpAddr]) -> TlsFixture {
        let (ca_params, ca_key, ca_der) = ca_certificate("realwor-web test CA");
        let (chain, key) = issue_server_certificate(&ca_params, &ca_key, dns_names, ip_sans);
        TlsFixture {
            config: server_config(chain, key),
            trust: trust_for(&ca_der),
        }
    }

    #[test]
    fn parses_content_length_and_chunked_responses() {
        let response = parse_response(
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: text/plain\r\n\r\nhelloEXTRA",
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.reason, "OK");
        assert_eq!(response.body, b"hello");
        assert_eq!(response.header("content-type"), Some("text/plain"));

        let chunked = parse_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(chunked.body, b"hello world");
    }

    #[test]
    fn reports_invalid_responses() {
        assert!(parse_response(b"garbage").is_err());
        assert!(parse_response(b"HTTP/1.1 nope OK\r\n\r\n").is_err());
        assert!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n").is_err()
        );
    }

    #[test]
    fn sends_http_get_to_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 2048];
            loop {
                let count = stream.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            sender
                .send(String::from_utf8_lossy(&request).into_owned())
                .unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: text/plain\r\n\r\nhello",
                )
                .unwrap();
        });

        let response = http_get(
            &format!("http://{address}/hello?x=1"),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.text(), "hello");
        let request = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(request.starts_with("GET /hello?x=1 HTTP/1.1\r\n"));
        assert!(request.contains("Connection: close\r\n"));
        assert!(request.contains(&format!("Host: {address}\r\n")));
        handle.join().unwrap();
    }

    #[test]
    fn https_get_fetches_content_length_and_chunked_bodies() {
        let fixture = https_fixture(&["localhost"], &[IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        let (address, requests, server) = spawn_tls_server(
            fixture.config.clone(),
            2,
            Duration::from_secs(5),
            |path| {
                match path {
                "/hello?x=1" => b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello over TLS".to_vec(),
                _ => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n9\r\n tls body\r\n0\r\n\r\n".to_vec(),
            }
            },
        );

        let response = fetch_url_with_trust(
            &format!("https://{address}/hello?x=1"),
            TEST_TIMEOUT,
            &fixture.trust,
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.text(), "hello over TLS");

        let chunked = fetch_url_with_trust(
            &format!("https://{address}/chunked"),
            TEST_TIMEOUT,
            &fixture.trust,
        )
        .unwrap();
        assert_eq!(chunked.text(), "hello tls body");

        let first = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        server.join().unwrap();

        assert!(first.head.starts_with("GET /hello?x=1 HTTP/1.1\r\n"));
        assert!(first.head.contains(&format!("Host: {address}\r\n")));
        assert!(first.head.contains("Connection: close\r\n"));
        // An IP-literal URL must not send SNI (RFC 6066).
        assert_eq!(first.sni, None);
        assert!(second.head.starts_with("GET /chunked HTTP/1.1\r\n"));
        assert_eq!(second.path, "/chunked");
    }

    #[test]
    fn https_sends_sni_for_dns_names() {
        let fixture = https_fixture(&["localhost"], &[IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        let (address, requests, server) =
            spawn_tls_server(fixture.config.clone(), 1, Duration::from_secs(5), |_| {
                b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nsni".to_vec()
            });

        let response = fetch_url_with_trust(
            &format!("https://localhost:{}/sni", address.port()),
            TEST_TIMEOUT,
            &fixture.trust,
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.text(), "sni");

        let request: CapturedRequest = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        server.join().unwrap();
        assert_eq!(request.sni.as_deref(), Some("localhost"));
        assert!(request.head.starts_with("GET /sni HTTP/1.1\r\n"));
        assert!(request.head.contains("Host: localhost:"));
    }

    #[test]
    fn https_rejects_certificate_for_wrong_host() {
        let fixture = https_fixture(&["wrong.example"], &[]);
        let (address, _requests, server) = spawn_tls_server(
            fixture.config.clone(),
            1,
            Duration::from_secs(3),
            |_| vec![],
        );

        let error =
            fetch_url_with_trust(&format!("https://{address}/"), TEST_TIMEOUT, &fixture.trust)
                .unwrap_err();
        server.join().unwrap();
        assert!(
            error
                .message
                .contains("TLS certificate verification failed"),
            "unexpected error: {}",
            error.message
        );
        assert!(
            error
                .message
                .to_ascii_lowercase()
                .contains("not valid for name"),
            "unexpected error: {}",
            error.message
        );
    }

    #[test]
    fn https_rejects_certificate_from_untrusted_ca_with_default_roots() {
        let fixture = https_fixture(&["localhost"], &[IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        let (address, _requests, server) = spawn_tls_server(
            fixture.config.clone(),
            1,
            Duration::from_secs(3),
            |_| vec![],
        );

        // `http_get` / `fetch_url` use the bundled Mozilla roots, which do not
        // include the test CA.
        let error = fetch_url(&format!("https://{address}/"), TEST_TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert!(
            error
                .message
                .contains("TLS certificate verification failed"),
            "unexpected error: {}",
            error.message
        );
        assert!(
            error.message.to_ascii_lowercase().contains("unknownissuer"),
            "unexpected error: {}",
            error.message
        );
    }

    #[test]
    fn https_handshake_times_out_against_a_silent_tcp_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(500));
            drop(stream);
        });

        let started = Instant::now();
        let error = fetch_url_with_trust(
            &format!("https://{address}/"),
            Duration::from_millis(200),
            &TrustStore::WebpkiRoots,
        )
        .unwrap_err();
        server.join().unwrap();
        assert!(
            error.message.contains("timed out") && error.message.contains("TLS handshake"),
            "unexpected error: {}",
            error.message
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout took too long: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn https_reports_invalid_http_response_as_a_protocol_error() {
        let fixture = https_fixture(&["localhost"], &[IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        let (address, _requests, server) =
            spawn_tls_server(fixture.config.clone(), 1, Duration::from_secs(5), |_| {
                b"this is not an HTTP response\r\n\r\n".to_vec()
            });

        let error =
            fetch_url_with_trust(&format!("https://{address}/"), TEST_TIMEOUT, &fixture.trust)
                .unwrap_err();
        server.join().unwrap();
        assert!(
            error.message.contains("invalid HTTP response")
                && error.message.contains("invalid HTTP status line"),
            "unexpected error: {}",
            error.message
        );
    }

    #[test]
    fn rejects_unsupported_schemes() {
        let error = http_get("ftp://example.com/file", Duration::from_secs(1)).unwrap_err();
        assert!(
            error.message.contains("unsupported URL scheme"),
            "unexpected error: {}",
            error.message
        );

        // Url only represents HTTP(S), but `send` still guards against a
        // manually constructed request with another scheme.
        let request = HttpRequest {
            method: "GET".to_string(),
            url: Url {
                scheme: "file".to_string(),
                username: None,
                password: None,
                host: "localhost".to_string(),
                port: None,
                path: "/etc/passwd".to_string(),
                query: None,
                fragment: None,
            },
            headers: Vec::new(),
            body: None,
        };
        let error =
            send_with_trust(&request, Duration::from_secs(1), &TrustStore::default()).unwrap_err();
        assert_eq!(
            error.message,
            "unsupported URL scheme 'file': only http and https are supported"
        );
    }

    #[test]
    fn zero_timeout_is_rejected_without_network_io() {
        let error = http_get("http://127.0.0.1:1/", Duration::ZERO).unwrap_err();
        assert!(error.message.contains("timeout"), "{}", error.message);
    }

    #[test]
    fn trust_store_rejects_empty_and_invalid_certificates() {
        let empty = TrustStore::from_der(Vec::<Vec<u8>>::new()).unwrap_err();
        assert!(
            empty.message.contains("custom trust store is empty"),
            "unexpected error: {}",
            empty.message
        );

        let invalid = TrustStore::from_der([vec![0x30, 0x01, 0x02, 0x03]]).unwrap_err();
        assert!(
            invalid.message.contains("invalid trust anchor certificate"),
            "unexpected error: {}",
            invalid.message
        );
    }

    #[test]
    fn empty_custom_root_store_is_a_configuration_error() {
        let trust = TrustStore::Custom(Arc::new(RootCertStore::empty()));
        let error = fetch_url_with_trust("https://127.0.0.1:1/", TEST_TIMEOUT, &trust).unwrap_err();
        assert!(
            error.message.contains("TLS configuration error")
                && error.message.contains("custom trust store is empty"),
            "unexpected error: {}",
            error.message
        );
        // Configuration fails before any connection attempt.
        let debug = format!("{:?}", trust);
        assert!(debug.contains("0 roots"), "{debug}");
    }

    #[test]
    fn connect_failure_is_reported_as_a_connect_error() {
        // Bind then drop a listener to obtain a loopback port that is very
        // likely closed; only the error classification is asserted.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);

        let error = http_get(&format!("http://{address}/"), Duration::from_secs(2)).unwrap_err();
        assert!(
            error.message.contains("could not connect to")
                || error.message.contains("timed out connecting to"),
            "unexpected error: {}",
            error.message
        );
    }

    #[test]
    #[ignore = "requires live internet access and a trusted public certificate"]
    fn live_https_get_example_com() {
        let response = fetch_url("https://example.com/", Duration::from_secs(15)).unwrap();
        assert_eq!(response.status, 200);
        assert!(response.text().to_ascii_lowercase().contains("<html"));
    }

    // ---- browser-style Client: redirects, cookies, content decoding ----

    fn gzip_encode(data: &[u8]) -> Vec<u8> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn zlib_encode(data: &[u8]) -> Vec<u8> {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn raw_deflate_encode(data: &[u8]) -> Vec<u8> {
        use flate2::write::DeflateEncoder;
        use flate2::Compression;
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn encoded_response(encoding: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Encoding: {encoding}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn redirect_response(status: u16, reason: &str, location: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status} {reason}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes()
    }

    fn response_with_headers(content_type: &str, headers: &[&str], body: &str) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n",
            body.len()
        );
        for header in headers {
            response.push_str(header);
            response.push_str("\r\n");
        }
        response.push_str("Connection: close\r\n\r\n");
        response.push_str(body);
        response.into_bytes()
    }

    fn request_cookie(head: &str) -> Option<String> {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("cookie")
                .then(|| value.trim().to_string())
        })
    }

    #[test]
    fn client_follows_relative_redirect_chain_and_reports_the_final_url() {
        let (address, requests, server) =
            spawn_http_server(3, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/start" => redirect_response(301, "Moved Permanently", "/dir/next"),
                "/dir/next" => redirect_response(302, "Found", "final?x=1"),
                "/dir/final?x=1" => raw_response("text/plain", "arrived"),
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);
        let fetched = client.get(&format!("http://{address}/start")).unwrap();
        assert_eq!(fetched.response.status, 200);
        assert_eq!(fetched.text(), "arrived");
        assert_eq!(fetched.redirects, 2);
        assert_eq!(
            fetched.final_url.as_string(),
            format!("http://{address}/dir/final?x=1")
        );
        let paths: Vec<String> = (0..3)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap().path)
            .collect();
        server.join().unwrap();
        assert_eq!(paths, vec!["/start", "/dir/next", "/dir/final?x=1"]);
    }

    #[test]
    fn client_applies_redirect_method_and_body_rules() {
        let (address, requests, server) =
            spawn_http_server(10, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/post302" => redirect_response(302, "Found", "/echo-302"),
                "/post303" => redirect_response(303, "See Other", "/echo-303"),
                "/post307" => redirect_response(307, "Temporary Redirect", "/echo-307"),
                "/post308" => redirect_response(308, "Permanent Redirect", "/echo-308"),
                "/put302" => redirect_response(302, "Found", "/echo-put302"),
                path if path.starts_with("/echo-") => raw_response(
                    "text/plain",
                    &format!(
                        "{}|{}|{}",
                        request.method,
                        String::from_utf8_lossy(&request.body),
                        request.head.to_ascii_lowercase().contains("content-type:")
                    ),
                ),
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);
        let address_text = address.to_string();
        let send = |path: &str, method: &str, body: Option<&str>| {
            let request = HttpRequest {
                method: method.to_string(),
                url: Url::parse(&format!("http://{address_text}{path}")).unwrap(),
                headers: vec![("Content-Type".to_string(), "text/plain".to_string())],
                body: body.map(|body| body.as_bytes().to_vec()),
            };
            client.send(&request).unwrap()
        };

        // 302 turns POST into a body-less GET.
        let found = send("/post302", "POST", Some("payload"));
        assert_eq!(found.response.status, 200);
        assert_eq!(found.text(), "GET||false");
        assert_eq!(found.redirects, 1);
        // 303 rewrites every non-GET/HEAD method to GET.
        let see_other = send("/post303", "POST", Some("payload"));
        assert_eq!(see_other.text(), "GET||false");
        // 307 and 308 preserve method, body and body headers.
        let temporary = send("/post307", "POST", Some("payload"));
        assert_eq!(temporary.text(), "POST|payload|true");
        let permanent = send("/post308", "POST", Some("payload"));
        assert_eq!(permanent.text(), "POST|payload|true");
        // 301/302 only rewrite POST; other methods keep their body.
        let put = send("/put302", "PUT", Some("payload"));
        assert_eq!(put.text(), "PUT|payload|true");

        let methods: Vec<String> = (0..10)
            .map(|_| {
                requests
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .method
            })
            .collect();
        server.join().unwrap();
        assert_eq!(
            methods,
            vec!["POST", "GET", "POST", "GET", "POST", "POST", "POST", "POST", "PUT", "PUT"]
        );
    }

    #[test]
    fn client_detects_redirect_loops_and_self_redirects() {
        let (address, requests, server) =
            spawn_http_server(3, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/a" => redirect_response(302, "Found", "/b"),
                "/b" => redirect_response(302, "Found", "/a"),
                "/self" => redirect_response(302, "Found", "/self"),
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);

        let error = client.get(&format!("http://{address}/a")).unwrap_err();
        assert!(
            error.message.contains("redirect loop"),
            "unexpected error: {}",
            error.message
        );
        assert!(error.message.contains("/a"), "{}", error.message);

        let error = client.get(&format!("http://{address}/self")).unwrap_err();
        assert!(
            error.message.contains("redirect loop"),
            "unexpected error: {}",
            error.message
        );

        let paths: Vec<String> = (0..3)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap().path)
            .collect();
        server.join().unwrap();
        // The loop is detected before issuing a second request to /a or /self.
        assert_eq!(paths, vec!["/a", "/b", "/self"]);
    }

    #[test]
    fn client_enforces_the_redirect_limit() {
        let (address, requests, server) = spawn_http_server(5, TEST_TIMEOUT, |request| {
            let hop: usize = request.path.trim_start_matches("/r/").parse().unwrap_or(0);
            redirect_response(302, "Found", &format!("/r/{}", hop + 1))
        });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT).with_max_redirects(3);
        let error = client.get(&format!("http://{address}/r/0")).unwrap_err();
        assert!(
            error.message.contains("too many redirects"),
            "unexpected error: {}",
            error.message
        );
        assert!(
            error.message.contains("limit 3"),
            "unexpected error: {}",
            error.message
        );
        // Hops /r/0 -> /r/1 -> /r/2 -> /r/3 are fetched; /r/3's redirect to
        // /r/4 would be the fourth redirect and is refused before fetching it.
        let paths: Vec<String> = (0..4)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap().path)
            .collect();
        server.join().unwrap();
        assert_eq!(paths, vec!["/r/0", "/r/1", "/r/2", "/r/3"]);
        assert_eq!(DEFAULT_MAX_REDIRECTS, 10);
        assert_eq!(Client::default().max_redirects(), 10);
    }

    #[test]
    fn client_rejects_unsupported_redirect_schemes_and_unparsable_locations() {
        let (address, _requests, server) =
            spawn_http_server(4, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/ftp" => redirect_response(302, "Found", "ftp://example.com/file"),
                "/mailto" => redirect_response(302, "Found", "mailto:user@example.com"),
                "/bad" => redirect_response(302, "Found", "http://[::1"),
                "/no-location" => {
                    b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                }
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);

        let error = client.get(&format!("http://{address}/ftp")).unwrap_err();
        assert!(
            error.message.contains("unsupported URL scheme 'ftp'")
                && error.message.contains("only http and https are followed"),
            "unexpected error: {}",
            error.message
        );
        let error = client.get(&format!("http://{address}/mailto")).unwrap_err();
        assert!(
            error.message.contains("unsupported URL scheme 'mailto'"),
            "unexpected error: {}",
            error.message
        );
        let error = client.get(&format!("http://{address}/bad")).unwrap_err();
        assert!(
            error.message.contains("invalid redirect Location")
                && error.message.contains("http://[::1"),
            "unexpected error: {}",
            error.message
        );

        // A 3xx without Location is not an error and not followed.
        let fetched = client
            .get(&format!("http://{address}/no-location"))
            .unwrap();
        assert_eq!(fetched.response.status, 302);
        assert_eq!(fetched.redirects, 0);
        assert_eq!(
            fetched.final_url.as_string(),
            format!("http://{address}/no-location")
        );
        server.join().unwrap();
    }

    #[test]
    fn client_decodes_gzip_and_deflate_exactly_once() {
        let plain = b"hello compressed world, hello compressed world".to_vec();
        let gz = gzip_encode(&plain);
        let zlib = zlib_encode(&plain);
        let raw_deflate = raw_deflate_encode(&plain);
        let gz_for_server = gz.clone();
        let zlib_for_server = zlib.clone();
        let raw_for_server = raw_deflate.clone();
        let plain_for_server = plain.clone();
        let (address, requests, server) = spawn_http_server(6, TEST_TIMEOUT, move |request| {
            match request.path.as_str() {
                "/gzip" => encoded_response("gzip", &gz_for_server),
                // "deflate" is normally zlib-wrapped...
                "/deflate" => encoded_response("deflate", &zlib_for_server),
                // ...but raw DEFLATE is accepted as a fallback.
                "/raw-deflate" => encoded_response("deflate", &raw_for_server),
                "/identity" => encoded_response("identity", &plain_for_server),
                // Gzip magic bytes without a Content-Encoding header must
                // be returned untouched: no sniffing and no double decode.
                "/plain-gzip-bytes" => raw_response_bytes("text/plain", &gz_for_server),
                "/custom-accept" => raw_response("text/plain", "custom"),
                _ => raw_response("text/plain", "unexpected"),
            }
        });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);

        let gzip = client.get(&format!("http://{address}/gzip")).unwrap();
        assert_eq!(gzip.response.body, plain);
        // Headers still describe the transferred representation: Content-Length
        // is the compressed length, not the decoded body length.
        assert_eq!(gzip.response.header("content-encoding"), Some("gzip"));
        assert_eq!(
            gzip.response.header("content-length"),
            Some(gz.len().to_string().as_str())
        );
        assert_ne!(gzip.response.body.len(), gz.len());

        let deflate = client.get(&format!("http://{address}/deflate")).unwrap();
        assert_eq!(deflate.response.body, plain);
        let raw = client
            .get(&format!("http://{address}/raw-deflate"))
            .unwrap();
        assert_eq!(raw.response.body, plain);
        let identity = client.get(&format!("http://{address}/identity")).unwrap();
        assert_eq!(identity.response.body, plain);
        let not_encoded = client
            .get(&format!("http://{address}/plain-gzip-bytes"))
            .unwrap();
        assert_eq!(not_encoded.response.body, gz);

        // A caller-supplied Accept-Encoding is not overwritten.
        let mut custom = HttpRequest::get(&format!("http://{address}/custom-accept")).unwrap();
        custom
            .headers
            .push(("Accept-Encoding".to_string(), "identity".to_string()));
        let custom = client.send(&custom).unwrap();
        assert_eq!(custom.text(), "custom");

        let heads: Vec<String> = (0..6)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap().head)
            .collect();
        server.join().unwrap();
        for head in &heads[..5] {
            assert!(
                head.contains("Accept-Encoding: gzip, deflate\r\n"),
                "missing default Accept-Encoding in {head:?}"
            );
        }
        assert!(heads[5].contains("Accept-Encoding: identity\r\n"));
        assert!(!heads[5].contains("gzip, deflate"));

        // Direct decoder checks, including a stacked header applied in order.
        assert_eq!(decode_content_encoding(&gz, "gzip").unwrap(), plain);
        let stacked = {
            let first = gzip_encode(&plain);
            zlib_encode(&first)
        };
        assert_eq!(
            decode_content_encoding(&stacked, "gzip, deflate").unwrap(),
            plain
        );
        assert_eq!(decode_content_encoding(&plain, "identity").unwrap(), plain);
    }

    #[test]
    fn client_reports_malformed_and_unsupported_content_encodings() {
        let (address, _requests, server) =
            spawn_http_server(4, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/bad-gzip" => encoded_response("gzip", b"this is not gzip data"),
                "/bad-deflate" => encoded_response("deflate", &[0x00, 0x01, 0x02, 0x03]),
                "/br" => encoded_response("br", b"brotli would go here"),
                "/identity" => encoded_response("identity", b"plain"),
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);

        let error = client
            .get(&format!("http://{address}/bad-gzip"))
            .unwrap_err();
        assert!(
            error.message.contains("cannot decode Content-Encoding")
                && error.message.contains("gzip"),
            "unexpected error: {}",
            error.message
        );
        let error = client
            .get(&format!("http://{address}/bad-deflate"))
            .unwrap_err();
        assert!(
            error.message.contains("cannot decode Content-Encoding")
                && error.message.contains("deflate"),
            "unexpected error: {}",
            error.message
        );
        let error = client.get(&format!("http://{address}/br")).unwrap_err();
        assert!(
            error.message.contains("unsupported content-encoding 'br'")
                && error.message.contains("only gzip, deflate and identity"),
            "unexpected error: {}",
            error.message
        );
        let identity = client.get(&format!("http://{address}/identity")).unwrap();
        assert_eq!(identity.text(), "plain");
        server.join().unwrap();

        assert!(decode_content_encoding(b"x", "br")
            .unwrap_err()
            .message
            .contains("br"));
        assert!(decode_content_encoding(b"no", "gzip").is_err());
    }

    #[test]
    fn low_level_get_returns_redirects_and_compressed_bodies_raw() {
        let gz = gzip_encode(b"hello");
        let gz_for_server = gz.clone();
        let (address, _requests, server) = spawn_http_server(2, TEST_TIMEOUT, move |request| {
            match request.path.as_str() {
                "/redirect" => redirect_response(302, "Found", "/target"),
                "/gzip" => encoded_response("gzip", &gz_for_server),
                _ => raw_response("text/plain", "unexpected"),
            }
        });

        // The low-level one-shot API deliberately does not follow redirects...
        let response = http_get(&format!("http://{address}/redirect"), TEST_TIMEOUT).unwrap();
        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some("/target"));
        // ...and does not send Accept-Encoding or decode bodies.
        let response = http_get(&format!("http://{address}/gzip"), TEST_TIMEOUT).unwrap();
        assert_eq!(response.body, gz);
        server.join().unwrap();
    }

    #[test]
    fn client_stores_sends_scopes_and_expires_cookies() {
        let (address, captured, server) =
            spawn_http_server(5, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/login" => response_with_headers(
                    "text/plain",
                    &[
                        "Set-Cookie: sid=abc; Path=/; HttpOnly",
                        "Set-Cookie: scoped=1; Path=/app",
                        "Set-Cookie: gone=1; Max-Age=0",
                        "Set-Cookie: old=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
                    ],
                    "logged in",
                ),
                "/clear" => response_with_headers(
                    "text/plain",
                    &["Set-Cookie: sid=abc; Max-Age=0"],
                    "cleared",
                ),
                path if path.ends_with("/check") => raw_response(
                    "text/plain",
                    &request_cookie(&request.head).unwrap_or_else(|| "none".to_string()),
                ),
                _ => raw_response("text/plain", "unexpected"),
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);
        let base = format!("http://{address}");

        assert_eq!(
            client.get(&format!("{base}/login")).unwrap().text(),
            "logged in"
        );
        // Longer path first; Max-Age=0 and an epoch Expires were not stored.
        assert_eq!(
            client.get(&format!("{base}/app/check")).unwrap().text(),
            "scoped=1; sid=abc"
        );
        // sid is Path=/ and applies everywhere; scoped is only for /app.
        assert_eq!(
            client.get(&format!("{base}/other/check")).unwrap().text(),
            "sid=abc"
        );
        assert_eq!(
            client.get(&format!("{base}/clear")).unwrap().text(),
            "cleared"
        );
        // Max-Age=0 deleted the existing sid cookie.
        assert_eq!(
            client.get(&format!("{base}/app/check")).unwrap().text(),
            "scoped=1"
        );
        let jar = client.cookie_jar();
        let names: Vec<String> = jar
            .lock()
            .unwrap()
            .cookies()
            .iter()
            .map(|cookie| cookie.name.clone())
            .collect();
        assert_eq!(names, vec!["scoped"]);

        let requests: Vec<_> = (0..5)
            .map(|_| captured.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        server.join().unwrap();
        assert_eq!(requests[0].path, "/login");
        assert!(request_cookie(&requests[0].head).is_none());
        assert_eq!(
            request_cookie(&requests[1].head).as_deref(),
            Some("scoped=1; sid=abc")
        );
        assert_eq!(
            request_cookie(&requests[2].head).as_deref(),
            Some("sid=abc")
        );
        assert_eq!(
            request_cookie(&requests[3].head).as_deref(),
            // /clear is outside /app, so the scoped cookie does not apply.
            Some("sid=abc")
        );
        assert_eq!(
            request_cookie(&requests[4].head).as_deref(),
            Some("scoped=1")
        );
    }

    #[test]
    fn client_sends_secure_cookies_only_over_https() {
        let fixture = https_fixture(&["localhost"], &[IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)]);
        let (https_address, https_requests, https_server) =
            spawn_tls_server(fixture.config.clone(), 2, TEST_TIMEOUT, |path| match path {
                "/login" => response_with_headers(
                    "text/plain",
                    &["Set-Cookie: sid=secret; Secure; Path=/; HttpOnly"],
                    "logged in",
                ),
                _ => raw_response("text/plain", "checked"),
            });
        let (http_address, http_requests, http_server) =
            spawn_http_server(2, TEST_TIMEOUT, |request| match request.path.as_str() {
                "/set" => {
                    response_with_headers("text/plain", &["Set-Cookie: plain=1; Path=/"], "set")
                }
                _ => raw_response("text/plain", "checked"),
            });
        // Ports are ignored for cookie identity, so both servers are the same
        // host (the loopback IP, covered by the certificate's IP SAN): only
        // the scheme differs.
        let client = Client::new(fixture.trust.clone(), TEST_TIMEOUT);
        let https_base = format!("https://127.0.0.1:{}", https_address.port());
        let http_base = format!("http://127.0.0.1:{}", http_address.port());

        client.get(&format!("{https_base}/login")).unwrap();
        client.get(&format!("{http_base}/set")).unwrap();
        client.get(&format!("{https_base}/check")).unwrap();
        client.get(&format!("{http_base}/check")).unwrap();

        let https_seen: Vec<_> = (0..2)
            .map(|_| https_requests.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        let http_seen: Vec<_> = (0..2)
            .map(|_| http_requests.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        https_server.join().unwrap();
        http_server.join().unwrap();

        assert!(request_cookie(&https_seen[0].head).is_none());
        // Over HTTPS: sid (Secure) and plain (insecure, set over HTTP) are both sent.
        assert_eq!(
            request_cookie(&https_seen[1].head).as_deref(),
            Some("sid=secret; plain=1")
        );
        // Over HTTP: only the non-Secure cookie is sent.
        assert!(request_cookie(&http_seen[0].head).is_none());
        assert_eq!(
            request_cookie(&http_seen[1].head).as_deref(),
            Some("plain=1")
        );
        assert!(!http_seen[1].head.contains("sid=secret"));
    }

    #[test]
    fn client_drops_sensitive_headers_on_cross_origin_redirects() {
        let (target_address, target_requests, target_server) =
            spawn_http_server(1, TEST_TIMEOUT, |request| {
                let head = request.head.to_ascii_lowercase();
                raw_response(
                    "text/plain",
                    &format!(
                        "auth={} cookie={} keep={}",
                        head.contains("authorization:"),
                        head.contains("cookie: manual=1"),
                        head.contains("x-keep: yes")
                    ),
                )
            });
        let location = format!("http://{target_address}/target");
        let (start_address, start_requests, start_server) =
            spawn_http_server(1, TEST_TIMEOUT, move |_| {
                redirect_response(302, "Found", &location)
            });
        let client = Client::new(TrustStore::default(), TEST_TIMEOUT);
        let request = HttpRequest {
            method: "GET".to_string(),
            url: Url::parse(&format!("http://{start_address}/start")).unwrap(),
            headers: vec![
                ("Authorization".to_string(), "Bearer secret".to_string()),
                ("Cookie".to_string(), "manual=1".to_string()),
                ("X-Keep".to_string(), "yes".to_string()),
            ],
            body: None,
        };
        let fetched = client.send(&request).unwrap();
        assert_eq!(fetched.text(), "auth=false cookie=false keep=true");
        assert_eq!(
            fetched.final_url.as_string(),
            format!("http://{target_address}/target")
        );
        assert_eq!(fetched.redirects, 1);

        let start = start_requests.recv_timeout(Duration::from_secs(2)).unwrap();
        let target = target_requests
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        start_server.join().unwrap();
        target_server.join().unwrap();
        let start_head = start.head.to_ascii_lowercase();
        assert!(start_head.contains("authorization: bearer secret"));
        assert!(start_head.contains("cookie: manual=1"));
        assert!(start_head.contains("x-keep: yes"));
        let target_head = target.head.to_ascii_lowercase();
        assert!(target_head.contains("x-keep: yes"));
        assert!(!target_head.contains("bearer"));
        assert!(!target_head.contains("manual=1"));
    }
}
