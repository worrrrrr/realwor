//! Blocking HTTP transport seam.
//!
//! Provider adapters never call a concrete HTTP client directly. They build an
//! [`HttpRequest`], hand it to a [`Transport`], and receive a streaming
//! [`HttpResponse`]. This keeps the wire-format adapters testable offline with
//! recorded fixtures: a test transport can return any bytes without opening a
//! socket, while the real transport keeps TLS and HTTP in one dependency.

use std::fmt;
use std::io::{Cursor, Read};
use std::sync::Once;
use std::time::Duration;

use realwor_agent_core::ProviderError;

/// Default time allowed to resolve, connect and complete a TLS handshake.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Default time allowed without receiving a byte of response.
///
/// This is applied per socket read by the real transport. It is a safety net
/// against a dead peer; cancellation does not depend on it (see
/// [`crate::stream`]).
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(300);

/// A blocking HTTP POST request issued by a provider adapter.
///
/// Adapters in this crate only ever issue POST requests with a UTF-8 JSON body
/// and a set of headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    /// Absolute request URL.
    pub url: String,
    /// Header name/value pairs. Names are sent as provided; HTTP header names
    /// are case-insensitive.
    pub headers: Vec<(String, String)>,
    /// Request body. Always UTF-8 JSON for the adapters in this crate.
    pub body: String,
}

/// A streaming HTTP response returned by a [`Transport`].
///
/// The body is a reader rather than a `String` so adapters can process a
/// response while it is still arriving. A transport must not buffer the entire
/// body before returning.
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers in the order received.
    pub headers: Vec<(String, String)>,
    /// Response body reader.
    pub body: Box<dyn Read + Send>,
}

impl HttpResponse {
    /// Build a response from a status, headers and a `'static` body reader.
    pub fn new(
        status: u16,
        headers: Vec<(String, String)>,
        body: impl Read + Send + 'static,
    ) -> Self {
        Self {
            status,
            headers,
            body: Box::new(body),
        }
    }

    /// Build an in-memory response with a single `content-type` header.
    ///
    /// This is mainly a convenience for tests and synthetic transports.
    pub fn from_text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self::new(
            status,
            vec![("content-type".to_owned(), content_type.to_owned())],
            Cursor::new(body.into().into_bytes()),
        )
    }

    /// Look up a header value by case-insensitive name.
    pub fn header(&self, name: &str) -> Option<&str> {
        header_value(&self.headers, name)
    }
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("body", &"<stream>")
            .finish()
    }
}

/// Case-insensitive lookup in a header list.
pub(crate) fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Synchronous HTTP transport used by provider adapters.
///
/// Implementations must be safe to call from multiple threads concurrently
/// through `&self`. `send` may block until response headers arrive; the
/// provider crate shields its caller from that blocking with a helper thread
/// (see [`crate::stream`]).
pub trait Transport: Send + Sync {
    /// Send one request and return as soon as response headers are available.
    ///
    /// A non-2xx response is returned as `Ok` with its status and body; the
    /// adapter is responsible for mapping it to a [`ProviderError`]. Transport
    /// failures (DNS, connect, TLS, socket) are returned as `Err`.
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ProviderError>;
}

/// Real HTTP transport backed by `ureq` and `rustls` (no native TLS).
///
/// The client is built once and reuses connections across calls. Non-2xx
/// responses are returned, not turned into errors, so adapters can inspect the
/// status and error body. Redirects are followed for the POST where the client
/// allows it; an API endpoint should not redirect in normal operation.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    /// Create a transport with [`DEFAULT_CONNECT_TIMEOUT`] and
    /// [`DEFAULT_READ_TIMEOUT`].
    pub fn new() -> Self {
        Self::with_timeouts(Some(DEFAULT_CONNECT_TIMEOUT), Some(DEFAULT_READ_TIMEOUT))
    }

    /// Create a transport with explicit connect and per-read timeouts.
    ///
    /// `None` disables the corresponding timeout. Disabling the read timeout
    /// means a stalled peer can keep a transport thread blocked indefinitely;
    /// the provider call itself can still be cancelled because the caller does
    /// not read the socket directly.
    pub fn with_timeouts(
        connect_timeout: Option<Duration>,
        read_timeout: Option<Duration>,
    ) -> Self {
        // ureq is built with `rustls-no-provider`; install rustls' pure-Rust
        // *ring* provider once per process. If the host already installed a
        // provider, that choice is respected.
        static INSTALL_PROVIDER: Once = Once::new();
        INSTALL_PROVIDER.call_once(|| {
            // `ring::default_provider` is marked deprecated upstream because
            // it does not enable post-quantum key exchange. A conventional
            // X25519 handshake is all these HTTPS APIs need, and ring avoids
            // the native C/CMake build that aws-lc-rs requires.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
        });

        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // Language-model calls can legitimately take minutes; cancellation
            // is handled cooperatively by the provider, not by a global budget.
            .timeout_global(None)
            .timeout_connect(connect_timeout)
            .timeout_per_read(read_timeout)
            .user_agent("realwor-providers/0.1")
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for UreqTransport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("UreqTransport")
    }
}

impl Transport for UreqTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ProviderError> {
        let mut builder = self.agent.post(&request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let response = builder
            .send(request.body.as_str())
            .map_err(map_ureq_error)?;

        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body: Box<dyn Read + Send> = Box::new(response.into_body().into_reader());
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn map_ureq_error(error: ureq::Error) -> ProviderError {
    match error {
        ureq::Error::BadUri(message) => {
            ProviderError::InvalidRequest(format!("invalid provider URL: {message}"))
        }
        ureq::Error::Http(error) => {
            ProviderError::InvalidRequest(format!("invalid HTTP request: {error}"))
        }
        other => ProviderError::Transport(other.to_string()),
    }
}
