//! Ollama native `/api/chat` adapter.
//!
//! Speaks `POST {base}/api/chat` with `stream: true` and consumes Ollama's
//! NDJSON stream: one JSON object per line, incremental `message.content` and
//! `message.tool_calls`, and a final object with `"done": true` that carries
//! `done_reason`, `prompt_eval_count` and `eval_count`.
//!
//! Ollama reports tool calls with object-valued arguments and normally no call
//! id. Each call is exposed as a [`ProviderEvent::ToolCallDelta`] whose
//! arguments are serialized to JSON text; [`realwor_agent_core::Provider::complete`]
//! generates a `call_...` id when the server supplies none. A `done` event with
//! `done_reason: "stop"` is normalized to [`FinishReason::ToolCalls`] when the
//! response contained tool calls.
//!
//! No request is retried automatically.

use std::collections::HashMap;
use std::sync::Arc;

use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, ModelInfo, Provider, ProviderError,
    ProviderEvent, Role, StreamSink, ToolCallId, Usage,
};
use serde_json::{json, Map, Value};

use crate::common::{
    emit, function_tools, normalize_finish_reason, string_array, MAX_ERROR_BODY_BYTES,
};
use crate::config::{apply_extra_headers, ProviderConfig};
use crate::error::{classify_http_error, error_detail};
use crate::stream::{ResponseReader, CANCEL_POLL_INTERVAL};
use crate::transport::{HttpRequest, Transport, UreqTransport};

/// Streaming client for Ollama's native chat endpoint.
pub struct OllamaProvider {
    config: ProviderConfig,
    transport: Arc<dyn Transport>,
}

impl OllamaProvider {
    /// Base URL of a local Ollama server.
    pub const DEFAULT_BASE_URL: &'static str = "http://localhost:11434";

    /// Endpoint path appended to the configured base URL.
    pub const ENDPOINT_PATH: &'static str = "/api/chat";

    /// Create a provider that uses the bundled pure-Rust HTTP transport.
    pub fn new(config: ProviderConfig) -> Self {
        Self::with_transport(config, Arc::new(UreqTransport::new()))
    }

    /// Create a provider with an explicit transport.
    pub fn with_transport(config: ProviderConfig, transport: Arc<dyn Transport>) -> Self {
        Self { config, transport }
    }

    /// The configuration this provider was built with.
    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn provider_id(&self) -> &str {
        self.config.provider_id().unwrap_or("ollama")
    }

    fn request_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("accept".to_owned(), "application/x-ndjson".to_owned()),
        ];
        // Ollama itself does not require auth; an optional key supports
        // deployments behind an authenticating reverse proxy.
        if let Some(api_key) = self.config.api_key() {
            headers.push(("authorization".to_owned(), format!("Bearer {api_key}")));
        }
        apply_extra_headers(&mut headers, self.config.headers());
        headers
    }
}

impl Provider for OllamaProvider {
    fn id(&self) -> &str {
        self.provider_id()
    }

    fn models(&self) -> Vec<ModelInfo> {
        if self.config.model().is_empty() {
            Vec::new()
        } else {
            vec![ModelInfo::new(self.id(), self.config.model().to_owned()).with_tools()]
        }
    }

    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let body = build_request_json(request)?;
        let url = self.config.endpoint(Self::ENDPOINT_PATH)?;
        let body = serde_json::to_string(&body).map_err(|error| {
            ProviderError::InvalidRequest(format!("failed to serialize request body: {error}"))
        })?;
        let http_request = HttpRequest {
            url,
            headers: self.request_headers(),
            body,
        };

        let reader = ResponseReader::new(
            self.transport.clone(),
            http_request,
            cancellation.clone(),
            CANCEL_POLL_INTERVAL,
        )?;

        let status = reader.status();
        if !(200..300).contains(&status) {
            let headers = reader.headers().to_vec();
            let body = reader.read_to_end_up_to(MAX_ERROR_BODY_BYTES)?;
            let text = String::from_utf8_lossy(&body);
            return Err(classify_http_error(status, &headers, &text, &request.model));
        }

