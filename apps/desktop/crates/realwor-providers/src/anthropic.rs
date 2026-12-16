//! Anthropic Messages adapter.
//!
//! Speaks `POST {base}/v1/messages` with `stream: true` and consumes the
//! Anthropic SSE event stream. Supported events:
//!
//! * `message_start` (input/cache usage),
//! * `content_block_start` / `content_block_delta` for `text` and `tool_use`
//!   blocks (`text_delta` and `input_json_delta`),
//! * `message_delta` (stop reason and cumulative output usage),
//! * `message_stop` (emits the single `Finished` event),
//! * `ping` and `content_block_stop` (ignored),
//! * `error` (mapped to a [`ProviderError`]).
//!
//! Thinking (`thinking_delta`, `signature_delta`) and citation deltas are
//! ignored: they are not assistant-visible text. Unknown event types are
//! ignored for forward compatibility; malformed JSON or a stream that ends
//! before `message_stop` is a protocol error.
//!
//! No request is retried automatically.

use std::sync::Arc;

use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, ModelInfo, Provider, ProviderError,
    ProviderEvent, Role, StreamSink, ToolCallId, Usage,
};
use serde_json::{json, Map, Value};

use crate::common::{emit, normalize_finish_reason, string_array, MAX_ERROR_BODY_BYTES};
use crate::config::{apply_extra_headers, ProviderConfig};
use crate::error::{anthropic_error_from_kind, anthropic_error_parts, anthropic_http_error};
use crate::sse::{SseDecoder, SseEvent};
use crate::stream::{ResponseReader, CANCEL_POLL_INTERVAL};
use crate::transport::{HttpRequest, Transport, UreqTransport};

/// Streaming client for the Anthropic Messages API.
pub struct AnthropicProvider {
    config: ProviderConfig,
    transport: Arc<dyn Transport>,
    default_max_tokens: u32,
}

impl AnthropicProvider {
    /// Base URL of the public Anthropic API.
    pub const DEFAULT_BASE_URL: &'static str = "https://api.anthropic.com";

    /// Endpoint path appended to the configured base URL.
    pub const ENDPOINT_PATH: &'static str = "/v1/messages";

    /// Value sent in the `anthropic-version` header.
    pub const ANTHROPIC_VERSION: &'static str = "2023-06-01";

    /// `max_tokens` used when a [`ChatRequest`] does not set
    /// `max_output_tokens`. Anthropic requires the field, so a default is
    /// needed.
    pub const DEFAULT_MAX_TOKENS: u32 = 4096;

    /// Create a provider that uses the bundled pure-Rust HTTP transport.
    pub fn new(config: ProviderConfig) -> Self {
        Self::with_transport(config, Arc::new(UreqTransport::new()))
    }

    /// Create a provider with an explicit transport.
    pub fn with_transport(config: ProviderConfig, transport: Arc<dyn Transport>) -> Self {
        Self {
            config,
            transport,
            default_max_tokens: Self::DEFAULT_MAX_TOKENS,
        }
    }

    /// Set the `max_tokens` value used when the request does not specify
    /// `max_output_tokens`.
    pub fn with_default_max_tokens(mut self, max_tokens: u32) -> Self {
        self.default_max_tokens = max_tokens;
        self
    }

    /// The configuration this provider was built with.
    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn provider_id(&self) -> &str {
        self.config.provider_id().unwrap_or("anthropic")
    }

    fn request_headers(&self) -> Result<Vec<(String, String)>, ProviderError> {
        let mut headers = vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("accept".to_owned(), "text/event-stream".to_owned()),
            (
                "anthropic-version".to_owned(),
                Self::ANTHROPIC_VERSION.to_owned(),
            ),
        ];

        let has_extra_auth = self.config.headers().iter().any(|(name, _)| {
            name.eq_ignore_ascii_case("x-api-key") || name.eq_ignore_ascii_case("authorization")
        });
        if let Some(api_key) = self.config.api_key() {
            headers.push(("x-api-key".to_owned(), api_key.to_owned()));
        } else if !has_extra_auth {
            return Err(ProviderError::Authentication(
                "Anthropic API key is not configured (use with_api_key or an x-api-key/authorization header)"
                    .into(),
            ));
        }

        // Extra headers are applied last, so a configured x-api-key or
        // anthropic-version header overrides the defaults.
        apply_extra_headers(&mut headers, self.config.headers());
        Ok(headers)
    }
}

