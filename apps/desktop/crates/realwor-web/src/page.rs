//! Page loading: HTML plus external stylesheets and scripts.
//!
//! This milestone wires URL resolution and the HTTP/1.1 client into the
//! browser runtime. Documents and external resources may be `http://` or
//! `https://`; other schemes (`file:`, `data:`, `javascript:`, ...) are
//! rejected with [`PageError::UnsupportedScheme`]. `<style>` and
//! `<link rel="stylesheet">` CSS is collected into one stylesheet string;
//! `<script src>` code is fetched and inserted at the script element in
//! document order so [`BrowserRuntime::run_scripts`] executes it in the right
//! order. Scripts are not executed by this module.
//!
//! `<img src>` resources are fetched after stylesheets/scripts so that a page
//! full of images can never starve its critical CSS/JS of the resource
//! budget. Each `<img>` gets an [`ImageStatus`] recorded on the document via
//! [`Document::set_image`]; image failures (missing `src`, unsupported
//! scheme, HTTP error, resource limit, oversized or undecodable bytes) are
//! recorded as broken images and never fail the page load. Image bytes are
//! read through the size-limited HTTP client, and PNG decoding is bounded by
//! [`PageLoader::max_image_pixels`].
//!
//! Documents and every resource request go through the browser-style
//! [`Client`]: redirects are followed (bounded by [`PageLoader::max_redirects`])
//! and the document's final URL becomes [`LoadedPage::base_url`], so relative
//! stylesheet/script/image references resolve against the URL the document
//! actually came from. A [`CookieJar`] is shared by the document and all of
//! its resource loads (one jar per loader; clones of a loader share it), and
//! compressed responses are decoded before parsing. Redirect hops are not
//! counted as separate resources. Use [`PageLoader::client`] to obtain a
//! [`Client`] sharing the same jar for JavaScript `fetch`.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::cookies::CookieJar;
use crate::dom::{resolve_link, Document, LinkError, NodeId, NodeKind};
use crate::html::HtmlError;
use crate::image::{
    decode_png_with_pixel_limit, ImageStatus, DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGE_PIXELS,
};
use crate::net::{Client, HttpError, TrustStore, DEFAULT_MAX_REDIRECTS};
use crate::url::{Url, UrlError};

/// Page loading failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageError {
    Url(UrlError),
    Http(HttpError),
    Html(HtmlError),
    MissingBase,
    UnsupportedScheme(String),
    TooManyResources(usize),
}

impl fmt::Display for PageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(error) => write!(f, "{error}"),
            Self::Http(error) => write!(f, "{error}"),
            Self::Html(error) => write!(f, "{error}"),
            Self::MissingBase => write!(f, "relative resource URL needs a base URL"),
            Self::UnsupportedScheme(scheme) => {
                write!(
                    f,
                    "unsupported URL scheme '{scheme}': only http and https are supported"
                )
            }
            Self::TooManyResources(limit) => {
                write!(f, "page exceeds the resource limit of {limit}")
            }
        }
    }
}

impl std::error::Error for PageError {}

impl From<UrlError> for PageError {
    fn from(error: UrlError) -> Self {
        Self::Url(error)
    }
}

impl From<HttpError> for PageError {
    fn from(error: HttpError) -> Self {
        Self::Http(error)
    }
}

impl From<HtmlError> for PageError {
    fn from(error: HtmlError) -> Self {
        Self::Html(error)
    }
}

impl From<LinkError> for PageError {
    fn from(error: LinkError) -> Self {
        match error {
            LinkError::MissingBase => PageError::MissingBase,
            LinkError::UnsupportedScheme(scheme) => PageError::UnsupportedScheme(scheme),
            LinkError::InvalidUrl(error) => PageError::Url(error),
        }
    }
}

/// Loaded page resources.
#[derive(Debug, Clone)]
pub struct LoadedPage {
    pub document: Document,
    pub css: String,
    pub base_url: Option<Url>,
    /// Number of external resources requested (stylesheets + scripts + images).
    pub resources_loaded: usize,
    /// Number of `<img>` elements whose PNG decoded successfully.
    pub images_loaded: usize,
    /// Number of `<img>` elements left without a decoded image (recorded as
    /// failed on the document; the page still renders).
    pub broken_images: usize,
}

/// Loads documents and their external CSS/script/image resources.
#[derive(Debug, Clone)]
pub struct PageLoader {
    pub timeout: Duration,
    pub max_resources: usize,
    /// Maximum encoded bytes accepted for one image response body.
    pub max_image_bytes: usize,
    /// Maximum decoded pixels accepted for one image (decompression-bomb guard).
    pub max_image_pixels: u64,
    /// Trust anchors used to validate `https://` documents and resources.
    pub trust: TrustStore,
    /// Maximum number of redirects followed for the document and each
    /// resource (default [`DEFAULT_MAX_REDIRECTS`]).
    pub max_redirects: usize,
    /// Cookie jar shared by the document and every resource load. Clones of a
    /// `PageLoader` share the same jar. Use [`PageLoader::client`] to hand a
    /// client sharing this jar to `fetch`.
    pub cookies: Arc<Mutex<CookieJar>>,
}

impl Default for PageLoader {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            max_resources: 32,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            max_image_pixels: DEFAULT_MAX_IMAGE_PIXELS,
            trust: TrustStore::default(),
            max_redirects: DEFAULT_MAX_REDIRECTS,
            cookies: Arc::new(Mutex::new(CookieJar::new())),
        }
    }
}

impl PageLoader {
    /// Build an HTTP client configured like this loader (trust store, timeout,
    /// redirect limit) that shares this loader's cookie jar.
    ///
    /// Pass it to [`crate::browser::BrowserRuntime::with_client`] so page
    /// scripts' `fetch` calls share cookies with page loading.
    pub fn client(&self) -> Client {
        Client::new(self.trust.clone(), self.timeout)
            .with_cookie_jar(self.cookies.clone())
            .with_max_redirects(self.max_redirects)
    }

