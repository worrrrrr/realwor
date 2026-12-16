//! OpenAI-compatible Chat Completions adapter.
//!
//! Speaks the streaming `POST {base}/chat/completions` protocol used by
//! OpenAI and by most "OpenAI-compatible" servers (vLLM, llama.cpp server,
//! LM Studio, OpenRouter, Together, Groq, ...). It supports:
//!
//! * SSE streaming text deltas and `finish_reason` mapping,
//! * tool-call deltas aggregated by `index` (id/name once, arguments split),
//! * usage from the final `choices: []` chunk (including cached-input and
//!   reasoning-token details),
//! * a complete JSON response as a fallback when the server ignores
//!   `stream: true` and answers with `content-type: application/json`.
//!
//! `stream_options: {"include_usage": true}` is sent by default so OpenAI
//! reports usage while streaming; use
//! [`OpenAiProvider::with_stream_usage`] to disable it for servers that reject
//! the field.
//!
//! No request is retried automatically, in particular no tool call is ever
//! re-sent.

use std::sync::Arc;

use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, Message, ModelInfo, Provider,
    ProviderError, ProviderEvent, Role, StreamSink, ToolCallId, Usage,
};
use serde_json::{json, Map, Value};

use crate::common::{
    emit, function_tools, normalize_finish_reason, string_array, MAX_ERROR_BODY_BYTES,
    MAX_JSON_BODY_BYTES,
};
use crate::config::{apply_extra_headers, ProviderConfig};
use crate::error::{classify_http_error, error_detail};
use crate::sse::{SseDecoder, SseEvent};
use crate::stream::{ResponseReader, CANCEL_POLL_INTERVAL};
use crate::transport::{HttpRequest, Transport, UreqTransport};

/// Streaming client for an OpenAI-compatible Chat Completions endpoint.
pub struct OpenAiProvider {
    config: ProviderConfig,
    transport: Arc<dyn Transport>,
    include_stream_usage: bool,
}

impl OpenAiProvider {
    /// Base URL used by [`OpenAiProvider::new`] callers if they want the
    /// default OpenAI endpoint. A local or third-party server uses its own URL.
    pub const DEFAULT_BASE_URL: &'static str = "https://api.openai.com/v1";

    /// Endpoint path appended to the configured base URL.
    pub const ENDPOINT_PATH: &'static str = "/chat/completions";

    /// Create a provider that uses the bundled pure-Rust HTTP transport.
    ///
    /// The base URL should include the version prefix, for example
    /// `https://api.openai.com/v1` or `http://localhost:8080/v1`.
    pub fn new(config: ProviderConfig) -> Self {
        Self::with_transport(config, Arc::new(UreqTransport::new()))
    }

    /// Create a provider with an explicit transport (used for tests and for a
    /// shared `ureq` agent).
    pub fn with_transport(config: ProviderConfig, transport: Arc<dyn Transport>) -> Self {
        Self {
            config,
            transport,
            include_stream_usage: true,
        }
    }

    /// Enable or disable `stream_options: {"include_usage": true}`.
    ///
    /// Enabled by default. Disable it for compatible servers that reject
    /// `stream_options`; usage then remains zero unless the server sends it
    /// anyway.
    pub fn with_stream_usage(mut self, include_stream_usage: bool) -> Self {
        self.include_stream_usage = include_stream_usage;
        self
    }

    /// The configuration this provider was built with.
    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn provider_id(&self) -> &str {
        self.config.provider_id().unwrap_or("openai")
    }

    fn request_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("accept".to_owned(), "text/event-stream".to_owned()),
        ];
        if let Some(api_key) = self.config.api_key() {
            headers.push(("authorization".to_owned(), format!("Bearer {api_key}")));
        }
        apply_extra_headers(&mut headers, self.config.headers());
        headers
    }
}

impl Provider for OpenAiProvider {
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
        let body = build_request_json(request, self.include_stream_usage)?;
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

        let content_type = reader
            .header("content-type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if content_type.contains("application/json") && !content_type.contains("event-stream") {
            // Some compatible servers ignore `stream: true` and answer with a
            // regular ChatCompletion object. Accept it rather than failing.
            let body = reader.read_to_end_up_to(MAX_JSON_BODY_BYTES)?;
            let value: Value = serde_json::from_slice(&body).map_err(|error| {
                ProviderError::Protocol(format!("invalid JSON response body: {error}"))
            })?;
            return finish_from_json(&value, sink, cancellation);
        }

        stream_sse(reader, sink, cancellation)
    }
}

