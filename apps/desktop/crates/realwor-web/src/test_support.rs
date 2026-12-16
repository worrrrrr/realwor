//! Test-only TLS fixtures: a self-contained certificate authority and an
//! in-process HTTPS server built from `rcgen` + `rustls`'s server side.
//!
//! This module is compiled only for `cargo test`; production builds never
//! include `rcgen`.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::ServerConnection;
use rustls::{ServerConfig, StreamOwned};

use crate::net::{ring_provider, TrustStore};

/// A test CA plus a server configuration and the matching trust store.
pub(crate) struct TlsFixture {
    pub(crate) config: Arc<ServerConfig>,
    pub(crate) trust: TrustStore,
}

/// Generate a self-signed CA certificate. Returns the parameters, key and DER.
pub(crate) fn ca_certificate(
    common_name: &str,
) -> (CertificateParams, KeyPair, CertificateDer<'static>) {
    let key = KeyPair::generate().expect("generate CA key");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("CA params");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
        .distinguished_name
        .push(DnType::CommonName, common_name.to_string());
    let certificate = params.self_signed(&key).expect("sign CA certificate");
    (params, key, certificate.der().clone())
}

/// Issue an end-entity server certificate signed by the given CA.
///
/// The returned chain contains only the leaf certificate; clients must trust
/// the CA. The private key is PKCS#8 DER.
pub(crate) fn issue_server_certificate(
    ca_params: &CertificateParams,
    ca_key: &KeyPair,
    dns_names: &[&str],
    ip_addresses: &[IpAddr],
) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
    let key = KeyPair::generate().expect("generate server key");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("server params");
    for name in dns_names {
        params
            .subject_alt_names
            .push(SanType::DnsName((*name).try_into().expect("valid DNS SAN")));
    }
    for ip in ip_addresses {
        params.subject_alt_names.push(SanType::IpAddress(*ip));
    }
    params.is_ca = IsCa::NoCa;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params
        .distinguished_name
        .push(DnType::CommonName, "realwor-web test server".to_string());

    let issuer = Issuer::from_params(ca_params, ca_key);
    let certificate = params
        .signed_by(&key, &issuer)
        .expect("sign server certificate");
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    (vec![certificate.der().clone()], key_der)
}

/// Build a rustls server configuration that uses the `ring` provider.
pub(crate) fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Arc<ServerConfig> {
    let config = ServerConfig::builder_with_provider(ring_provider())
        .with_safe_default_protocol_versions()
        .expect("test server protocol versions")
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .expect("test server certificate");
    Arc::new(config)
}

/// Build a trust store containing exactly the given CA certificate.
pub(crate) fn trust_for(ca_der: &CertificateDer<'static>) -> TrustStore {
    TrustStore::from_der([ca_der.as_ref().to_vec()]).expect("test CA trust store")
}

/// A request seen by the test TLS server.
#[derive(Debug, Clone)]
pub(crate) struct CapturedRequest {
    /// Raw request head (the part before the body).
    pub(crate) head: String,
    pub(crate) path: String,
    /// SNI value sent by the client, if any.
    pub(crate) sni: Option<String>,
}

/// Start a local HTTPS server on `127.0.0.1` with an ephemeral port.
///
/// The server accepts up to `max_connections` TCP connections within
/// `accept_deadline`, performs the TLS handshake with `config`, reads one HTTP
/// request head per connection, writes the bytes returned by `respond(path)`
/// and closes the TLS connection with `close_notify`. Failed handshakes (for
/// example a client that rejects the certificate) still consume a connection
/// slot but produce no [`CapturedRequest`].
pub(crate) fn spawn_tls_server<F>(
    config: Arc<ServerConfig>,
    max_connections: usize,
    accept_deadline: Duration,
    respond: F,
) -> (SocketAddr, Receiver<CapturedRequest>, JoinHandle<()>)
where
    F: Fn(&str) -> Vec<u8> + Send + 'static,
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind test TLS server");
    listener
        .set_nonblocking(true)
        .expect("nonblocking test listener");
    let address = listener.local_addr().expect("test server address");
    let (sender, receiver) = mpsc::channel();

    let handle = thread::spawn(move || {
        let deadline = Instant::now() + accept_deadline;
        let mut accepted = 0usize;
        while accepted < max_connections && Instant::now() < deadline {
            let (tcp, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(_) => break,
            };
            accepted += 1;
            // A non-blocking listener hands out sockets that inherit the
            // non-blocking flag on Windows; switch the accepted stream back to
            // blocking mode for the TLS handshake and HTTP exchange.
            let _ = tcp.set_nonblocking(false);
            let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = tcp.set_write_timeout(Some(Duration::from_secs(2)));
            let Ok(connection) = ServerConnection::new(config.clone()) else {
                continue;
            };
            let mut stream = StreamOwned::new(connection, tcp);

            let mut head = Vec::new();
            let mut buffer = [0u8; 2048];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        head.extend_from_slice(&buffer[..count]);
                        if head.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    // Handshake failure (for example the client rejected the
                    // certificate) or socket timeout: nothing to respond to.
                    Err(_) => break,
                }
            }
            if head.is_empty() {
                continue;
            }

            let sni = stream.conn.server_name().map(str::to_string);
            let head_text = String::from_utf8_lossy(&head).into_owned();
            let path = head_text
                .lines()
                .next()
                .and_then(|line| line.split_ascii_whitespace().nth(1))
                .unwrap_or("/")
                .to_string();

            let response = respond(&path);
            let _ = stream.write_all(&response);
            let _ = stream.flush();
            stream.conn.send_close_notify();
            let _ = stream.flush();

            let _ = sender.send(CapturedRequest {
                head: head_text,
                path,
                sni,
            });
        }
    });

    (address, receiver, handle)
}

