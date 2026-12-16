//! Shared helpers for the plugin/updater integration and view tests.
//!
//! Everything is local to the test process: temporary directories under the
//! OS temp dir and a loopback HTTP server bound to `127.0.0.1:0`. No external
//! network access is used.

#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use realwor_plugins::Manifest;

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temporary directory removed best-effort on drop.
pub struct TestDir {
    pub path: PathBuf,
}

impl TestDir {
    pub fn new(name: &str) -> Self {
        let counter = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "realwor-ui-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test directory");
        Self { path }
    }

    /// Data directory passed to `AppState::open` (created by the app).
    pub fn data_dir(&self) -> PathBuf {
        self.path.join("data")
    }

    /// Existing workspace directory (required by the permission policy).
    pub fn workspace(&self) -> PathBuf {
        let path = self.path.join("workspace");
        fs::create_dir_all(&path).expect("create test workspace");
        path
    }

    /// Existing subdirectory of the test root.
    pub fn child(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::create_dir_all(&path).expect("create test child directory");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Minimal core-wasm header. It is valid as module bytes for the registry
/// (which does not compile at install time) but has no Realwor plugin exports,
/// so nothing here pretends it can execute as a plugin.
pub const DUMMY_WASM: &[u8] = b"\0asm\x01\0\0\0";

/// Write a plugin source directory with a valid unsigned manifest and the
/// dummy entry module. `capabilities` must use manifest wire names
/// (`log`, `workspace.read`).
pub fn write_plugin_source(dir: &Path, id: &str, name: &str, version: &str, capabilities: &[&str]) {
    fs::create_dir_all(dir).expect("create plugin source dir");
    let manifest = serde_json::json!({
        "id": id,
        "name": name,
        "version": version,
        "description": format!("{name} fixture used by UI tests"),
        "entry": "plugin.wasm",
        "capabilities": capabilities,
    });
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write plugin.json");
    fs::write(dir.join("plugin.wasm"), DUMMY_WASM).expect("write plugin.wasm");
}

/// Real WAT fixtures for the execution tests.
pub const GREETER_WAT: &str = include_str!("../fixtures/greeter.wat");
pub const SPIN_WAT: &str = include_str!("../fixtures/spin.wat");
pub const TRAP_WAT: &str = include_str!("../fixtures/trap.wat");

fn plugin_source_manifest(
    id: &str,
    name: &str,
    version: &str,
    capabilities: &[&str],
) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "name": name,
        "version": version,
        "description": format!("{name} fixture used by UI tests"),
        "entry": "plugin.wasm",
        "capabilities": capabilities,
    })
}

fn write_source_dir(dir: &Path, manifest: &serde_json::Value, wat_source: &str) {
    fs::create_dir_all(dir).expect("create plugin source dir");
    let wasm = wat::parse_str(wat_source).expect("WAT fixture must assemble");
    fs::write(dir.join("plugin.wasm"), wasm).expect("write plugin.wasm");
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(manifest).expect("serialize manifest"),
    )
    .expect("write plugin.json");
}

/// Write an unsigned plugin source whose entry is a real core-wasm module
/// assembled from `wat_source` (`GREETER_WAT`, `SPIN_WAT`, `TRAP_WAT`).
pub fn write_wat_plugin_source(
    dir: &Path,
    id: &str,
    name: &str,
    version: &str,
    capabilities: &[&str],
    wat_source: &str,
) {
    let manifest = plugin_source_manifest(id, name, version, capabilities);
    write_source_dir(dir, &manifest, wat_source);
}

/// Write a plugin source signed with the deterministic test key `signing_key`
/// under `key_id`. The manifest is signed through `realwor_plugins::Manifest`
/// and its canonical signing bytes, exactly like a release plugin.
pub fn write_signed_wat_plugin_source(
    dir: &Path,
    id: &str,
    name: &str,
    version: &str,
    capabilities: &[&str],
    wat_source: &str,
    key_id: &str,
    signing_key: &SigningKey,
) {
    let unsigned = plugin_source_manifest(id, name, version, capabilities);
    let mut manifest =
        Manifest::from_json(&unsigned.to_string()).expect("test manifest must validate");
    manifest
        .sign(key_id, signing_key)
        .expect("sign test manifest");
    let signed = serde_json::to_value(&manifest).expect("serialize signed manifest");
    write_source_dir(dir, &signed, wat_source);
}