        stream_ndjson(reader, sink, cancellation)
    }
}

/// Serialize a [`ChatRequest`] as an Ollama `/api/chat` body.
fn build_request_json(request: &ChatRequest) -> Result<Value, ProviderError> {
    if request.model.trim().is_empty() {
        return Err(ProviderError::InvalidRequest(
            "chat request has no model id".into(),
        ));
    }
    if request.messages.is_empty() {
        return Err(ProviderError::InvalidRequest(
            "chat request has no messages".into(),
        ));
    }

    // Ollama tool-result messages identify the tool by name rather than by
    // call id. Resolve ids to names from earlier assistant tool calls so the
    // `tool_name` field can be supplied when possible.
    let mut call_names: HashMap<&str, &str> = HashMap::new();
    for message in &request.messages {
        if message.role == Role::Assistant {
            for block in &message.content {
                if let Content::ToolCall { id, name, .. } = block {
                    call_names.insert(id.as_str(), name.as_str());
                }
            }
        }
    }

    let mut messages = Vec::with_capacity(request.messages.len());
    for message in &request.messages {
        match message.role {
            Role::System => {
                let mut text = String::new();
                for block in &message.content {
                    match block {
                        Content::Text { text: part } => text.push_str(part),
                        _ => {
                            return Err(ProviderError::InvalidRequest(
                                "system message may only contain text blocks".into(),
                            ))
                        }
                    }
                }
                messages.push(json!({ "role": "system", "content": text }));
            }
            Role::User => {
                let mut text = String::new();
                for block in &message.content {
                    match block {
                        Content::Text { text: part } => text.push_str(part),
                        _ => {
                            return Err(ProviderError::InvalidRequest(
                                "user message may only contain text blocks for Ollama".into(),
                            ))
                        }
                    }
                }
                messages.push(json!({ "role": "user", "content": text }));
            }
            Role::Assistant => {
                let mut text = String::new();
                let mut tool_calls = Vec::new();
                for block in &message.content {
                    match block {
                        Content::Text { text: part } => text.push_str(part),
                        Content::ToolCall {
                            name, arguments, ..
                        } => tool_calls.push(json!({
                            "function": { "name": name, "arguments": arguments }
                        })),
                        Content::ToolResult { .. } => {
                            return Err(ProviderError::InvalidRequest(
                                "assistant message may not contain tool_result blocks for Ollama"
                                    .into(),
                            ))
                        }
                    }
                }
                if tool_calls.is_empty() {
                    messages.push(json!({ "role": "assistant", "content": text }));
                } else {
                    messages.push(json!({
                        "role": "assistant",
                        "content": text,
                        "tool_calls": tool_calls
                    }));
                }
            }
            Role::Tool => {
                for block in &message.content {
                    match block {
                        Content::ToolResult {
                            call_id, content, ..
                        } => {
                            let mut tool_message = json!({
                                "role": "tool",
                                "content": content
                            });
                            if let Some(name) = call_names.get(call_id.as_str()) {
                                tool_message["tool_name"] = Value::String((*name).to_owned());
                            }
                            messages.push(tool_message);
                        }
                        _ => {
                            return Err(ProviderError::InvalidRequest(
                                "tool message may only contain tool_result blocks for Ollama"
                                    .into(),
                            ))
                        }
                    }
                }
            }
        }
    }

    if messages.is_empty() {
        return Err(ProviderError::InvalidRequest(
            "Ollama request has no messages".into(),
        ));
    }

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert("messages".to_owned(), Value::Array(messages));
    body.insert("stream".to_owned(), Value::Bool(true));
    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(function_tools(&request.tools)),
        );
    }

    let mut options = Map::new();
    if let Some(temperature) = request.temperature {
        let number = serde_json::Number::from_f64(f64::from(temperature)).ok_or_else(|| {
            ProviderError::InvalidRequest(format!(
                "temperature must be a finite number, got {temperature}"
            ))
        })?;
        options.insert("temperature".to_owned(), Value::Number(number));
    }
    if let Some(max_output_tokens) = request.max_output_tokens {
        options.insert("num_predict".to_owned(), Value::from(max_output_tokens));
    }
    if !request.stop_sequences.is_empty() {
        options.insert("stop".to_owned(), string_array(&request.stop_sequences));
    }
    if !options.is_empty() {
        body.insert("options".to_owned(), Value::Object(options));
    }

    Ok(Value::Object(body))
}