impl Provider for AnthropicProvider {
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
        let body = build_request_json(request, self.default_max_tokens)?;
        let url = self.config.endpoint(Self::ENDPOINT_PATH)?;
        let body = serde_json::to_string(&body).map_err(|error| {
            ProviderError::InvalidRequest(format!("failed to serialize request body: {error}"))
        })?;
        let http_request = HttpRequest {
            url,
            headers: self.request_headers()?,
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
            return Err(anthropic_http_error(
                status,
                &headers,
                &text,
                &request.model,
            ));
        }

        let content_type = reader
            .header("content-type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if content_type.contains("application/json") && !content_type.contains("event-stream") {
            // A non-streaming Messages response has a different shape; we do
            // not accept it because the contract requires Finished with usage
            // and stop_reason, which the JSON shape also has, but streaming was
            // explicitly requested. Report a clear protocol error instead of
            // misparsing it as SSE.
            let body = reader.read_to_end_up_to(MAX_ERROR_BODY_BYTES)?;
            let text = String::from_utf8_lossy(&body);
            return Err(ProviderError::Protocol(format!(
                "Anthropic returned a non-streaming JSON response where SSE was expected: {}",
                crate::error::truncate_text(text.trim(), 256)
            )));
        }

        stream_anthropic_sse(reader, &request.model, sink, cancellation)
    }
}

/// Serialize a [`ChatRequest`] as an Anthropic Messages body.
fn build_request_json(
    request: &ChatRequest,
    default_max_tokens: u32,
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

    let mut system_parts = Vec::new();
    let mut messages: Vec<Value> = Vec::new();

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
                if !text.is_empty() {
                    system_parts.push(text);
                }
            }
            Role::User => {
                let mut blocks = Vec::new();
                for block in &message.content {
                    match block {
                        Content::Text { text } => {
                            blocks.push(json!({ "type": "text", "text": text }))
                        }
                        Content::ToolResult {
                            call_id,
                            content,
                            is_error,
                        } => blocks.push(tool_result_block(call_id, content, *is_error)),
                        Content::ToolCall { .. } => {
                            return Err(ProviderError::InvalidRequest(
                                "user message may not contain tool_call blocks for Anthropic"
                                    .into(),
                            ))
                        }
                    }
                }
                push_anthropic_message(&mut messages, "user", blocks);
            }
            Role::Assistant => {
                let mut blocks = Vec::new();
                for block in &message.content {
                    match block {
                        Content::Text { text } => {
                            blocks.push(json!({ "type": "text", "text": text }))
                        }
                        Content::ToolCall {
                            id,
                            name,
                            arguments,
                        } => blocks.push(json!({
                            "type": "tool_use",
                            "id": id.as_str(),
                            "name": name,
                            "input": arguments
                        })),
                        Content::ToolResult { .. } => return Err(ProviderError::InvalidRequest(
                            "assistant message may not contain tool_result blocks for Anthropic"
                                .into(),
                        )),
                    }
                }
                push_anthropic_message(&mut messages, "assistant", blocks);
            }
            Role::Tool => {
                let mut blocks = Vec::new();
                for block in &message.content {
                    match block {
                        Content::ToolResult {
                            call_id,
                            content,
                            is_error,
                        } => blocks.push(tool_result_block(call_id, content, *is_error)),
                        // Be lenient and keep any text accompanying a tool
                        // result; Anthropic user turns may mix text and
                        // tool_result blocks.
                        Content::Text { text } => {
                            blocks.push(json!({ "type": "text", "text": text }))
                        }
                        Content::ToolCall { .. } => {
                            return Err(ProviderError::InvalidRequest(
                                "tool message may not contain tool_call blocks for Anthropic"
                                    .into(),
                            ))
                        }
                    }
                }
                push_anthropic_message(&mut messages, "user", blocks);
            }
        }
    }

    if messages.is_empty() {
        return Err(ProviderError::InvalidRequest(
            "Anthropic request has no user or assistant messages".into(),
        ));
    }

    let max_tokens = request.max_output_tokens.unwrap_or(default_max_tokens);
    if max_tokens == 0 {
        return Err(ProviderError::InvalidRequest(
            "Anthropic max_tokens must be greater than zero".into(),
        ));
    }

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(request.model.clone()));
    body.insert("max_tokens".to_owned(), Value::from(max_tokens));
    body.insert("messages".to_owned(), Value::Array(messages));
    body.insert("stream".to_owned(), Value::Bool(true));
    if !system_parts.is_empty() {
        body.insert(
            "system".to_owned(),
            Value::String(system_parts.join("\n\n")),
        );
    }
    if !request.tools.is_empty() {
        let tools = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.parameters
                })
            })
            .collect();
        body.insert("tools".to_owned(), Value::Array(tools));
    }
    if let Some(temperature) = request.temperature {
        let number = serde_json::Number::from_f64(f64::from(temperature)).ok_or_else(|| {
            ProviderError::InvalidRequest(format!(
                "temperature must be a finite number, got {temperature}"
            ))
        })?;
        body.insert("temperature".to_owned(), Value::Number(number));
    }
    if !request.stop_sequences.is_empty() {
        body.insert(
            "stop_sequences".to_owned(),
            string_array(&request.stop_sequences),
        );
    }
    Ok(Value::Object(body))
}

