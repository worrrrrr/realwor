//! Tiny HTTP helpers backed by the `curl` executable.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use agent_core::time::new_id;
use agent_core::{AppError, Result};

use crate::process::run_process;

const USER_AGENT: &str = "Mozilla/5.0 (compatible; personal-agent/0.4)";

#[derive(Debug, Clone)]
pub(crate) struct HttpResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub effective_url: Option<String>,
    pub body: Vec<u8>,
}

#[cfg(test)]
pub(crate) fn curl_available() -> bool {
    let mut command = Command::new("curl");
    command.arg("--version");
    run_process(&mut command, Duration::from_secs(5), 4096)
        .map(|output| output.success)
        .unwrap_or(false)
}

pub(crate) fn fetch(
    url: &str,
    data_dir: &Path,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<HttpResponse> {
    let mut command = Command::new("curl");
    command.args([
        "--silent",
        "--show-error",
        "--location",
        "--compressed",
        "--max-time",
        &timeout_secs.max(1).to_string(),
        "--max-filesize",
        &max_bytes.max(1).to_string(),
        "--user-agent",
        USER_AGENT,
    ]);
    request_with_output(command, url, None, data_dir, timeout_secs, max_bytes)
}

pub(crate) fn post_json(
    url: &str,
    headers: &[(String, String)],
    body: &str,
    data_dir: &Path,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<HttpResponse> {
    let directory = data_dir.join("tmp");
    fs::create_dir_all(&directory).map_err(|error| {
        AppError::tool(format!(
            "cannot create local temp directory {}: {error}",
            directory.display()
        ))
    })?;
    let request_path = directory.join(format!("{}.json", new_id("request")));
    fs::write(&request_path, body)
        .map_err(|error| AppError::tool(format!("cannot write request body: {error}")))?;
    let mut command = Command::new("curl");
    command.args([
        "--silent",
        "--show-error",
        "--location",
        "--compressed",
        "--max-time",
        &timeout_secs.max(1).to_string(),
        "--max-filesize",
        &max_bytes.max(1).to_string(),
        "--user-agent",
        USER_AGENT,
        "--request",
        "POST",
        "--header",
        "Content-Type: application/json",
    ]);
    for (name, value) in headers {
        command.arg("--header").arg(format!("{name}: {value}"));
    }
    command
        .arg("--data-binary")
        .arg(format!("@{}", request_path.display()));
    let result = request_with_output(command, url, None, data_dir, timeout_secs, max_bytes);
    let _ = fs::remove_file(&request_path);
    result
}

fn request_with_output(
    mut command: Command,
    url: &str,
    _unused: Option<()>,
    data_dir: &Path,
    timeout_secs: u64,
    max_bytes: usize,
) -> Result<HttpResponse> {
    let directory = data_dir.join("tmp");
    fs::create_dir_all(&directory).map_err(|error| {
        AppError::tool(format!(
            "cannot create local temp directory {}: {error}",
            directory.display()
        ))
    })?;
    let response_path = directory.join(format!("{}.body", new_id("response")));
    command
        .arg("--output")
        .arg(&response_path)
        .arg("--write-out")
        .arg("%{http_code}\n%{content_type}\n%{url_effective}")
        .arg(url);
    let output = run_process(
        &mut command,
        Duration::from_secs(timeout_secs.saturating_add(5)),
        16_384,
    )?;
    let body = fs::read(&response_path).unwrap_or_default();
    let _ = fs::remove_file(&response_path);
    if !output.success {
        let reason = if output.timed_out {
            "request timed out".to_string()
        } else {
            let stderr = output.stderr.trim();
            if stderr.is_empty() {
                format!("curl exited with {:?}", output.exit_code)
            } else {
                stderr.lines().take(4).collect::<Vec<_>>().join("; ")
            }
        };
        return Err(AppError::tool(format!("HTTP request failed: {reason}")));
    }
    let mut lines = output.stdout.lines();
    let status = lines
        .next()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let content_type = lines
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let effective_url = lines
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if body.len() > max_bytes {
        return Err(AppError::tool(format!(
            "HTTP response exceeded the configured {max_bytes}-byte limit"
        )));
    }
    Ok(HttpResponse {
        status,
        content_type,
        effective_url,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
        fs::create_dir_all(&base).unwrap();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = base.join(format!("tools-net-{label}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn fetches_html_from_a_local_server() {
        if !curl_available() {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 2048];
            let _ = stream.read(&mut buffer);
            let body = "<html><head><title>Probe</title></head><body>hello fetch</body></html>";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let directory = temp_dir("fetch");
        let response = fetch(&format!("http://{address}/page"), &directory, 10, 1_000_000).unwrap();
        server.join().unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(
            response.content_type.as_deref(),
            Some("text/html; charset=utf-8")
        );
        assert!(String::from_utf8_lossy(&response.body).contains("hello fetch"));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn posts_json_and_reads_the_response() {
        if !curl_available() {
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = r#"{"ok":true}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let directory = temp_dir("post");
        let response = post_json(
            &format!("http://{address}/echo"),
            &[("X-Test".to_string(), "yes".to_string())],
            r#"{"hello":"world"}"#,
            &directory,
            10,
            1_000_000,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(response.status, 200);
        assert!(String::from_utf8_lossy(&response.body).contains("true"));
        let _ = fs::remove_dir_all(directory);
    }
}
