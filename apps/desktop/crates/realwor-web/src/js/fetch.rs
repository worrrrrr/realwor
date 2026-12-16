//! `fetch(url, options?)` for the Realwor JavaScript runtime.
//!
//! # Transport and blocking
//!
//! There is no async runtime and no worker thread here: `fetch` performs its
//! HTTP/HTTPS round trip **synchronously** on the thread that is evaluating
//! JavaScript, using the existing pure-Rust [`crate::net`] client, and then
//! returns a promise that is already settled with the [`Response`] (or
//! rejected with a `TypeError`).
//!
//! Blocking is bounded by the network timeouts configured on the interpreter or
//! browser runtime ([`super::promise::DEFAULT_FETCH_TIMEOUT`] by default, 15
//! seconds). The timeout is applied by `net` per operation: TCP connect, TLS
//! handshake, request write and each response read. A server that trickles
//! bytes can therefore exceed one total deadline. Response bodies are buffered
//! in memory without a size cap.
//!
//! Because of the synchronous transport, promise callbacks still run
//! asynchronously (as microtasks) but the network round trip itself is not
//! concurrent with other JavaScript or timers: a `fetch` call blocks the
//! current script/event-loop task until the response or timeout.
//!
//! # Supported API
//!
//! - `fetch(url)` → GET
//! - `fetch(url, { method, headers, body, timeout })`:
//!   - `method`: any ASCII token, uppercased (for example `POST`).
//!   - `headers`: plain object of header names to values.
//!   - `body`: string/convertible value (rejected for GET/HEAD).
//!   - `timeout`: non-standard extension, milliseconds.
//! - Resolves with a Response object for any HTTP status (including 4xx/5xx):
//!   - `ok` (status 200–299), `status`, `statusText`, `url`
//!   - `url` is the final URL: the client follows 301/302/303/307/308
//!     redirects (bounded, see [`crate::net::Client`]) and reports the URL
//!     the response finally came from, without a fragment
//!   - `headers.get(name)`
//!   - `text()` → Promise<string> (the decoded body: gzip/deflate
//!     `Content-Encoding` is undone by the client)
//!   - `json()` → Promise<parsed JSON>, rejecting with a `SyntaxError` object
//! - Network, URL, scheme and option errors reject with a `TypeError` object.
//!
//! # Redirects, cookies and compression
//!
//! Requests go through the browser-style [`crate::net::Client`] installed with
//! the function: redirects are followed with browser method/body rules,
//! `Set-Cookie` headers are stored in the client's cookie jar and matching
//! cookies are sent on later `fetch` calls (and on redirect hops), and
//! `gzip`/`deflate` response bodies are decoded once. A redirect loop, the
//! redirect limit, an unsupported redirect scheme or a malformed/unsupported
//! `Content-Encoding` rejects the promise with a `TypeError` whose message
//! explains why. The `timeout` option overrides the client's default
//! per-operation timeout for that call only.
//!
//! Not supported: streaming bodies, `AbortController`/`signal`, credentials,
//! `redirect: 'manual'`/`error` modes, `document.cookie`, CORS, binary bodies
//! (bodies are decoded as lossy UTF-8 text), `FormData`/`Blob`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use crate::net::{Client, HttpRequest, HttpResponse};
use crate::url::Url;

use super::interpreter::{get_property, json_parse, EvalError, Interpreter, Value};
use super::promise::{error_value, new_state, reject_promise, resolve_promise};

fn native<F>(function: F) -> Value
where
    F: Fn(&mut Interpreter, Value, Vec<Value>) -> Result<Value, EvalError> + 'static,
{
    Value::NativeFunction(Rc::new(function))
}

/// Build the global `fetch` function bound to a client. The client supplies
/// the trust store, default timeout, redirect limit and cookie jar.
pub(crate) fn fetch_function(client: Client) -> Value {
    Value::NativeFunction(Rc::new(
        move |interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
            Ok(fetch_implementation(interp, &client, arguments))
        },
    ))
}

fn fetch_implementation(interp: &mut Interpreter, client: &Client, arguments: Vec<Value>) -> Value {
    let state = new_state();
    let Some(url_value) = arguments.first() else {
        reject_promise(
            interp,
            &state,
            error_value("TypeError", "fetch requires a URL argument"),
        );
        return Value::Promise(state);
    };
    let url_text = url_value.to_display_string();
    match prepare_request(&url_text, arguments.get(1), client.timeout()) {
        Ok((request, timeout)) => match client.send_with_timeout(&request, timeout) {
            Ok(fetched) => {
                // `Response.url` is the final URL after redirects, without a
                // fragment (matching the Fetch standard).
                let mut final_url = fetched.final_url;
                final_url.fragment = None;
                let response_object = build_response(final_url.as_string(), fetched.response);
                resolve_promise(interp, &state, response_object);
            }
            Err(error) => {
                reject_promise(
                    interp,
                    &state,
                    error_value("TypeError", format!("fetch failed: {}", error.message)),
                );
            }
        },
        Err(message) => {
            reject_promise(interp, &state, error_value("TypeError", message));
        }
    }
    Value::Promise(state)
}