/// Append content blocks to the last message when it has the same role and
/// start a new message otherwise. Anthropic expects user and assistant turns
/// to alternate; tool results are user turns, so merging keeps the transcript
/// valid.
fn push_anthropic_message(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last.get("role").and_then(Value::as_str) == Some(role) {
            if let Some(content) = last.get_mut("content").and_then(Value::as_array_mut) {
                content.extend(blocks);
                return;
            }
        }
    }
    messages.push(json!({ "role": role, "content": blocks }));
}

fn tool_result_block(call_id: &ToolCallId, content: &str, is_error: bool) -> Value {
    let mut block = json!({
        "type": "tool_result",
        "tool_use_id": call_id.as_str(),
        "content": content
    });
    if is_error {
        block["is_error"] = Value::Bool(true);
    }
    block
}

fn anthropic_finish_reason(reason: &str) -> FinishReason {
    match reason {
        "end_turn" | "stop_sequence" => FinishReason::Stop,
        "max_tokens" => FinishReason::Length,
        "tool_use" => FinishReason::ToolCalls,
        "refusal" => FinishReason::ContentFilter,
        other => FinishReason::Other(other.to_owned()),
    }
}

/// Update cumulative usage from an Anthropic usage object.
///
/// Anthropic reports `input_tokens` excluding cache tokens, while
/// [`Usage::input_tokens`] includes them. Cache-read tokens are tracked in
/// `cached_input_tokens`; cache-creation tokens are billed as input and have no
/// dedicated field, so they are folded into `input_tokens`.
fn apply_anthropic_usage(usage: &mut Usage, value: &Value, initial: bool) -> bool {
    let input = value.get("input_tokens").and_then(Value::as_u64);
    let cache_read = value.get("cache_read_input_tokens").and_then(Value::as_u64);
    let cache_creation = value
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64);
    let has_input_fields = input.is_some() || cache_read.is_some() || cache_creation.is_some();

    let mut recognized = false;
    // Input-side counts are authoritative in `message_start`. Later events
    // normally carry only `output_tokens`; update input only if an initial
    // event never supplied it.
    if has_input_fields && (initial || usage.input_tokens == 0) {
        let uncached = input.unwrap_or(0);
        let read = cache_read.unwrap_or(0);
        let creation = cache_creation.unwrap_or(0);
        usage.input_tokens = uncached.saturating_add(read).saturating_add(creation);
        usage.cached_input_tokens = read;
        recognized = true;
    }
    if let Some(output) = value.get("output_tokens").and_then(Value::as_u64) {
        usage.output_tokens = output;
        recognized = true;
    }
    recognized
}

#[derive(Default)]
struct StreamState {
    usage: Usage,
    stop_reason: Option<FinishReason>,
    saw_tool_use: bool,
}

fn stream_anthropic_sse(
    mut reader: ResponseReader,
    model: &str,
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
        if process_event(&event, model, &mut state, sink, cancellation)? {
            return Ok(());
        }
    }

    Err(ProviderError::Protocol(
        "Anthropic stream ended without a message_stop event".into(),
    ))
}