    /// Fetch an `http://` or `https://` HTML document and its external
    /// stylesheets/scripts/images. HTTPS peer certificates are validated
    /// against [`PageLoader::trust`]. Redirects are followed, cookies from the
    /// document and each resource are stored in [`PageLoader::cookies`], and
    /// the final document URL is used as the base URL for relative references.
    pub fn load_url(&self, url: &str) -> Result<LoadedPage, PageError> {
        let requested = parse_http_url(url)?;
        let fetched = self.client().get(&requested.as_string())?;
        if !(200..300).contains(&fetched.response.status) {
            return Err(PageError::Http(HttpError::new(format!(
                "document returned HTTP {}",
                fetched.response.status
            ))));
        }
        // The final URL after redirects is the base for relative resources.
        self.load_html(&fetched.response.text(), Some(&fetched.final_url))
    }

    /// Resolve an `<a href>`-style reference against `base_url` and load the
    /// target as a new page, exactly like [`PageLoader::load_url`] (redirects,
    /// cookies, HTTPS trust and resource loading all apply). This is the
    /// host-side half of navigation: `BrowserRuntime` only queues navigation
    /// requests, the host decides when to call this and swaps in the returned
    /// page. Relative references need a base URL, and non-HTTP(S) schemes are
    /// rejected before any network I/O.
    pub fn load_link(&self, base_url: Option<&Url>, href: &str) -> Result<LoadedPage, PageError> {
        let url = resolve_link(base_url, href)?;
        self.load_url(&url.as_string())
    }

    /// Parse HTML and resolve/fetch its external resources against `base_url`.
    pub fn load_html(&self, html: &str, base_url: Option<&Url>) -> Result<LoadedPage, PageError> {
        let mut document = Document::parse(html)?;
        let mut css = String::new();
        let mut resources_loaded = 0usize;
        let client = self.client();

        let element_ids: Vec<NodeId> = document
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(id, node)| match &node.kind {
                NodeKind::Element { name, .. }
                    if name == "style" || name == "link" || name == "script" =>
                {
                    Some(id)
                }
                _ => None,
            })
            .collect();

        for id in element_ids {
            let Some(name) = document.element_name(id).map(str::to_string) else {
                continue;
            };
            match name.as_str() {
                "style" => {
                    css.push_str(&document.text_content(id));
                    css.push('\n');
                }
                "link" => {
                    let rel = document
                        .attribute(id, "rel")
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !rel
                        .split_ascii_whitespace()
                        .any(|part| part == "stylesheet")
                    {
                        continue;
                    }
                    let Some(href) = document.attribute(id, "href").map(str::to_string) else {
                        continue;
                    };
                    let resource_url = resolve_reference(base_url, &href)?;
                    ensure_http(&resource_url)?;
                    self.count_resource(&mut resources_loaded)?;
                    let fetched = client.get(&resource_url.as_string())?;
                    if !(200..300).contains(&fetched.response.status) {
                        return Err(PageError::Http(HttpError::new(format!(
                            "stylesheet {} returned HTTP {}",
                            fetched.final_url.as_string(),
                            fetched.response.status
                        ))));
                    }
                    css.push_str(&fetched.response.text());
                    css.push('\n');
                }
                "script" => {
                    let Some(src) = document.attribute(id, "src").map(str::to_string) else {
                        continue;
                    };
                    let resource_url = resolve_reference(base_url, &src)?;
                    ensure_http(&resource_url)?;
                    self.count_resource(&mut resources_loaded)?;
                    let fetched = client.get(&resource_url.as_string())?;
                    if !(200..300).contains(&fetched.response.status) {
                        return Err(PageError::Http(HttpError::new(format!(
                            "script {} returned HTTP {}",
                            fetched.final_url.as_string(),
                            fetched.response.status
                        ))));
                    }
                    document.set_text_content(id, &fetched.response.text());
                }
                _ => {}
            }
        }

        // Images are non-critical: load them after stylesheets and scripts so
        // they cannot consume budget that critical resources need, and turn
        // every failure into a recorded broken image instead of a page error.
        let mut images_loaded = 0usize;
        let mut broken_images = 0usize;
        for id in document.image_elements() {
            let status = self.load_image(&client, &document, id, base_url, &mut resources_loaded);
            if status.is_loaded() {
                images_loaded += 1;
            } else {
                broken_images += 1;
            }
            document.set_image(id, status);
        }

        // Relative links and navigation requests resolve against the document's
        // base URL (the final URL after redirects).
        document.set_base_url(base_url.cloned());

