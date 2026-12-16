//! Mapping HTTP status codes and provider error payloads to
//! [`ProviderError`].

use realwor_agent_core::ProviderError;
use serde_json::Value;

use crate::transport::header_value;

/// Shorten `text` to at most `max_chars` characters, appending an ellipsis when
/// it was truncated.
pub(crate) fn truncate_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut shortened: String = text.chars().take(max_chars).collect();
    shortened.push('…');
    shortened
}

/// Parse a provider's `Retry-After` hint into milliseconds.
///
/// `retry-after-ms` takes precedence when present. `retry-after` is accepted
/// as either a non-negative number of seconds or milliseconds when prefixed by
/// nothing else; HTTP-date values are not parsed and yield `None`.
pub(crate) fn retry_after_ms(headers: &[(String, String)]) -> Option<u64> {
    if let Some(milliseconds) =
        header_value(headers, "retry-after-ms").and_then(|value| value.trim().parse::<u64>().ok())
    {
        return Some(milliseconds);
    }
    header_value(headers, "retry-after")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .and_then(|seconds| seconds.checked_mul(1_000))
}

/// Extract the most useful human-readable message from an error response body.
///
/// Handles the common shapes:
///
/// * `{"error": {"message": "...", "type": "...", "code": "..."}}`
/// * `{"error": "..."}`
/// * `{"message": "..."}` / `{"detail": "..."}`
/// * a plain-text or HTML body (truncated)
pub(crate) fn error_detail(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "provider returned an empty error body".to_owned();
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if let Some(detail) = detail_from_value(&value) {
            return truncate_text(&detail, 512);
        }
    }
    truncate_text(trimmed, 512)
}

fn detail_from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Object(map) => {
            // Some gateways nest the real error under an `error` key.
            if let Some(error) = map.get("error") {
                if let Some(detail) = detail_from_value(error) {
                    return Some(detail);
                }
            }
            for key in ["message", "detail", "msg", "error_description"] {
                if let Some(Value::String(text)) = map.get(key) {
                    if !text.is_empty() {
                        return Some(text.clone());
                    }
                }
            }
            for key in ["type", "code", "reason"] {
                match map.get(key) {
                    Some(Value::String(text)) if !text.is_empty() => return Some(text.clone()),
                    Some(Value::Number(number)) => return Some(number.to_string()),
                    _ => {}
                }
            }
            None
        }
        _ => None,
    }
}

/// Extract `(type, message)` from an Anthropic error payload:
/// `{"type":"error","error":{"type":"...","message":"..."}}`.
pub(crate) fn anthropic_error_parts(body: &str) -> (Option<String>, String) {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let kind = value
            .pointer("/error/type")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let message = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| error_detail(body));
        (kind, message)
    } else {
        (None, error_detail(body))
    }
}

/// Map an Anthropic error `type` to a [`ProviderError`].
pub(crate) fn anthropic_error_from_kind(
    kind: Option<&str>,
    message: String,
    model: &str,
) -> ProviderError {
    match kind {
        Some("authentication_error") | Some("permission_error") => {
            ProviderError::Authentication(message)
        }
        Some("not_found_error") => ProviderError::ModelNotFound(model.to_owned()),
        Some("invalid_request_error") | Some("request_too_large") => {
            ProviderError::InvalidRequest(message)
        }
        Some("rate_limit_error") => ProviderError::RateLimited {
            retry_after_ms: None,
        },
        Some("overloaded_error") => ProviderError::Other(format!("overloaded: {message}")),
        Some("api_error") => ProviderError::Other(format!("api error: {message}")),
        Some(other) => ProviderError::Other(format!("{other}: {message}")),
        None => ProviderError::Other(message),
    }
}

/// Map an Anthropic HTTP error response, preferring the provider's own error
/// `type` and falling back to status-code classification.
pub(crate) fn anthropic_http_error(
    status: u16,
    headers: &[(String, String)],
    body: &str,
    model: &str,
) -> ProviderError {
    let (kind, message) = anthropic_error_parts(body);
    match kind.as_deref() {
        Some("rate_limit_error") => ProviderError::RateLimited {
            retry_after_ms: retry_after_ms(headers),
        },
        Some(kind) => anthropic_error_from_kind(Some(kind), message, model),
        None => classify_http_error(status, headers, body, model),
    }
}

/// Map a non-2xx HTTP response to a [`ProviderError`] by status code.
///
/// * 400 / 413 / 422 → [`ProviderError::InvalidRequest`]
/// * 401 / 403 → [`ProviderError::Authentication`]
/// * 404 → [`ProviderError::ModelNotFound`] when the body mentions a model,
///   otherwise [`ProviderError::Other`] (a wrong endpoint is not a missing
///   model)
/// * 429 → [`ProviderError::RateLimited`] with a parsed `Retry-After` hint
/// * 408 → [`ProviderError::Transport`]
/// * everything else → [`ProviderError::Other`] with the status and detail
pub(crate) fn classify_http_error(
    status: u16,
    headers: &[(String, String)],
    body: &str,
    model: &str,
) -> ProviderError {
    let detail = error_detail(body);
    match status {
        400 | 413 | 422 => ProviderError::InvalidRequest(detail),
        401 | 403 => ProviderError::Authentication(detail),
        404 => {
            if body.to_ascii_lowercase().contains("model") {
                ProviderError::ModelNotFound(model.to_owned())
            } else {
                ProviderError::Other(format!("HTTP {status}: {detail}"))
            }
        }
        429 => ProviderError::RateLimited {
            retry_after_ms: retry_after_ms(headers),
        },
        408 => ProviderError::Transport(format!("HTTP {status}: {detail}")),
        _ => ProviderError::Other(format!("HTTP {status}: {detail}")),
    }
}