/// Serialize a [`ChatRequest`] as an OpenAI Chat Completions body.
fn build_request_json(
    request: &ChatRequest,
    include_stream_usage: bool,
) -> Result<Value, ProviderError> {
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

    let messages = messages_to_json(&request.messages)?;
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert("messages".to_owned(), Value::Array(messages));
    body.insert("stream".to_owned(), Value::Bool(true));
    if include_stream_usage {
        body.insert(
            "stream_options".to_owned(),
            json!({ "include_usage": true }),
        );
    }
    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(function_tools(&request.tools)),
        );
    }
    if let Some(temperature) = request.temperature {
        let number = serde_json::Number::from_f64(f64::from(temperature)).ok_or_else(|| {
            ProviderError::InvalidRequest(format!(
                "temperature must be a finite number, got {temperature}"
            ))
        })?;
        body.insert("temperature".to_owned(), Value::Number(number));
    }
    if let Some(max_tokens) = request.max_output_tokens {
        body.insert("max_tokens".to_owned(), Value::from(max_tokens));
    }
    if !request.stop_sequences.is_empty() {
        body.insert("stop".to_owned(), string_array(&request.stop_sequences));
    }
    Ok(Value::Object(body))
}

fn messages_to_json(messages: &[Message]) -> Result<Vec<Value>, ProviderError> {
    let mut out = Vec::with_capacity(messages.len());
    for message in messages {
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
                out.push(json!({ "role": "system", "content": text }));
            }
            Role::User => {
                let mut text = String::new();
                for block in &message.content {
                    match block {
                        Content::Text { text: part } => text.push_str(part),
                        _ => return Err(ProviderError::InvalidRequest(
                            "user message may only contain text blocks for OpenAI Chat Completions"
                                .into(),
                        )),
                    }
                }
                out.push(json!({ "role": "user", "content": text }));
            }
            Role::Assistant => {
                let mut text = String::new();
                let mut tool_calls = Vec::new();
                for block in &message.content {
                    match block {
                        Content::Text { text: part } => text.push_str(part),
                        Content::ToolCall {
                            id,
                            name,
                            arguments,
                        } => {
                            let arguments = serde_json::to_string(arguments).map_err(|error| {
                                ProviderError::InvalidRequest(format!(
                                    "tool call arguments are not serializable JSON: {error}"
                                ))
                            })?;
                            tool_calls.push(json!({
                                "id": id.as_str(),
                                "type": "function",
                                "function": { "name": name, "arguments": arguments }
                            }));
                        }
                        Content::ToolResult { .. } => {
                            return Err(ProviderError::InvalidRequest(
                                "assistant message may not contain tool_result blocks".into(),
                            ))
                        }
                    }
                }
                if tool_calls.is_empty() {
                    out.push(json!({ "role": "assistant", "content": text }));
                } else {
                    let content = if text.is_empty() {
                        Value::Null
                    } else {
                        Value::String(text)
                    };
                    out.push(json!({
                        "role": "assistant",
                        "content": content,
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
                            out.push(json!({
                                "role": "tool",
                                "tool_call_id": call_id.as_str(),
                                "content": content
                            }));
                        }
                        _ => {
                            return Err(ProviderError::InvalidRequest(
                                "tool message may only contain tool_result blocks for OpenAI Chat Completions"
                                    .into(),
                            ))
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

fn parse_usage(value: &Value) -> Usage {
    let field = |name: &str| value.get(name).and_then(Value::as_u64).unwrap_or(0);
    Usage {
        input_tokens: field("prompt_tokens"),
        output_tokens: field("completion_tokens"),
        cached_input_tokens: value
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        reasoning_tokens: value
            .pointer("/completion_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    }
}

fn openai_finish_reason(reason: &str) -> FinishReason {
    match reason {
        "stop" => FinishReason::Stop,
        "length" => FinishReason::Length,
        "tool_calls" | "function_call" => FinishReason::ToolCalls,
        "content_filter" => FinishReason::ContentFilter,
        "cancelled" | "canceled" => FinishReason::Cancelled,
        other => FinishReason::Other(other.to_owned()),
    }
}

#[derive(Default)]
struct StreamState {
    finish_reason: Option<FinishReason>,
    usage: Usage,
    saw_tool_calls: bool,
}

fn stream_sse(
    mut reader: ResponseReader,
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
) -> Result<(), ProviderError> {
    let mut decoder = SseDecoder::new();
    let mut state = StreamState::default();

    loop {
        let line = reader.next_line()?;
        let at_eof = line.is_none();
        let event = match line {
            Some(line) => decoder.push_line(&line),
            None => decoder.finish(),
        };
        let Some(event) = event else {
            if at_eof {
                break;
            }
            continue;
        };
        if process_sse_event(&event, &mut state, sink, cancellation)? {
            break;
        }
    }

    let Some(reason) = state.finish_reason else {
        return Err(ProviderError::Protocol(
            "OpenAI stream ended without a finish_reason".into(),
        ));
    };
    let reason = normalize_finish_reason(reason, state.saw_tool_calls);
    emit(
        sink,
        cancellation,
        ProviderEvent::Finished {
            finish_reason: reason,
            usage: state.usage,
        },
    )
}

/// Handle one SSE event. Returns `Ok(true)` when `[DONE]` ended the stream.
fn process_sse_event(
    event: &SseEvent,
    state: &mut StreamState,
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
) -> Result<bool, ProviderError> {
    let data = event.data.trim();
    if data.is_empty() {
        return Ok(false);
    }
    if data == "[DONE]" {
        return Ok(true);
    }
    let chunk: Value = serde_json::from_str(data).map_err(|error| {
        ProviderError::Protocol(format!("invalid JSON in OpenAI stream chunk: {error}"))
    })?;
    if !chunk.is_object() {
        return Err(ProviderError::Protocol(
            "OpenAI stream chunk is not a JSON object".into(),
        ));
    }
    if let Some(error) = chunk.get("error").filter(|value| !value.is_null()) {
        let detail = error_detail(&error.to_string());
        return Err(ProviderError::Other(format!(
            "OpenAI stream error: {detail}"
        )));
    }

    if let Some(usage) = chunk.get("usage").filter(|value| value.is_object()) {
        state.usage = parse_usage(usage);
        emit(
            sink,
            cancellation,
            ProviderEvent::Usage { usage: state.usage },
        )?;
    }

    let Some(choices) = chunk.get("choices").and_then(Value::as_array) else {
        return Ok(false);
    };
    for choice in choices {
        // We always request a single completion. Some gateways still add
        // extra choices; only position 0 is meaningful for this contract.
        if choice
            .get("index")
            .and_then(Value::as_u64)
            .is_some_and(|index| index != 0)
        {
            continue;
        }
        if let Some(delta) = choice.get("delta") {
            if let Some(text) = delta.get("content").and_then(Value::as_str) {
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
            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for (position, call) in tool_calls.iter().enumerate() {
                    let index = match call.get("index").and_then(Value::as_u64) {
                        Some(index) => u32::try_from(index).map_err(|_| {
                            ProviderError::Protocol("OpenAI tool call index is out of range".into())
                        })?,
                        None => position as u32,
                    };
                    let id = call
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(ToolCallId::from);
                    let function = call.get("function");
                    let name = function
                        .and_then(|function| function.get("name"))
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned);
                    let arguments = function
                        .and_then(|function| function.get("arguments"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if id.is_none() && name.is_none() && arguments.is_empty() {
                        continue;
                    }
                    state.saw_tool_calls = true;
                    emit(
                        sink,
                        cancellation,
                        ProviderEvent::ToolCallDelta {
                            index,
                            id,
                            name,
                            arguments_delta: arguments,
                        },
                    )?;
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            state.finish_reason = Some(openai_finish_reason(reason));
        }
    }
    Ok(false)
}

/// Handle a complete (non-streaming) ChatCompletion object.
fn finish_from_json(
    value: &Value,
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
) -> Result<(), ProviderError> {
    if let Some(error) = value.get("error").filter(|value| !value.is_null()) {
        let detail = error_detail(&error.to_string());
        return Err(ProviderError::Other(format!(
            "OpenAI response error: {detail}"
        )));
    }
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| ProviderError::Protocol("OpenAI response has no choices".into()))?;
    let message = choice
        .get("message")
        .ok_or_else(|| ProviderError::Protocol("OpenAI response choice has no message".into()))?;

    let mut usage = Usage::default();
    if let Some(value) = value.get("usage").filter(|value| value.is_object()) {
        usage = parse_usage(value);
        emit(sink, cancellation, ProviderEvent::Usage { usage })?;
    }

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

    let mut saw_tool_calls = false;
    if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (position, call) in tool_calls.iter().enumerate() {
            let function = call.get("function");
            let name = function
                .and_then(|function| function.get("name"))
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| {
                    ProviderError::Protocol(format!(
                        "OpenAI tool call at position {position} has no function name"
                    ))
                })?;
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(ToolCallId::from);
            let arguments = function
                .and_then(|function| function.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            saw_tool_calls = true;
            emit(
                sink,
                cancellation,
                ProviderEvent::ToolCallDelta {
                    index: position as u32,
                    id,
                    name: Some(name),
                    arguments_delta: arguments,
                },
            )?;
        }
    }

    let reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .ok_or_else(|| ProviderError::Protocol("OpenAI response has no finish_reason".into()))?;
    let reason = normalize_finish_reason(openai_finish_reason(reason), saw_tool_calls);
    emit(
        sink,
        cancellation,
        ProviderEvent::Finished {
            finish_reason: reason,
            usage,
        },
    )
}