fn prepare_request(
    url_text: &str,
    options: Option<&Value>,
    default_timeout: Duration,
) -> Result<(HttpRequest, Duration), String> {
    let url = Url::parse(url_text).map_err(|error| format!("invalid URL: {error}"))?;
    let mut method = "GET".to_string();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut body: Option<Vec<u8>> = None;
    let mut timeout = default_timeout;

    if let Some(options) = options {
        if !matches!(options, Value::Undefined | Value::Null) {
            if !matches!(options, Value::Object(_)) {
                return Err("fetch options must be an object".to_string());
            }
            let method_value = property(options, "method")?;
            if !matches!(method_value, Value::Undefined | Value::Null) {
                method = method_value.to_display_string().trim().to_ascii_uppercase();
            }
            if method.is_empty() || !method.bytes().all(is_token_byte) {
                return Err(format!("fetch: invalid HTTP method '{method}'"));
            }

            let headers_value = property(options, "headers")?;
            if let Value::Object(map) = &headers_value {
                for (name, value) in map.borrow().iter() {
                    let value = value.to_display_string();
                    if name.is_empty() || !name.bytes().all(is_token_byte) {
                        return Err(format!("fetch: invalid header name '{name}'"));
                    }
                    if value
                        .bytes()
                        .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
                    {
                        return Err(format!(
                            "fetch: invalid value for header '{name}' (control characters)"
                        ));
                    }
                    headers.push((name.clone(), value));
                }
            } else if !matches!(headers_value, Value::Undefined | Value::Null) {
                return Err(
                    "fetch: options.headers must be an object of header names to values"
                        .to_string(),
                );
            }

            let body_value = property(options, "body")?;
            if !matches!(body_value, Value::Undefined | Value::Null) {
                if method == "GET" || method == "HEAD" {
                    return Err(format!("fetch: {method} request cannot have a body"));
                }
                body = Some(body_value.to_display_string().into_bytes());
            }

            if let Value::Number(millis) = property(options, "timeout")? {
                if millis.is_finite() && millis > 0.0 {
                    timeout = Duration::from_secs_f64((millis / 1000.0).max(0.001));
                }
            }
        }
    }

    Ok((
        HttpRequest {
            method,
            url,
            headers,
            body,
        },
        timeout,
    ))
}

fn property(options: &Value, key: &str) -> Result<Value, String> {
    get_property(options, key).map_err(|error| error.message)
}

fn is_token_byte(byte: u8) -> bool {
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

fn build_response(url: String, response: HttpResponse) -> Value {
    let status = response.status;
    let ok = (200..300).contains(&status);
    let body_text = response.text();
    let status_text = response.reason;

    let mut collected: HashMap<String, String> = HashMap::new();
    for (name, value) in response.headers {
        let name = name.to_ascii_lowercase();
        collected
            .entry(name)
            .and_modify(|existing| {
                existing.push_str(", ");
                existing.push_str(&value);
            })
            .or_insert(value);
    }
    let collected = Rc::new(collected);

    let mut map = HashMap::new();
    map.insert("ok".to_string(), Value::Boolean(ok));
    map.insert("status".to_string(), Value::Number(status as f64));
    map.insert("statusText".to_string(), Value::String(status_text));
    map.insert("url".to_string(), Value::String(url));

    let get_header = {
        let collected = collected.clone();
        native(move |_interp, _this, arguments| {
            let name = arguments
                .first()
                .map(Value::to_display_string)
                .unwrap_or_default()
                .to_ascii_lowercase();
            Ok(collected
                .get(&name)
                .map(|value| Value::String(value.clone()))
                .unwrap_or(Value::Null))
        })
    };
    let mut headers_object = HashMap::new();
    headers_object.insert("get".to_string(), get_header);
    map.insert(
        "headers".to_string(),
        Value::Object(Rc::new(RefCell::new(headers_object))),
    );

    let text_body = body_text.clone();
    map.insert(
        "text".to_string(),
        native(move |interp, _this, _arguments| {
            let state = new_state();
            resolve_promise(interp, &state, Value::String(text_body.clone()));
            Ok(Value::Promise(state))
        }),
    );

    let json_body = body_text;
    map.insert(
        "json".to_string(),
        native(move |interp, _this, _arguments| {
            let state = new_state();
            match json_parse(&json_body) {
                Ok(value) => resolve_promise(interp, &state, value),
                Err(error) => {
                    reject_promise(interp, &state, error_value("SyntaxError", error.message))
                }
            }
            Ok(Value::Promise(state))
        }),
    );

    Value::Object(Rc::new(RefCell::new(map)))
}