/// A plain HTTP request captured by [`spawn_http_server`].
#[derive(Debug, Clone)]
pub(crate) struct CapturedHttpRequest {
    /// Raw request head (the part before the body).
    pub(crate) head: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) body: Vec<u8>,
}

/// Start a local plain-HTTP server on `127.0.0.1` with an ephemeral port.
///
/// The server accepts up to `max_connections` TCP connections within
/// `accept_deadline`. For each connection it reads one request (head plus a
/// `Content-Length` body when present), asks `respond` for the raw response
/// bytes, writes them and closes the connection. The captured request is sent
/// to the returned receiver after the response was written.
pub(crate) fn spawn_http_server<F>(
    max_connections: usize,
    accept_deadline: Duration,
    respond: F,
) -> (SocketAddr, Receiver<CapturedHttpRequest>, JoinHandle<()>)
where
    F: Fn(&CapturedHttpRequest) -> Vec<u8> + Send + 'static,
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind test HTTP server");
    listener
        .set_nonblocking(true)
        .expect("nonblocking test listener");
    let address = listener.local_addr().expect("test server address");
    let (sender, receiver) = mpsc::channel();

    let handle = thread::spawn(move || {
        let deadline = Instant::now() + accept_deadline;
        let mut accepted = 0usize;
        while accepted < max_connections && Instant::now() < deadline {
            let (mut tcp, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(_) => break,
            };
            accepted += 1;
            // Accepted sockets inherit non-blocking mode on Windows; switch
            // back to blocking with a bounded read/write timeout.
            let _ = tcp.set_nonblocking(false);
            let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = tcp.set_write_timeout(Some(Duration::from_secs(2)));

            let mut request = Vec::new();
            let mut buffer = [0u8; 2048];
            let mut header_end = None;
            loop {
                match tcp.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        request.extend_from_slice(&buffer[..count]);
                        if let Some(index) =
                            request.windows(4).position(|window| window == b"\r\n\r\n")
                        {
                            header_end = Some(index + 4);
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let Some(header_end) = header_end else {
                continue;
            };
            let head = String::from_utf8_lossy(&request[..header_end]).into_owned();
            let content_length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let mut body = request[header_end..].to_vec();
            while body.len() < content_length {
                match tcp.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => body.extend_from_slice(&buffer[..count]),
                    Err(_) => break,
                }
            }
            body.truncate(content_length);

            let first_line = head.lines().next().unwrap_or("");
            let method = first_line
                .split_ascii_whitespace()
                .next()
                .unwrap_or("GET")
                .to_string();
            let path = first_line
                .split_ascii_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            let captured = CapturedHttpRequest {
                head,
                method,
                path,
                body,
            };
            let response = respond(&captured);
            let _ = tcp.write_all(&response);
            let _ = tcp.flush();
            let _ = tcp.shutdown(std::net::Shutdown::Write);
            let _ = sender.send(captured);
        }
    });

    (address, receiver, handle)
}

/// A raw HTTP/1.1 200 response with `Content-Length` and `Connection: close`.
pub(crate) fn raw_response(content_type: &str, body: &str) -> Vec<u8> {
    raw_response_bytes(content_type, body.as_bytes())
}

/// A raw HTTP/1.1 200 response with a binary body.
pub(crate) fn raw_response_bytes(content_type: &str, body: &[u8]) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes()
    .into_iter()
    .chain(body.iter().copied())
    .collect()
}

/// Encode an RGBA8 test image with the `png` crate and return the PNG bytes.
pub(crate) fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), width as usize * height as usize * 4);
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(rgba).expect("PNG image data");
    }
    bytes
}

/// Encode an RGB8 test image with the `png` crate and return the PNG bytes.
pub(crate) fn encode_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), width as usize * height as usize * 3);
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(rgb).expect("PNG image data");
    }
    bytes
}