/// Handle one SSE event. Returns `Ok(true)` after `message_stop` has emitted
/// `Finished`.
fn process_event(
    event: &SseEvent,
    model: &str,
    state: &mut StreamState,
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
) -> Result<bool, ProviderError> {
    let data_text = event.data.trim();
    if data_text.is_empty() {
        return Ok(false);
    }
    let data: Value = serde_json::from_str(data_text).map_err(|error| {
        ProviderError::Protocol(format!("invalid JSON in Anthropic stream event: {error}"))
    })?;
    if !data.is_object() {
        return Err(ProviderError::Protocol(
            "Anthropic stream event is not a JSON object".into(),
        ));
    }
    let kind = data
        .get("type")
        .and_then(Value::as_str)
        .or(event.event.as_deref());
    let Some(kind) = kind else {
        return Err(ProviderError::Protocol(
            "Anthropic stream event has no type".into(),
        ));
    };

    match kind {
        "message_start" => {
            let message = data.get("message").ok_or_else(|| {
                ProviderError::Protocol("Anthropic message_start is missing message".into())
            })?;
            if let Some(usage) = message.get("usage").filter(|value| value.is_object()) {
                if apply_anthropic_usage(&mut state.usage, usage, true) {
                    emit(
                        sink,
                        cancellation,
                        ProviderEvent::Usage { usage: state.usage },
                    )?;
                }
            }
        }
        "content_block_start" => {
            let index = content_block_index(&data)?;
            let block = data.get("content_block").ok_or_else(|| {
                ProviderError::Protocol(
                    "Anthropic content_block_start is missing content_block".into(),
                )
            })?;
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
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
                }
                Some("tool_use") => {
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            ProviderError::Protocol(format!(
                                "Anthropic tool_use block at index {index} has no name"
                            ))
                        })?;
                    let id = block
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(ToolCallId::from);
                    // In streaming the initial input is normally `{}` and the
                    // arguments arrive through `input_json_delta`. Some gateways
                    // may supply complete input up front; emit that as the
                    // initial arguments fragment, but never emit `{}` ahead of
                    // later deltas.
                    let arguments = match block.get("input") {
                        None | Some(Value::Null) => String::new(),
                        Some(Value::Object(map)) if map.is_empty() => String::new(),
                        Some(input) => serde_json::to_string(input).map_err(|error| {
                            ProviderError::Protocol(format!(
                                "Anthropic tool_use input is not serializable JSON: {error}"
                            ))
                        })?,
                    };
                    state.saw_tool_use = true;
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
                // `thinking`, `redacted_thinking`, server tool blocks and
                // unknown block types are not assistant-visible content.
                _ => {}
            }
        }
        "content_block_delta" => {
            let index = content_block_index(&data)?;
            let delta = data.get("delta").ok_or_else(|| {
                ProviderError::Protocol("Anthropic content_block_delta is missing delta".into())
            })?;
            match delta.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    if let Some(text) = delta.get("text").and_then(Value::as_str) {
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
                }
                Some("input_json_delta") => {
                    if let Some(partial_json) = delta.get("partial_json").and_then(Value::as_str) {
                        if !partial_json.is_empty() {
                            state.saw_tool_use = true;
                            emit(
                                sink,
                                cancellation,
                                ProviderEvent::ToolCallDelta {
                                    index,
                                    id: None,
                                    name: None,
                                    arguments_delta: partial_json.to_owned(),
                                },
                            )?;
                        }
                    }
                }
                // `thinking_delta`, `signature_delta` and citation deltas are
                // intentionally ignored.
                _ => {}
            }
        }
        "message_delta" => {
            if let Some(reason) = data.pointer("/delta/stop_reason").and_then(Value::as_str) {
                state.stop_reason = Some(anthropic_finish_reason(reason));
            }
            if let Some(usage) = data.get("usage").filter(|value| value.is_object()) {
                if apply_anthropic_usage(&mut state.usage, usage, false) {
                    emit(
                        sink,
                        cancellation,
                        ProviderEvent::Usage { usage: state.usage },
                    )?;
                }
            }
        }
        "message_stop" => {
            let reason = normalize_finish_reason(
                state.stop_reason.take().unwrap_or(FinishReason::Stop),
                state.saw_tool_use,
            );
            emit(
                sink,
                cancellation,
                ProviderEvent::Finished {
                    finish_reason: reason,
                    usage: state.usage,
                },
            )?;
            return Ok(true);
        }
        "error" => {
            let (kind, message) = anthropic_error_parts(&data.to_string());
            return Err(anthropic_error_from_kind(kind.as_deref(), message, model));
        }
        // `ping`, `content_block_stop` and future event types carry nothing
        // the provider contract needs.
        _ => {}
    }
    Ok(false)
}

fn content_block_index(data: &Value) -> Result<u32, ProviderError> {
    let index = data.get("index").and_then(Value::as_u64).ok_or_else(|| {
        ProviderError::Protocol("Anthropic content block event has no index".into())
    })?;
    u32::try_from(index).map_err(|_| {
        ProviderError::Protocol("Anthropic content block index is out of range".into())
    })
}