fn ollama_finish_reason(reason: Option<&str>) -> FinishReason {
    match reason {
        Some("stop") | None => FinishReason::Stop,
        Some("length") => FinishReason::Length,
        Some(other) => FinishReason::Other(other.to_owned()),
    }
}

#[derive(Default)]
struct StreamState {
    /// Next ProviderEvent tool-call index. Ollama tool calls have no stable
    /// index of their own, so indices are assigned in arrival order across the
    /// whole response.
    next_tool_index: u32,
    saw_tool_calls: bool,
}

fn stream_ndjson(
    mut reader: ResponseReader,
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
) -> Result<(), ProviderError> {
    let mut state = StreamState::default();

    while let Some(line) = reader.next_line()? {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(&line).map_err(|error| {
            ProviderError::Protocol(format!("invalid JSON line in Ollama stream: {error}"))
        })?;
        if !value.is_object() {
            return Err(ProviderError::Protocol(
                "Ollama stream line is not a JSON object".into(),
            ));
        }
        if let Some(error) = value.get("error").filter(|value| !value.is_null()) {
            let detail = error_detail(&error.to_string());
            return Err(ProviderError::Other(format!(
                "Ollama stream error: {detail}"
            )));
        }

        if let Some(message) = value.get("message") {
            if let Some(text) = message.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    emit(
                        sink,
                        cancellation,
                        ProviderEvent::TextDelta {
                            delta: text.to_owned(),
                        },
                    )?;
                }
            }
            if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
                for call in tool_calls {
                    let function = call.get("function").ok_or_else(|| {
                        ProviderError::Protocol("Ollama tool call has no function object".into())
                    })?;
                    let name = function
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            ProviderError::Protocol("Ollama tool call has no function name".into())
                        })?;
                    let id = call
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(ToolCallId::from);
                    let arguments = match function.get("arguments") {
                        Some(Value::String(text)) => text.clone(),
                        Some(Value::Null) | None => String::new(),
                        Some(arguments) => serde_json::to_string(arguments).map_err(|error| {
                            ProviderError::Protocol(format!(
                                "Ollama tool call arguments are not serializable JSON: {error}"
                            ))
                        })?,
                    };
                    let index = state.next_tool_index;
                    state.next_tool_index = state.next_tool_index.wrapping_add(1);
                    state.saw_tool_calls = true;
                    emit(
                        sink,
                        cancellation,
                        ProviderEvent::ToolCallDelta {
                            index,
                            id,
                            name: Some(name),
                            arguments_delta: arguments,
                        },
                    )?;
                }
            }
        }

        if value.get("done").and_then(Value::as_bool) == Some(true) {
            let input_tokens = value
                .get("prompt_eval_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let output_tokens = value.get("eval_count").and_then(Value::as_u64).unwrap_or(0);
            let usage = Usage::new(input_tokens, output_tokens);
            if value.get("prompt_eval_count").is_some() || value.get("eval_count").is_some() {
                emit(sink, cancellation, ProviderEvent::Usage { usage })?;
            }
            let reason = normalize_finish_reason(
                ollama_finish_reason(value.get("done_reason").and_then(Value::as_str)),
                state.saw_tool_calls,
            );
            emit(
                sink,
                cancellation,
                ProviderEvent::Finished {
                    finish_reason: reason,
                    usage,
                },
            )?;
            return Ok(());
        }
    }

    Err(ProviderError::Protocol(
        "Ollama stream ended without a done event".into(),
    ))
}