        Ok(LoadedPage {
            document,
            css,
            base_url: base_url.cloned(),
            resources_loaded,
            images_loaded,
            broken_images,
        })
    }

    /// Fetch and decode one `<img>` element. Never returns `Err`: every
    /// failure becomes [`ImageStatus::Failed`] with the URL and reason.
    fn load_image(
        &self,
        client: &Client,
        document: &Document,
        node: NodeId,
        base_url: Option<&Url>,
        resources_loaded: &mut usize,
    ) -> ImageStatus {
        let raw_src = document
            .attribute(node, "src")
            .map(str::trim)
            .filter(|src| !src.is_empty())
            .map(str::to_string);
        let Some(src) = raw_src else {
            return ImageStatus::failed(None, "img element has no src attribute");
        };
        let url = match resolve_reference(base_url, &src) {
            Ok(url) => url,
            Err(error) => return ImageStatus::failed(Some(src), error.to_string()),
        };
        if let Err(error) = ensure_http(&url) {
            return ImageStatus::failed(Some(url.as_string()), error.to_string());
        }
        let url_text = url.as_string();

        // Budget: images beyond the limit are reported broken, while the
        // already-loaded stylesheets/scripts stay intact.
        if *resources_loaded >= self.max_resources {
            return ImageStatus::failed(
                Some(url_text),
                format!(
                    "resource limit of {} reached before image",
                    self.max_resources
                ),
            );
        }
        *resources_loaded += 1;

        // Allow generous room for response headers on top of the image cap;
        // the body itself is checked against max_image_bytes below.
        let wire_limit = self.max_image_bytes.saturating_add(16 * 1024);
        let fetched = match client
            .clone()
            .with_response_limit(wire_limit)
            .get(&url_text)
        {
            Ok(fetched) => fetched,
            Err(error) => {
                return ImageStatus::failed(
                    Some(url_text),
                    format!("image request failed: {error}"),
                )
            }
        };
        // Redirects are followed; record the URL the image finally came from.
        let status_url = fetched.final_url.as_string();
        let response = fetched.response;
        if !(200..300).contains(&response.status) {
            return ImageStatus::failed(
                Some(status_url),
                format!("image returned HTTP {}", response.status),
            );
        }
        if response.body.len() > self.max_image_bytes {
            return ImageStatus::failed(
                Some(status_url),
                format!(
                    "image is {} bytes, over the {}-byte image limit",
                    response.body.len(),
                    self.max_image_bytes
                ),
            );
        }
        match decode_png_with_pixel_limit(&response.body, self.max_image_pixels) {
            Ok(resource) => ImageStatus::loaded(status_url, resource),
            Err(error) => {
                ImageStatus::failed(Some(status_url), format!("image decode failed: {error}"))
            }
        }
    }

    fn count_resource(&self, loaded: &mut usize) -> Result<(), PageError> {
        if *loaded >= self.max_resources {
            return Err(PageError::TooManyResources(self.max_resources));
        }
        *loaded += 1;
        Ok(())
    }
}

fn resolve_reference(base: Option<&Url>, reference: &str) -> Result<Url, PageError> {
    if let Some(scheme) = scheme_of(reference) {
        if scheme != "http" && scheme != "https" {
            return Err(PageError::UnsupportedScheme(scheme.to_string()));
        }
        return Ok(Url::parse(reference)?);
    }
    if reference.contains("://") || reference.starts_with("//") {
        if reference.starts_with("//") {
            let Some(base) = base else {
                return Err(PageError::MissingBase);
            };
            return Ok(base.join(reference)?);
        }
        return Ok(Url::parse(reference)?);
    }
    let Some(base) = base else {
        return Err(PageError::MissingBase);
    };
    Ok(base.join(reference)?)
}

fn ensure_http(url: &Url) -> Result<(), PageError> {
    if url.scheme == "http" || url.scheme == "https" {
        Ok(())
    } else {
        Err(PageError::UnsupportedScheme(url.scheme.clone()))
    }
}

/// Return the lowercased URL scheme when `input` starts with a syntactically
/// valid scheme (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." ) ":"`).
///
/// This also recognizes non-hierarchical references such as `data:` or
/// `javascript:`, which have no `//` and would otherwise be mistaken for
/// relative paths.
fn scheme_of(input: &str) -> Option<String> {
    let input = input.trim();
    let colon = input.find(':')?;
    let scheme = &input[..colon];
    let mut characters = scheme.chars();
    let first = characters.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !characters.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return None;
    }
    Some(scheme.to_ascii_lowercase())
}

