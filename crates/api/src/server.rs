//! A minimal threaded HTTP/1.1 server around [`crate::handle`].

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use agent::AgentEngine;
use agent_core::json::Json;
use agent_core::{AppError, Result};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const INDEX_HTML: &str = include_str!("../../../web/index.html");
const APP_JS: &str = include_str!("../../../web/app.js");
const STYLES_CSS: &str = include_str!("../../../web/styles.css");

/// Bind and serve until the process is stopped.
pub fn serve(engine: Arc<AgentEngine>, address: &str) -> Result<()> {
    let listener = TcpListener::bind(address)
        .map_err(|error| AppError::storage(format!("cannot bind {address}: {error}")))?;
    serve_listener(engine, listener)
}

/// Serve on an already-bound listener. Desktop shells can bind a preferred or
/// ephemeral port first and then hand the listener to the API.
pub fn serve_listener(engine: Arc<AgentEngine>, listener: TcpListener) -> Result<()> {
    let local_address = listener
        .local_addr()
        .map(|address| address.to_string())
        .unwrap_or_else(|_| "unknown address".to_string());
    stdout_line(&format!(
        "Personal Agent API listening on http://{local_address}"
    ));
    stdout_line(&format!(
        "Data directory: {}",
        engine.config().home.display()
    ));
    stdout_line(&format!("Provider: {}", engine.config().provider));
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let engine = Arc::clone(&engine);
                thread::spawn(move || {
                    if let Err(error) = handle_connection(&engine, stream) {
                        // A client disconnecting mid-request is normal; only
                        // log unexpected server-side failures.
                        if error.kind != agent_core::ErrorKind::InvalidInput {
                            stderr_line(&format!("request error: {error}"));
                        }
                    }
                });
            }
            Err(error) => stderr_line(&format!("accept error: {error}")),
        }
    }
    Ok(())
}

fn stdout_line(line: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}");
}