/// Hex-encoded Ed25519 public key for a test signing key.
pub fn verifying_key_hex(key: &SigningKey) -> String {
    key.verifying_key()
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Configuration for [`UpdateServer`].
pub struct UpdateServerConfig {
    /// Version advertised by the manifest.
    pub version: String,
    /// Target string the single asset is published for.
    pub target: String,
    /// Release notes.
    pub notes: String,
    /// Artifact bytes served at `/artifact.bin`.
    pub payload: Vec<u8>,
    /// Force a wrong SHA-256 in the manifest (must be 64 hex characters).
    pub sha256_override: Option<String>,
}

/// Loopback HTTP server serving `/manifest.json` and `/artifact.bin`.
pub struct UpdateServer {
    pub base_url: String,
    pub manifest_url: String,
    pub version: String,
    pub payload: Vec<u8>,
    pub requests: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl UpdateServer {
    pub fn start(config: UpdateServerConfig) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
        listener
            .set_nonblocking(true)
            .expect("set listener nonblocking");
        let address = listener.local_addr().expect("listener address");
        let base_url = format!("http://{address}");
        let sha256 = config
            .sha256_override
            .clone()
            .unwrap_or_else(|| realwor_updater::sha256_hex(&config.payload));
        let manifest = serde_json::json!({
            "version": config.version,
            "channel": "test",
            "notes": config.notes,
            "assets": [{
                "target": config.target,
                "url": format!("{base_url}/artifact.bin"),
                "sha256": sha256,
                "size": config.payload.len(),
            }],
        });
        let manifest_body = serde_json::to_vec(&manifest).expect("serialize test manifest");
        let payload = config.payload.clone();
        let payload_for_thread = payload.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(AtomicU64::new(0));
        let stop_thread = stop.clone();
        let requests_thread = requests.clone();

        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Accepted sockets can inherit the listener's nonblocking
                        // mode (observed on Windows); serve this connection in
                        // blocking mode so a request split across reads works.
                        let _ = stream.set_nonblocking(false);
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
                        let path = String::from_utf8_lossy(&request)
                            .lines()
                            .next()
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_owned();
                        let (status, body): (&str, &[u8]) = if path == "/manifest.json" {
                            ("200 OK", manifest_body.as_slice())
                        } else if path == "/artifact.bin" {
                            ("200 OK", payload_for_thread.as_slice())
                        } else {
                            ("404 Not Found", b"not found".as_slice())
                        };
                        let response = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                        requests_thread.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            manifest_url: format!("{base_url}/manifest.json"),
            base_url,
            version: config.version,
            payload,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    pub fn request_count(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }
}

impl Drop for UpdateServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// One request seen by [`BrowserServer`].
#[derive(Debug, Clone)]
pub struct BrowserRequest {
    /// Request target as sent by the client (`/path?query`).
    pub path: String,
    /// The `Cookie` request header, when present.
    pub cookie: Option<String>,
    /// Raw request head (request line + headers).
    pub head: String,
}

/// Loopback HTTP/1.1 server for browser navigation tests.
///
/// It serves one request per connection (the page loaders close connections),
/// lets the test supply the raw response bytes for each request, and records
/// every request (path and `Cookie` header) for assertions. It stops and joins
/// its accept loop on drop.
pub struct BrowserServer {
    /// Base URL such as `http://127.0.0.1:12345`.
    pub base_url: String,
    requests: Arc<Mutex<Vec<BrowserRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl BrowserServer {
    /// Start a server whose responses come from `respond`.
    pub fn start<F>(respond: F) -> Self
    where
        F: Fn(&BrowserRequest) -> Vec<u8> + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind browser test server");
        listener
            .set_nonblocking(true)
            .expect("set browser test listener nonblocking");
        let address = listener
            .local_addr()
            .expect("browser test listener address");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_requests = requests.clone();
        let thread_stop = stop.clone();
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Accepted sockets can inherit nonblocking mode on
                        // Windows; serve this connection in blocking mode.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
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
                        if request.is_empty() {
                            continue;
                        }
                        let head = String::from_utf8_lossy(&request).into_owned();
                        let path = head
                            .lines()
                            .next()
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_owned();
                        let cookie = head.lines().find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("cookie") {
                                Some(value.trim().to_owned())
                            } else {
                                None
                            }
                        });
                        let captured = BrowserRequest { path, cookie, head };
                        let response = respond(&captured);
                        let _ = stream.write_all(&response);
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        thread_requests
                            .lock()
                            .expect("lock browser test requests")
                            .push(captured);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://{address}"),
            requests,
            stop,
            handle: Some(handle),
        }
    }

    /// Absolute URL for a path on this server.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    /// Snapshot of every request seen so far.
    pub fn requests(&self) -> Vec<BrowserRequest> {
        self.requests
            .lock()
            .expect("lock browser test requests")
            .clone()
    }

    /// Requested paths in arrival order.
    pub fn paths(&self) -> Vec<String> {
        self.requests()
            .into_iter()
            .map(|request| request.path)
            .collect()
    }

    /// How many requests were made for `path`.
    pub fn request_count(&self, path: &str) -> usize {
        self.requests()
            .iter()
            .filter(|request| request.path == path)
            .count()
    }

    /// The `Cookie` header sent with the most recent request for `path`.
    pub fn cookie_for(&self, path: &str) -> Option<String> {
        self.requests()
            .into_iter()
            .rev()
            .find(|request| request.path == path)
            .and_then(|request| request.cookie)
    }
}

impl Drop for BrowserServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Raw HTTP/1.1 response with the given status, content type, extra headers
/// and text body.
pub fn http_response(
    status: &str,
    content_type: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Vec<u8> {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str("\r\n");
    let mut bytes = response.into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

/// A `200 OK` HTML response (UTF-8) with no extra headers.
pub fn html_response(body: &str) -> Vec<u8> {
    http_response("200 OK", "text/html; charset=utf-8", &[], body)
}