/// Parse an absolute document URL and reject non-HTTP(S) schemes before any
/// network work happens.
fn parse_http_url(input: &str) -> Result<Url, PageError> {
    if let Some(scheme) = scheme_of(input) {
        if scheme != "http" && scheme != "https" {
            return Err(PageError::UnsupportedScheme(scheme));
        }
    }
    match Url::parse(input) {
        Ok(url) => {
            if url.scheme == "http" || url.scheme == "https" {
                Ok(url)
            } else {
                Err(PageError::UnsupportedScheme(url.scheme))
            }
        }
        Err(UrlError::UnsupportedScheme(scheme)) => Err(PageError::UnsupportedScheme(scheme)),
        Err(error) => Err(PageError::Url(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::BrowserRuntime;
    use crate::color::Color;
    use crate::style::StyleResolver;
    use crate::test_support::{
        ca_certificate, encode_png_rgba, issue_server_certificate, raw_response,
        raw_response_bytes, server_config, spawn_http_server, spawn_tls_server, trust_for,
        TlsFixture,
    };
    use std::io::{Read, Write};
    use std::net::SocketAddr;
    use std::net::TcpListener;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::mpsc;
    use std::sync::mpsc::Receiver;
    use std::thread;
    use std::thread::JoinHandle;

    fn tls_fixture(dns_names: &[&str], ip_sans: &[IpAddr]) -> TlsFixture {
        let (ca_params, ca_key, ca_der) = ca_certificate("realwor-web page test CA");
        let (chain, key) = issue_server_certificate(&ca_params, &ca_key, dns_names, ip_sans);
        TlsFixture {
            config: server_config(chain, key),
            trust: trust_for(&ca_der),
        }
    }

    /// Minimal plain-HTTP test server: serves `max_requests` requests using
    /// `respond(path)`, records every requested path, then exits.
    fn spawn_http_router<F>(
        max_requests: usize,
        respond: F,
    ) -> (SocketAddr, Receiver<String>, JoinHandle<()>)
    where
        F: Fn(&str) -> Vec<u8> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (paths_tx, paths_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut served = 0usize;
            while served < max_requests && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Accepted sockets may inherit non-blocking mode on
                        // Windows; switch back so the request head is read.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 4096];
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(count) => {
                                    request.extend_from_slice(&buffer[..count]);
                                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let head = String::from_utf8_lossy(&request);
                        let path = head
                            .lines()
                            .next()
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_string();
                        let response = respond(&path);
                        let _ = stream.write_all(&response);
                        let _ = stream.flush();
                        let _ = paths_tx.send(path);
                        served += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        (address, paths_rx, server)
    }

    fn not_found_response() -> Vec<u8> {
        b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found".to_vec()
    }

    fn test_png() -> Vec<u8> {
        // 2x2 RGBA: red, green, blue, white.
        encode_png_rgba(
            2,
            2,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
    }

    #[test]
    fn load_html_extracts_inline_css_and_runs_inline_scripts() {
        let page = PageLoader::default()
            .load_html(
                "<html><head><style>p { color: red; }</style></head>\
                 <body><p id=\"p\">Before</p><script>document.getElementById('p').textContent = 'After';</script></body></html>",
                None,
            )
            .unwrap();
        assert!(page.css.contains("color: red"));
        assert_eq!(page.resources_loaded, 0);
        let mut runtime = BrowserRuntime::new(page.document.clone());
        runtime.run_scripts().unwrap();
        let p = runtime.document.borrow().find_by_id("p").unwrap();
        assert_eq!(runtime.document.borrow().text_content(p), "After");
        let styles = StyleResolver::from_css(&page.css).compute(&runtime.document.borrow());
        let p_style = &styles[&p];
        assert_eq!(p_style.get("color"), Some("red"));
    }

    #[test]
    fn load_url_fetches_external_css_and_script() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut served = 0usize;
            while served < 3 && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 2048];
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(count) => {
                                    request.extend_from_slice(&buffer[..count]);
                                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&request);
                        let path = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .unwrap_or("/");
                        let (content_type, body) = match path {
                            "/index.html" => (
                                "text/html",
                                "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body><div id=\"app\">Before</div><script src=\"app.js\"></script></body></html>",
                            ),
                            "/style.css" => ("text/css", "body { color: red; }"),
                            "/app.js" => (
                                "text/javascript",
                                "document.getElementById('app').textContent = 'After external JS';",
                            ),
                            _ => ("text/plain", "not found"),
                        };
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        served += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            done_tx.send(served).unwrap();
        });

        let page = PageLoader::default()
            .load_url(&format!("http://{address}/index.html"))
            .unwrap();
        let served = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        server.join().unwrap();
        assert_eq!(served, 3);
        assert_eq!(page.resources_loaded, 2);
        assert!(page.css.contains("color: red"));
        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(
            runtime.document.borrow().text_content(app),
            "After external JS"
        );
    }

    #[test]
    fn load_url_fetches_https_document_css_and_script() {
        let fixture = tls_fixture(&["localhost"], &[IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        let (address, requests, server) = spawn_tls_server(
            fixture.config.clone(),
            3,
            Duration::from_secs(5),
            |path| {
                match path {
                "/index.html" => raw_response(
                    "text/html",
                    "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body><div id=\"app\">Before</div><script src=\"app.js\"></script></body></html>",
                ),
                "/style.css" => raw_response("text/css", "body { color: red; }"),
                "/app.js" => raw_response(
                    "text/javascript",
                    "document.getElementById('app').textContent = 'After HTTPS JS';",
                ),
                _ => raw_response("text/plain", "not found"),
            }
            },
        );

        let loader = PageLoader {
            timeout: Duration::from_secs(5),
            trust: fixture.trust.clone(),
            ..PageLoader::default()
        };
        let page = loader
            .load_url(&format!("https://{address}/index.html"))
            .unwrap();
        server.join().unwrap();
        let captured: Vec<_> = requests.try_iter().collect();
        assert_eq!(captured.len(), 3);
        assert!(captured
            .iter()
            .all(|request| request.head.starts_with("GET /")));
        assert_eq!(page.resources_loaded, 2);
        assert!(page.css.contains("color: red"));
        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(
            runtime.document.borrow().text_content(app),
            "After HTTPS JS"
        );
    }

    #[test]
    fn load_url_rejects_https_with_untrusted_certificate() {
        let fixture = tls_fixture(&["localhost"], &[IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        let (address, _requests, server) =
            spawn_tls_server(fixture.config.clone(), 1, Duration::from_secs(3), |_| {
                raw_response("text/plain", "should not be served")
            });

        // The default loader trusts only the bundled Mozilla roots, not the
        // generated test CA.
        let error = PageLoader::default()
            .load_url(&format!("https://{address}/index.html"))
            .unwrap_err();
        server.join().unwrap();
        match error {
            PageError::Http(http) => assert!(
                http.message.contains("TLS certificate verification failed"),
                "unexpected error: {}",
                http.message
            ),
            other => panic!("expected a TLS HTTP error, got {other:?}"),
        }
    }

    #[test]
    fn load_url_reports_unsupported_document_schemes_before_network_io() {
        let loader = PageLoader::default();
        assert_eq!(
            loader.load_url("file:///etc/passwd").unwrap_err(),
            PageError::UnsupportedScheme("file".to_string())
        );
        assert_eq!(
            loader.load_url("data:text/html,hello").unwrap_err(),
            PageError::UnsupportedScheme("data".to_string())
        );
        assert_eq!(
            loader.load_url("about:blank").unwrap_err(),
            PageError::UnsupportedScheme("about".to_string())
        );
        // Relative or malformed input is still reported through the URL layer.
        assert!(matches!(
            loader.load_url("example.com/page").unwrap_err(),
            PageError::Url(_)
        ));
    }

    #[test]
    fn load_html_reports_unsupported_resource_schemes() {
        let error = PageLoader::default()
            .load_html(
                "<html><head><link rel=\"stylesheet\" href=\"data:text/css,body{color:red}\"></head></html>",
                None,
            )
            .unwrap_err();
        assert_eq!(error, PageError::UnsupportedScheme("data".to_string()));

        let base = Url::parse("https://example.com/page.html").unwrap();
        let error = PageLoader::default()
            .load_html(
                "<html><body><script src=\"file:///tmp/app.js\"></script></body></html>",
                Some(&base),
            )
            .unwrap_err();
        assert_eq!(error, PageError::UnsupportedScheme("file".to_string()));

        let error = PageLoader::default()
            .load_html(
                "<html><body><script src=\"javascript:alert(1)\"></script></body></html>",
                None,
            )
            .unwrap_err();
        assert_eq!(
            error,
            PageError::UnsupportedScheme("javascript".to_string())
        );

        // A plain relative reference without a base URL is still a base error,
        // not a scheme error.
        let error = PageLoader::default()
            .load_html(
                "<html><head><link rel=\"stylesheet\" href=\"style.css\"></head></html>",
                None,
            )
            .unwrap_err();
        assert_eq!(error, PageError::MissingBase);
    }

    #[test]
    fn load_url_fetches_images_and_keeps_css_and_scripts_working() {
        let png = test_png();
        let (address, paths, server) = spawn_http_router(4, move |path| {
            match path {
            "/index.html" => raw_response(
                "text/html",
                "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
                 <body><div id=\"app\">Before</div><img id=\"logo\" src=\"pixel.png\" alt=\"Pixel\">\
                 <script src=\"app.js\"></script></body></html>",
            ),
            "/style.css" => raw_response("text/css", "body { color: red; }"),
            "/app.js" => raw_response(
                "text/javascript",
                "document.getElementById('app').textContent = 'After image page JS';",
            ),
            "/pixel.png" => raw_response_bytes("image/png", &png),
            _ => not_found_response(),
        }
        });

        let page = PageLoader::default()
            .load_url(&format!("http://{address}/index.html"))
            .unwrap();
        let captured: Vec<String> = paths.try_iter().collect();
        server.join().unwrap();
        assert_eq!(
            captured,
            vec!["/index.html", "/style.css", "/app.js", "/pixel.png"],
            "stylesheets/scripts load before images, images load in document order"
        );
        assert_eq!(page.resources_loaded, 3); // stylesheet + script + image
        assert_eq!(page.images_loaded, 1);
        assert_eq!(page.broken_images, 0);
        assert!(page.css.contains("color: red"));

        let logo = page.document.find_by_id("logo").unwrap();
        let status = page.document.image(logo).expect("image status recorded");
        let resource = status.resource().expect("PNG decoded");
        assert_eq!((resource.width(), resource.height()), (2, 2));
        assert_eq!(resource.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
        assert_eq!(resource.pixel(1, 0), Some(Color::rgb(0, 255, 0)));
        assert_eq!(resource.pixel(0, 1), Some(Color::rgb(0, 0, 255)));
        assert_eq!(
            status.url(),
            Some(format!("http://{address}/pixel.png").as_str())
        );

        // The external script still runs on the page that carries the image.
        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(
            runtime.document.borrow().text_content(app),
            "After image page JS"
        );
    }

    #[test]
    fn load_url_fetches_https_images_through_the_trust_store() {
        let fixture = tls_fixture(&["localhost"], &[IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        let png = test_png();
        let (address, requests, server) = spawn_tls_server(
            fixture.config.clone(),
            2,
            Duration::from_secs(5),
            move |path| {
                match path {
                "/index.html" => raw_response(
                    "text/html",
                    "<!doctype html><html><body><img id=\"pic\" src=\"pixel.png\" alt=\"Pixel\"></body></html>",
                ),
                "/pixel.png" => raw_response_bytes("image/png", &png),
                _ => not_found_response(),
            }
            },
        );

        let loader = PageLoader {
            timeout: Duration::from_secs(5),
            trust: fixture.trust.clone(),
            ..PageLoader::default()
        };
        let page = loader
            .load_url(&format!("https://{address}/index.html"))
            .unwrap();
        server.join().unwrap();
        let captured: Vec<_> = requests.try_iter().collect();
        assert_eq!(captured.len(), 2);
        assert_eq!(page.resources_loaded, 1);
        assert_eq!(page.images_loaded, 1);
        assert_eq!(page.broken_images, 0);
        let pic = page.document.find_by_id("pic").unwrap();
        assert!(page.document.image(pic).unwrap().is_loaded());
    }

    #[test]
    fn broken_images_are_recorded_without_failing_the_page() {
        let (address, _paths, server) = spawn_http_router(5, move |path| match path {
            "/index.html" => raw_response(
                "text/html",
                "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
                 <body><div id=\"app\">Before</div>\
                 <img id=\"missing\" src=\"missing.png\" alt=\"Missing\">\
                 <img id=\"garbage\" src=\"garbage.png\" alt=\"Garbage\">\
                 <script src=\"app.js\"></script></body></html>",
            ),
            "/style.css" => raw_response("text/css", "body { color: red; }"),
            "/app.js" => raw_response(
                "text/javascript",
                "document.getElementById('app').textContent = 'Still runs';",
            ),
            "/garbage.png" => raw_response_bytes("image/png", b"this is not a png"),
            "/missing.png" => not_found_response(),
            _ => not_found_response(),
        });

        let page = PageLoader::default()
            .load_url(&format!("http://{address}/index.html"))
            .unwrap();
        server.join().unwrap();
        assert_eq!(page.resources_loaded, 4); // stylesheet + script + 2 image requests
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 2);
        assert!(page.css.contains("color: red"));

        let missing = page.document.find_by_id("missing").unwrap();
        let missing_status = page.document.image(missing).unwrap();
        assert!(!missing_status.is_loaded());
        let failure = missing_status.failure().unwrap();
        assert!(
            failure.reason.contains("HTTP 404"),
            "unexpected failure: {failure:?}"
        );
        assert_eq!(
            failure.url.as_deref(),
            Some(format!("http://{address}/missing.png").as_str())
        );

        let garbage = page.document.find_by_id("garbage").unwrap();
        let garbage_status = page.document.image(garbage).unwrap();
        assert!(!garbage_status.is_loaded());
        let failure = garbage_status.failure().unwrap();
        assert!(
            failure.reason.contains("image decode failed"),
            "unexpected failure: {failure:?}"
        );

        // Load failures do not stop the page's script or CSS.
        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(runtime.document.borrow().text_content(app), "Still runs");

        let styles = StyleResolver::from_css(&page.css).compute(&runtime.document.borrow());
        assert_eq!(styles[&app].get("color"), Some("red"));
    }

    #[test]
    fn image_requests_respect_the_resource_limit_without_starving_scripts() {
        let (address, paths, server) = spawn_http_router(3, move |path| match path {
            "/index.html" => raw_response(
                "text/html",
                "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
                 <body><img id=\"a\" src=\"a.png\" alt=\"A\"><img id=\"b\" src=\"b.png\" alt=\"B\">\
                 <div id=\"app\">Before</div><script src=\"app.js\"></script></body></html>",
            ),
            "/style.css" => raw_response("text/css", "body { color: red; }"),
            "/app.js" => raw_response(
                "text/javascript",
                "document.getElementById('app').textContent = 'Script survived';",
            ),
            _ => not_found_response(),
        });

        let loader = PageLoader {
            max_resources: 2,
            ..PageLoader::default()
        };
        let page = loader
            .load_url(&format!("http://{address}/index.html"))
            .unwrap();
        let captured: Vec<String> = paths.try_iter().collect();
        server.join().unwrap();
        assert_eq!(captured, vec!["/index.html", "/style.css", "/app.js"]);
        assert_eq!(page.resources_loaded, 2);
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 2);
        for id in ["a", "b"] {
            let node = page.document.find_by_id(id).unwrap();
            let status = page.document.image(node).unwrap();
            let failure = status.failure().unwrap();
            assert!(
                failure.reason.contains("resource limit of 2"),
                "unexpected failure: {failure:?}"
            );
        }

        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(
            runtime.document.borrow().text_content(app),
            "Script survived"
        );
    }

    #[test]
    fn image_byte_and_pixel_limits_are_enforced() {
        let png = test_png();
        let (address, _paths, server) = spawn_http_router(6, move |path| {
            match path {
            "/bytes.html" => raw_response(
                "text/html",
                "<!doctype html><html><body><img id=\"pic\" src=\"pixel.png\" alt=\"P\"></body></html>",
            ),
            "/pixels.html" => raw_response(
                "text/html",
                "<!doctype html><html><body><img id=\"pic\" src=\"pixel.png\" alt=\"P\"></body></html>",
            ),
            "/huge.html" => raw_response(
                "text/html",
                "<!doctype html><html><body><img id=\"pic\" src=\"huge.png\" alt=\"P\"></body></html>",
            ),
            "/pixel.png" => raw_response_bytes("image/png", &png),
            "/huge.png" => raw_response_bytes("image/png", &vec![b'x'; 64 * 1024]),
            _ => not_found_response(),
        }
        });

        let byte_limited = PageLoader {
            max_image_bytes: 10,
            ..PageLoader::default()
        };
        let page = byte_limited
            .load_url(&format!("http://{address}/bytes.html"))
            .unwrap();
        assert_eq!(page.resources_loaded, 1);
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 1);
        let pic = page.document.find_by_id("pic").unwrap();
        let failure = page.document.image(pic).unwrap().failure().unwrap();
        assert!(
            failure.reason.contains("10-byte image limit"),
            "unexpected failure: {failure:?}"
        );

        let pixel_limited = PageLoader {
            max_image_pixels: 3,
            ..PageLoader::default()
        };
        let page = pixel_limited
            .load_url(&format!("http://{address}/pixels.html"))
            .unwrap();
        assert_eq!(page.resources_loaded, 1);
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 1);
        let pic = page.document.find_by_id("pic").unwrap();
        let failure = page.document.image(pic).unwrap().failure().unwrap();
        assert!(
            failure.reason.contains("over the 3-pixel limit"),
            "unexpected failure: {failure:?}"
        );

        // A body over the image cap is cut off while reading the socket, so
        // it never reaches the PNG decoder.
        let page = byte_limited
            .load_url(&format!("http://{address}/huge.html"))
            .unwrap();
        server.join().unwrap();
        assert_eq!(page.resources_loaded, 1);
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 1);
        let pic = page.document.find_by_id("pic").unwrap();
        let failure = page.document.image(pic).unwrap().failure().unwrap();
        assert!(
            failure.reason.contains("response limit"),
            "unexpected failure: {failure:?}"
        );
    }

    #[test]
    fn load_html_records_broken_images_for_bad_or_missing_references() {
        let html = "<html><body>\
            <img id=\"no-src\" alt=\"No source\">\
            <img id=\"file\" src=\"file:///tmp/a.png\" alt=\"File\">\
            <img id=\"data\" src=\"data:image/png;base64,AAAA\" alt=\"Data\">\
            <img id=\"relative\" src=\"relative.png\" alt=\"Relative\">\
            </body></html>";
        let page = PageLoader::default().load_html(html, None).unwrap();
        assert_eq!(page.resources_loaded, 0);
        assert_eq!(page.images_loaded, 0);
        assert_eq!(page.broken_images, 4);
        for (id, needle) in [
            ("no-src", "no src attribute"),
            ("file", "unsupported URL scheme 'file'"),
            ("data", "unsupported URL scheme 'data'"),
            ("relative", "relative resource URL needs a base URL"),
        ] {
            let node = page.document.find_by_id(id).unwrap();
            let status = page.document.image(node).unwrap();
            assert!(!status.is_loaded(), "{id} should be broken");
            let failure = status.failure().unwrap();
            assert!(
                failure.reason.contains(needle),
                "{id}: unexpected failure {failure:?}"
            );
        }
    }

    // ---- browser-style loading: redirects, cookies, content encoding ----

    #[test]
    fn page_loader_and_http_client_remain_send_and_sync() {
        // Adding the shared cookie jar must not cost the loader its auto
        // traits: callers may still move a loader across threads.
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PageLoader>();
        assert_send_sync::<Client>();
        assert_send_sync::<crate::net::ClientResponse>();
        assert_send_sync::<crate::cookies::CookieJar>();
    }

    fn request_cookie(head: &str) -> Option<String> {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("cookie")
                .then(|| value.trim().to_string())
        })
    }

    fn response_with_cookie(content_type: &str, set_cookie: &str, body: &str) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nSet-Cookie: {set_cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body.as_bytes());
        response
    }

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

    fn encoded_response(content_type: &str, encoding: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Encoding: {encoding}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    #[test]
    fn load_url_follows_redirects_and_shares_cookies_across_resources() {
        let png = test_png();
        let png_for_server = png.clone();
        let html = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
                    <body><div id=\"app\">Before</div>\
                    <img id=\"logo\" src=\"pixel-redirect.png\" alt=\"Pixel\">\
                    <script src=\"app.js\"></script></body></html>";
        let (address, requests, server) = spawn_http_server(
            6,
            Duration::from_secs(5),
            move |request| {
                match request.path.as_str() {
                    // Document redirect: relative resources must resolve against
                    // the final URL (/app/index.html), not /start.
                    "/start" => format!(
                        "HTTP/1.1 302 Found\r\nLocation: /app/index.html\r\nSet-Cookie: hop=1; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .into_bytes(),
                    "/app/index.html" => {
                        response_with_cookie("text/html", "doc=1; Path=/", html)
                    }
                    "/app/style.css" => response_with_cookie(
                        "text/css",
                        "css=1; Path=/",
                        "body { color: red; }",
                    ),
                    // The script body reports the Cookie header its own request
                    // carried, proving cross-resource cookie sharing.
                    "/app/app.js" => {
                        let cookie = request_cookie(&request.head)
                            .unwrap_or_else(|| "none".to_string());
                        raw_response(
                            "text/javascript",
                            &format!(
                                "document.getElementById('app').textContent = 'script-cookie={cookie}';"
                            ),
                        )
                    }
                    "/app/pixel-redirect.png" => {
                        b"HTTP/1.1 302 Found\r\nLocation: /app/pixel.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    "/app/pixel.png" => raw_response_bytes("image/png", &png_for_server),
                    _ => not_found_response(),
                }
            },
        );

        let loader = PageLoader::default();
        let page = loader.load_url(&format!("http://{address}/start")).unwrap();
        // The final document URL after the redirect is the base URL.
        assert_eq!(
            page.base_url.as_ref().map(Url::as_string),
            Some(format!("http://{address}/app/index.html"))
        );
        assert_eq!(page.resources_loaded, 3); // stylesheet + script + image
        assert_eq!(page.css.trim(), "body { color: red; }");
        assert_eq!(page.images_loaded, 1);
        assert_eq!(page.broken_images, 0);

        // The image followed its redirect; the recorded URL is the final one.
        let logo = page.document.find_by_id("logo").unwrap();
        let status = page.document.image(logo).unwrap();
        assert!(status.is_loaded());
        assert_eq!(
            status.url(),
            Some(format!("http://{address}/app/pixel.png").as_str())
        );

        // The script ran with the Cookie header sent to the script request.
        let mut runtime = BrowserRuntime::new(page.document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(
            runtime.document.borrow().text_content(app),
            "script-cookie=hop=1; doc=1; css=1"
        );

        let captured: Vec<_> = (0..6)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        server.join().unwrap();
        let paths: Vec<&str> = captured
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "/start",
                "/app/index.html",
                "/app/style.css",
                "/app/app.js",
                "/app/pixel-redirect.png",
                "/app/pixel.png"
            ]
        );
        assert!(request_cookie(&captured[0].head).is_none());
        assert_eq!(request_cookie(&captured[1].head).as_deref(), Some("hop=1"));
        assert_eq!(
            request_cookie(&captured[2].head).as_deref(),
            Some("hop=1; doc=1")
        );
        assert_eq!(
            request_cookie(&captured[3].head).as_deref(),
            Some("hop=1; doc=1; css=1")
        );
        assert_eq!(
            request_cookie(&captured[4].head).as_deref(),
            Some("hop=1; doc=1; css=1")
        );
        assert_eq!(
            request_cookie(&captured[5].head).as_deref(),
            Some("hop=1; doc=1; css=1")
        );

        // The loader's jar can be handed to a runtime for later fetch calls.
        let jar = loader.cookies.lock().unwrap();
        let names: Vec<&str> = jar
            .cookies()
            .iter()
            .map(|cookie| cookie.name.as_str())
            .collect();
        assert_eq!(names, vec!["hop", "doc", "css"]);
        drop(jar);
    }

    #[test]
    fn load_url_reports_redirect_loops_and_exceeded_redirect_limits() {
        let (address, _requests, server) = spawn_http_server(
            4,
            Duration::from_secs(5),
            |request| {
                match request.path.as_str() {
                "/loop-a" => b"HTTP/1.1 302 Found\r\nLocation: /loop-b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                "/loop-b" => b"HTTP/1.1 302 Found\r\nLocation: /loop-a\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                "/one" => b"HTTP/1.1 302 Found\r\nLocation: /two\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                "/two" => b"HTTP/1.1 302 Found\r\nLocation: /three\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                _ => not_found_response(),
            }
            },
        );

        let error = PageLoader::default()
            .load_url(&format!("http://{address}/loop-a"))
            .unwrap_err();
        match error {
            PageError::Http(http) => assert!(
                http.message.contains("redirect loop"),
                "unexpected error: {}",
                http.message
            ),
            other => panic!("expected a redirect loop HTTP error, got {other:?}"),
        }

        let limited = PageLoader {
            max_redirects: 1,
            ..PageLoader::default()
        };
        let error = limited
            .load_url(&format!("http://{address}/one"))
            .unwrap_err();
        match error {
            PageError::Http(http) => assert!(
                http.message.contains("too many redirects") && http.message.contains("limit 1"),
                "unexpected error: {}",
                http.message
            ),
            other => panic!("expected a redirect limit HTTP error, got {other:?}"),
        }
        server.join().unwrap();
    }

    #[test]
    fn load_url_decodes_gzip_document_and_deflate_stylesheet() {
        let html = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"style.css\"></head>\
                    <body><p id=\"x\">Compressed page</p></body></html>";
        let html_gzip = gzip_encode(html.as_bytes());
        let css = "p { color: blue; }";
        let css_deflate = zlib_encode(css.as_bytes());
        let (address, _requests, server) =
            spawn_http_server(2, Duration::from_secs(5), move |request| {
                match request.path.as_str() {
                    "/index.html" => encoded_response("text/html", "gzip", &html_gzip),
                    "/style.css" => encoded_response("text/css", "deflate", &css_deflate),
                    _ => not_found_response(),
                }
            });

        let page = PageLoader::default()
            .load_url(&format!("http://{address}/index.html"))
            .unwrap();
        server.join().unwrap();
        assert_eq!(page.resources_loaded, 1);
        assert_eq!(page.css.trim(), css);
        assert_eq!(
            page.base_url.as_ref().map(Url::as_string),
            Some(format!("http://{address}/index.html"))
        );
        let x = page.document.find_by_id("x").unwrap();
        assert_eq!(page.document.text_content(x), "Compressed page");
    }

    #[test]
    fn load_link_rejects_unresolvable_targets_before_network_io() {
        let loader = PageLoader::default();
        assert_eq!(
            loader.load_link(None, "relative.html").unwrap_err(),
            PageError::MissingBase
        );
        assert_eq!(
            loader
                .load_link(None, "mailto:ada@example.com")
                .unwrap_err(),
            PageError::UnsupportedScheme("mailto".to_string())
        );
        assert_eq!(
            loader.load_link(None, "javascript:alert(1)").unwrap_err(),
            PageError::UnsupportedScheme("javascript".to_string())
        );
        assert_eq!(
            loader
                .load_link(None, "ftp://example.com/file")
                .unwrap_err(),
            PageError::UnsupportedScheme("ftp".to_string())
        );
    }

    #[test]
    fn load_link_follows_https_redirects_and_resolves_relative_links_against_the_final_url() {
        let fixture = tls_fixture(&["localhost"], &[IpAddr::V4(Ipv4Addr::LOCALHOST)]);
        let (address, requests, server) = spawn_tls_server(
            fixture.config.clone(),
            3,
            Duration::from_secs(30),
            |path| {
                match path {
                "/start" => b"HTTP/1.1 302 Found\r\nLocation: /dir/page.html?from=1\r\nSet-Cookie: nav=1; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                "/dir/page.html?from=1" => raw_response(
                    "text/html",
                    "<body><a id=\"next\" href=\"next.html\">Next</a></body>",
                ),
                "/dir/next.html" => raw_response(
                    "text/html",
                    "<body><p id=\"here\">arrived</p></body>",
                ),
                _ => raw_response("text/plain", "not found"),
            }
            },
        );
        let loader = PageLoader {
            timeout: Duration::from_secs(10),
            trust: fixture.trust.clone(),
            ..PageLoader::default()
        };

        // An absolute target ignores the supplied base and redirects over HTTPS.
        let page = loader
            .load_link(
                Some(&Url::parse("http://ignored.example/").unwrap()),
                &format!("https://localhost:{}/start", address.port()),
            )
            .unwrap();
        let expected_base = format!("https://localhost:{}/dir/page.html?from=1", address.port());
        assert_eq!(
            page.base_url.as_ref().map(Url::as_string),
            Some(expected_base.clone())
        );
        assert_eq!(
            page.document.base_url().map(Url::as_string),
            Some(expected_base)
        );
        let links = page.document.links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].href, "next.html");
        assert_eq!(
            links[0].url().map(str::to_string),
            Some(format!(
                "https://localhost:{}/dir/next.html",
                address.port()
            ))
        );

        // The relative href loads through the same loader and its cookie jar.
        let linked = loader
            .load_link(page.base_url.as_ref(), &links[0].href)
            .unwrap();
        let here = linked.document.find_by_id("here").unwrap();
        assert_eq!(linked.document.text_content(here), "arrived");
        assert_eq!(
            linked.base_url.as_ref().map(Url::as_string),
            Some(format!(
                "https://localhost:{}/dir/next.html",
                address.port()
            ))
        );

        server.join().unwrap();
        let captured: Vec<_> = requests.try_iter().collect();
        let paths: Vec<&str> = captured
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec!["/start", "/dir/page.html?from=1", "/dir/next.html"]
        );
        assert!(captured[1]
            .head
            .to_ascii_lowercase()
            .contains("cookie: nav=1"));
    }
}