fn stderr_line(line: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{line}");
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn handle_connection(engine: &AgentEngine, mut stream: TcpStream) -> Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let request = match read_request(&mut stream) {
        Ok(request) => request,
        Err(error) => {
            write_response(&mut stream, &crate::ApiResponse::from_error(error), false)?;
            return Ok(());
        }
    };
    let include_cors = std::env::var("PERSONAL_AGENT_CORS_ORIGIN")
        .ok()
        .filter(|origin| !origin.trim().is_empty())
        .is_some();
    let path = request.target.split('?').next().unwrap_or("/");
    if request.method == "GET" {
        let static_asset = match path {
            "/" | "/index.html" => Some((INDEX_HTML, "text/html; charset=utf-8")),
            "/app.js" => Some((APP_JS, "text/javascript; charset=utf-8")),
            "/styles.css" => Some((STYLES_CSS, "text/css; charset=utf-8")),
            _ => None,
        };
        if let Some((body, content_type)) = static_asset {
            write_raw_response(
                &mut stream,
                200,
                content_type,
                body.as_bytes(),
                include_cors,
            )?;
            return Ok(());
        }
    }
    let expected_token = std::env::var("PERSONAL_AGENT_API_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty());
    if request.method != "OPTIONS" {
        if let Some(token) = expected_token.as_deref() {
            let provided = bearer_token(&request.headers);
            if provided.as_deref() != Some(token.trim()) {
                let response =
                    crate::ApiResponse::error(401, "unauthorized", "missing or invalid API token");
                write_response(&mut stream, &response, include_cors)?;
                return Ok(());
            }
        }
    }
    let response = if request.method == "OPTIONS" {
        crate::ApiResponse::no_content()
    } else {
        crate::handle(engine, &request.method, &request.target, &request.body)
    };
    write_response(&mut stream, &response, include_cors)?;
    Ok(())
}

fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buffer = Vec::with_capacity(4096);
    let header_end = loop {
        if let Some(index) = find_header_end(&buffer) {
            break index;
        }
        if buffer.len() > MAX_HEADER_BYTES {
            return Err(AppError::invalid("request headers are too large"));
        }
        let mut chunk = [0u8; 4096];
        let read = stream
            .read(&mut chunk)
            .map_err(|error| AppError::invalid(format!("cannot read request: {error}")))?;
        if read == 0 {
            return Err(AppError::invalid(
                "connection closed before headers completed",
            ));
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let header_text = std::str::from_utf8(&buffer[..header_end])
        .map_err(|_| AppError::invalid("request headers are not valid UTF-8"))?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| AppError::invalid("missing request line"))?;
    let mut request_parts = request_line.split_whitespace();
    let method = request_parts
        .next()
        .ok_or_else(|| AppError::invalid("missing HTTP method"))?
        .to_ascii_uppercase();
    let target = request_parts
        .next()
        .ok_or_else(|| AppError::invalid("missing request target"))?
        .to_string();
    let version = request_parts.next().unwrap_or("HTTP/1.1");
    if !version.starts_with("HTTP/") {
        return Err(AppError::invalid("unsupported HTTP version"));
    }

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| AppError::invalid("malformed HTTP header"))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    let content_length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map(|(_, value)| {
            value
                .parse::<usize>()
                .map_err(|_| AppError::invalid("invalid Content-Length"))
        })
        .transpose()?
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err(AppError::invalid("request body is too large"));
    }
    let body_start = header_end + 4;
    let mut body = buffer[body_start..].to_vec();
    while body.len() < content_length {
        let mut chunk = [0u8; 8192];
        let read = stream
            .read(&mut chunk)
            .map_err(|error| AppError::invalid(format!("cannot read request body: {error}")))?;
        if read == 0 {
            return Err(AppError::invalid("connection closed before body completed"));
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    Ok(Request {
        method,
        target,
        headers,
        body,
    })
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn write_response(
    stream: &mut TcpStream,
    response: &crate::ApiResponse,
    include_cors: bool,
) -> Result<()> {
    let reason = match response.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let body = if response.status == 204 {
        String::new()
    } else {
        response.body.stringify()
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n",
        response.status,
        reason,
        body.len()
    );
    if include_cors {
        if let Ok(origin) = std::env::var("PERSONAL_AGENT_CORS_ORIGIN") {
            head.push_str(&format!("Access-Control-Allow-Origin: {origin}\r\n"));
            head.push_str(
                "Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS\r\n",
            );
            head.push_str("Access-Control-Allow-Headers: Content-Type, Authorization\r\n");
            head.push_str("Vary: Origin\r\n");
        }
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .and_then(|_| stream.flush())
        .map_err(|error| AppError::storage(format!("cannot write response: {error}")))
}

fn write_raw_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    include_cors: bool,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-cache\r\n",
        body.len()
    );
    if content_type.starts_with("text/html") {
        head.push_str(
            "Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'\r\n",
        );
        head.push_str("X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n");
    }
    if include_cors {
        if let Ok(origin) = std::env::var("PERSONAL_AGENT_CORS_ORIGIN") {
            head.push_str(&format!("Access-Control-Allow-Origin: {origin}\r\n"));
            head.push_str(
                "Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS\r\n",
            );
            head.push_str("Access-Control-Allow-Headers: Content-Type, Authorization\r\n");
            head.push_str("Vary: Origin\r\n");
        }
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body))
        .and_then(|_| stream.flush())
        .map_err(|error| AppError::storage(format!("cannot write response: {error}")))
}

/// Parse an Authorization bearer token if present. Kept public for API
/// wrappers that want to enforce `PERSONAL_AGENT_API_TOKEN`.
pub fn bearer_token(headers: &[(String, String)]) -> Option<String> {
    headers.iter().find_map(|(name, value)| {
        if name.eq_ignore_ascii_case("authorization") {
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("bearer "))
                .map(ToOwned::to_owned)
        } else {
            None
        }
    })
}

/// Serialize an arbitrary JSON value (used by tests and diagnostics).
pub fn json_response(status: u16, value: Json) -> crate::ApiResponse {
    crate::ApiResponse {
        status,
        body: value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_web_assets_are_present() {
        assert!(INDEX_HTML.contains("Personal Agent"));
        assert!(INDEX_HTML.contains("/app.js"));
        assert!(APP_JS.contains("async function init()"));
        assert!(STYLES_CSS.contains("--canvas"));
    }

    #[test]
    fn bearer_tokens_are_parsed() {
        let headers = vec![("authorization".to_string(), "Bearer abc123".to_string())];
        assert_eq!(bearer_token(&headers).as_deref(), Some("abc123"));
        assert_eq!(bearer_token(&[]), None);
    }
}
