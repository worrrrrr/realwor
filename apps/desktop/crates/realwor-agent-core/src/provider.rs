//! Provider contract for chat models.
//!
//! # Why a synchronous streaming trait?
//!
//! This crate defines providers as an **object-safe, synchronous streaming
//! interface** rather than an async one:
//!
//! * The workspace has no async runtime dependency; a `async_trait`/boxed-future
//!   contract would force every provider crate and the runtime to agree on an
//!   executor before the provider exists.
//! * Streaming is expressed with a callback sink ([`StreamSink`]) plus a
//!   [`CancellationToken`]. The runtime can run a blocking provider call on a
//!   dedicated worker thread and forward events to the UI, which keeps the
//!   transport (plain sockets, TLS, subprocess, test fakes) completely free.
//! * A provider that is already async internally can block on its own runtime
//!   inside `stream_chat`, or the runtime can wrap the call in its own task;
//!   the contract does not dictate either.
//!
//! This crate performs **no network I/O** and ships no provider
//! implementations. Provider crates own authentication, HTTP/SSE, retries and
//! wire-format translation.
//!
//! # Contract
//!
//! 1. [`Provider::stream_chat`] calls `sink.on_event` for every event produced
//!    by one model call, in order.
//! 2. It must poll the [`CancellationToken`] at safe points (at least before
//!    starting and between events) and, when cancelled or when the sink returns
//!    [`StreamControl::Cancel`], stop promptly and return
//!    [`ProviderError::Cancelled`].
//! 3. A successful stream ends with exactly one [`ProviderEvent::Finished`]
//!    event carrying the final finish reason and usage. Events must not be
//!    emitted after `Finished`.
//! 4. The convenience method [`Provider::complete`] drains the stream and
//!    assembles a [`ChatResponse`]; it is available on trait objects too.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::cancel::CancellationToken;
use crate::ids::{RunId, SessionId, ToolCallId};
use crate::message::{Content, Message};
use crate::tool::ToolSpec;
use crate::usage::Usage;

/// Information about a model exposed by a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    /// Model id as sent in [`ChatRequest::model`].
    pub id: String,
    /// Provider id, matching [`Provider::id`].
    pub provider: String,
    /// Human-readable model name, if different from `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Maximum context window in tokens, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// Maximum output tokens per response, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    /// Whether the model can call tools.
    #[serde(default)]
    pub supports_tools: bool,
    /// Whether the model supports streaming responses.
    #[serde(default)]
    pub supports_streaming: bool,
}

impl ModelInfo {
    /// Create model info for a streaming model. Tool support defaults to
    /// `false`; use [`ModelInfo::with_tools`] to opt in.
    pub fn new(provider: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            provider: provider.into(),
            display_name: None,
            context_window: None,
            max_output_tokens: None,
            supports_tools: false,
            supports_streaming: true,
        }
    }

    /// Set the human-readable model name.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = Some(display_name.into());
        self
    }

    /// Set the context window size.
    pub fn with_context_window(mut self, tokens: u32) -> Self {
        self.context_window = Some(tokens);
        self
    }

    /// Set the maximum output tokens per response.
    pub fn with_max_output_tokens(mut self, tokens: u32) -> Self {
        self.max_output_tokens = Some(tokens);
        self
    }

    /// Mark the model as supporting tool calls.
    pub fn with_tools(mut self) -> Self {
        self.supports_tools = true;
        self
    }
}

/// Why the model stopped generating.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    /// The model finished its turn naturally.
    Stop,
    /// The output token limit was reached.
    Length,
    /// The model requested one or more tool calls.
    ToolCalls,
    /// Output was stopped by a content filter.
    ContentFilter,
    /// Generation was cancelled.
    Cancelled,
    /// Any provider-specific reason not covered above.
    Other(String),
}

/// One request to a model.
///
/// `messages` is the whole conversation transcript, including any system
/// message, in chronological order. Providers translate it to their wire
/// format and ignore storage-only fields (message ids, timestamps, session and
/// run ids). `tools` are the tool specs the model may call. `session_id` and
/// `run_id` are optional correlation metadata for tracing and caching.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    /// Model id, as listed by [`Provider::models`].
    pub model: String,
    /// Conversation transcript in chronological order.
    pub messages: Vec<Message>,
    /// Tools the model may call in this request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// Sampling temperature, if the provider supports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Maximum output tokens for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    /// Stop sequences, if any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop_sequences: Vec<String>,
    /// Session this request belongs to, for tracing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    /// Run this request belongs to, for tracing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
}

impl ChatRequest {
    /// Create a request for `model` with a transcript and no tools.
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            tools: Vec::new(),
            temperature: None,
            max_output_tokens: None,
            stop_sequences: Vec::new(),
            session_id: None,
            run_id: None,
        }
    }

    /// Attach tool specs.
    pub fn with_tools(mut self, tools: Vec<ToolSpec>) -> Self {
        self.tools = tools;
        self
    }

    /// Set the sampling temperature.
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// Set the maximum output tokens.
    pub fn with_max_output_tokens(mut self, max_output_tokens: u32) -> Self {
        self.max_output_tokens = Some(max_output_tokens);
        self
    }

    /// Set stop sequences.
    pub fn with_stop_sequences(mut self, stop_sequences: Vec<String>) -> Self {
        self.stop_sequences = stop_sequences;
        self
    }

    /// Associate the request with a session.
    pub fn with_session(mut self, session_id: SessionId) -> Self {
        self.session_id = Some(session_id);
        self
    }

    /// Associate the request with a run.
    pub fn with_run(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }
}

/// A complete, non-streaming view of one assistant response.
///
/// `content` contains [`Content::Text`] and [`Content::ToolCall`] blocks in
/// the order they were assembled (text first, then tool calls by delta index).
/// It can be placed directly into a [`Message`] with role
/// [`crate::Role::Assistant`]. A provider that wants to return a structured
/// assistant message can do so; the runtime owns id assignment and persistence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatResponse {
    /// Assistant content blocks.
    pub content: Vec<Content>,
    /// Why generation stopped.
    pub finish_reason: FinishReason,
    /// Token usage for this model call.
    #[serde(default)]
    pub usage: Usage,
}

impl ChatResponse {
    /// Concatenate all text blocks of the response.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for block in &self.content {
            if let Content::Text { text: part } = block {
                text.push_str(part);
            }
        }
        text
    }
}

/// An incremental event produced while a model call streams.
///
/// Serialized as a JSON object tagged by `"type"`: `"text_delta"`,
/// `"tool_call_delta"`, `"usage"` or `"finished"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProviderEvent {
    /// A chunk of assistant text to append to the current text output.
    TextDelta {
        /// Text fragment; concatenate fragments in arrival order.
        delta: String,
    },
    /// A chunk of a tool call at position `index`.
    ///
    /// `id` and `name`, when present, describe the call as a whole and replace
    /// any previous value; providers should send them once (normally on the
    /// first delta for the call). `arguments_delta` is appended to the
    /// arguments JSON text; the concatenation must be valid JSON when the
    /// stream ends (an empty concatenation means `{}`). Multiple calls are
    /// distinguished by `index` and may be interleaved.
    ToolCallDelta {
        /// Position of the tool call in the response (provider assigned).
        index: u32,
        /// Stable id for the call. If no event ever supplies one,
        /// [`Provider::complete`] generates a fresh [`ToolCallId`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<ToolCallId>,
        /// Full tool name when (re)supplied.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Fragment of the JSON arguments to append.
        #[serde(default)]
        arguments_delta: String,
    },
    /// Cumulative usage observed so far for this call.
    Usage {
        /// Token usage totals so far.
        usage: Usage,
    },
    /// Final event of a successful stream. Must be emitted exactly once.
    Finished {
        /// Why generation stopped.
        finish_reason: FinishReason,
        /// Final token usage for the call.
        usage: Usage,
    },
}

/// What a [`StreamSink`] wants the provider to do after receiving an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamControl {
    /// Keep streaming.
    Continue,
    /// Stop now; the provider should return [`ProviderError::Cancelled`].
    Cancel,
}

/// Receiver for a provider's streaming events.
///
/// A sink is synchronous and need not be `Send`; the provider calls it on the
/// same thread as `stream_chat`. Returning [`StreamControl::Cancel`] asks the
/// provider to stop promptly. Sinks should be cheap: the provider may be
/// holding a transport connection open while calling `on_event`.
pub trait StreamSink {
    /// Receive one event. Called in stream order, never after `Finished`.
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl;
}

/// Error produced by a provider call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    /// The call was cancelled through the token or the sink.
    Cancelled,
    /// The provider or model does not support the requested feature.
    Unsupported(String),
    /// The request was malformed or unsupported by this provider.
    InvalidRequest(String),
    /// Authentication or authorization failed.
    Authentication(String),
    /// The requested model id is unknown to the provider.
    ModelNotFound(String),
    /// The provider rate-limited the request.
    RateLimited {
        /// Delay suggested by the provider, if any.
        retry_after_ms: Option<u64>,
    },
    /// A network or transport failure.
    Transport(String),
    /// The provider returned a malformed or incomplete response.
    Protocol(String),
    /// Any other provider failure.
    Other(String),
}

impl ProviderError {
    /// Whether retrying the same request may succeed. Cancellation, invalid
    /// requests, authentication failures and protocol bugs are not retryable;
    /// transport failures and rate limits are.
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::Transport(_))
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("provider call cancelled"),
            Self::Unsupported(message) => {
                write!(formatter, "unsupported provider operation: {message}")
            }
            Self::InvalidRequest(message) => {
                write!(formatter, "invalid provider request: {message}")
            }
            Self::Authentication(message) => {
                write!(formatter, "provider authentication failed: {message}")
            }
            Self::ModelNotFound(model) => write!(formatter, "model not found: {model}"),
            Self::RateLimited { retry_after_ms } => match retry_after_ms {
                Some(ms) => write!(
                    formatter,
                    "provider rate limited request (retry after {ms} ms)"
                ),
                None => formatter.write_str("provider rate limited request"),
            },
            Self::Transport(message) => write!(formatter, "provider transport error: {message}"),
            Self::Protocol(message) => write!(formatter, "provider protocol error: {message}"),
            Self::Other(message) => write!(formatter, "provider error: {message}"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// Object-safe contract implemented by chat model providers.
///
/// See the [module documentation](self) for the streaming and cancellation
/// contract. The trait is `Send + Sync` so the runtime can share providers
/// across threads; individual calls only need `&self`.
///
/// Object safety: all methods take `&self` or `&mut dyn` arguments, have no
/// generic parameters, and return concrete types. In particular
/// [`Provider::complete`] is a default method that remains callable on
/// `dyn Provider`.
pub trait Provider: Send + Sync {
    /// Stable provider id, for example `openai` or `anthropic`.
    fn id(&self) -> &str;

    /// Models this provider currently exposes.
    fn models(&self) -> Vec<ModelInfo>;

    /// Start one streaming chat call.
    ///
    /// Emit [`ProviderEvent`]s through `sink` and finish with exactly one
    /// [`ProviderEvent::Finished`]. Return `Ok(())` only after a `Finished`
    /// event was delivered. Return [`ProviderError::Cancelled`] if
    /// `cancellation` was triggered or the sink returned
    /// [`StreamControl::Cancel`]; do not deliver a `Finished` event in that
    /// case. All other failures are returned as [`ProviderError`] values. If an
    /// error is returned after some events, the partial events are still valid
    /// output and the runtime may keep them.
    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError>;

    /// Run a complete chat call and assemble a [`ChatResponse`].
    ///
    /// The default implementation drains [`Provider::stream_chat`] through an
    /// internal sink. Text deltas are concatenated; tool-call deltas are
    /// accumulated by `index`, the call's `id`/`name` taken from the last
    /// event that supplied them (a fresh [`ToolCallId`] is generated if no id
    /// was supplied), and the arguments JSON is parsed (empty means `{}`).
    /// Returns [`ProviderError::Protocol`] if no `Finished` event was
    /// delivered, if a tool call never supplied a name, or if the accumulated
    /// arguments are not valid JSON.
    fn complete(
        &self,
        request: &ChatRequest,
        cancellation: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        let mut sink = CollectingSink::default();
        self.stream_chat(request, cancellation, &mut sink)?;
        sink.into_response()
    }
}

#[derive(Default)]
struct CollectingSink {
    text: String,
    tool_calls: BTreeMap<u32, PartialToolCall>,
    usage: Usage,
    finish_reason: Option<FinishReason>,
}

#[derive(Default)]
struct PartialToolCall {
    id: Option<ToolCallId>,
    name: Option<String>,
    arguments: String,
}

impl StreamSink for CollectingSink {
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
        match event {
            ProviderEvent::TextDelta { delta } => self.text.push_str(&delta),
            ProviderEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments_delta,
            } => {
                let call = self.tool_calls.entry(index).or_default();
                if let Some(id) = id {
                    call.id = Some(id);
                }
                if let Some(name) = name {
                    call.name = Some(name);
                }
                call.arguments.push_str(&arguments_delta);
            }
            ProviderEvent::Usage { usage } => self.usage = usage,
            ProviderEvent::Finished {
                finish_reason,
                usage,
            } => {
                self.usage = usage;
                self.finish_reason = Some(finish_reason);
            }
        }
        StreamControl::Continue
    }
}

impl CollectingSink {
    fn into_response(self) -> Result<ChatResponse, ProviderError> {
        let Some(finish_reason) = self.finish_reason else {
            return Err(ProviderError::Protocol(
                "provider stream ended without a Finished event".into(),
            ));
        };
        let mut content = Vec::new();
        if !self.text.is_empty() {
            content.push(Content::text(self.text));
        }
        for (index, call) in self.tool_calls {
            let Some(name) = call.name.filter(|name| !name.is_empty()) else {
                return Err(ProviderError::Protocol(format!(
                    "tool call delta at index {index} never supplied a name"
                )));
            };
            let arguments = if call.arguments.trim().is_empty() {
                serde_json::Value::Object(serde_json::Map::new())
            } else {
                serde_json::from_str(&call.arguments).map_err(|error| {
                    ProviderError::Protocol(format!(
                        "tool call at index {index} has invalid JSON arguments: {error}"
                    ))
                })?
            };
            content.push(Content::ToolCall {
                id: call.id.unwrap_or_else(ToolCallId::new),
                name,
                arguments,
            });
        }
        Ok(ChatResponse {
            content,
            finish_reason,
            usage: self.usage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Role;

    struct FakeProvider {
        events: Vec<ProviderEvent>,
    }

    impl FakeProvider {
        fn new(events: Vec<ProviderEvent>) -> Self {
            Self { events }
        }
    }

    impl Provider for FakeProvider {
        fn id(&self) -> &str {
            "fake"
        }

        fn models(&self) -> Vec<ModelInfo> {
            vec![ModelInfo::new("fake", "fake-1").with_tools()]
        }

        fn stream_chat(
            &self,
            request: &ChatRequest,
            cancellation: &CancellationToken,
            sink: &mut dyn StreamSink,
        ) -> Result<(), ProviderError> {
            if request.model.is_empty() {
                return Err(ProviderError::InvalidRequest("empty model".into()));
            }
            for event in &self.events {
                if cancellation.is_cancelled() {
                    return Err(ProviderError::Cancelled);
                }
                if sink.on_event(event.clone()) == StreamControl::Cancel {
                    return Err(ProviderError::Cancelled);
                }
            }
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            Ok(())
        }
    }

    struct RecordingSink {
        cancel_after: usize,
        seen: Vec<ProviderEvent>,
    }

    impl StreamSink for RecordingSink {
        fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
            self.seen.push(event);
            if self.seen.len() >= self.cancel_after {
                StreamControl::Cancel
            } else {
                StreamControl::Continue
            }
        }
    }

    fn request() -> ChatRequest {
        let message = Message::user("sess_1", "hi");
        ChatRequest::new("fake-1", vec![message]).with_session(SessionId::from("sess_1"))
    }

    fn finished(usage: Usage) -> ProviderEvent {
        ProviderEvent::Finished {
            finish_reason: FinishReason::Stop,
            usage,
        }
    }

    #[test]
    fn provider_is_object_safe_and_complete_works_on_a_trait_object() {
        let provider: Box<dyn Provider> = Box::new(FakeProvider::new(vec![
            ProviderEvent::TextDelta {
                delta: "hello".into(),
            },
            finished(Usage::new(1, 2)),
        ]));
        assert_eq!(provider.id(), "fake");
        assert_eq!(provider.models()[0].id, "fake-1");
        assert!(provider.models()[0].supports_tools);

        let response = provider
            .complete(&request(), &CancellationToken::new())
            .unwrap();
        assert_eq!(response.text(), "hello");
        assert_eq!(response.finish_reason, FinishReason::Stop);
        assert_eq!(response.usage, Usage::new(1, 2));
    }

    #[test]
    fn streaming_through_a_dyn_sink_yields_events_in_order() {
        let provider = FakeProvider::new(vec![
            ProviderEvent::TextDelta { delta: "a".into() },
            ProviderEvent::TextDelta { delta: "b".into() },
            finished(Usage::new(3, 4)),
        ]);
        let mut sink = RecordingSink {
            cancel_after: usize::MAX,
            seen: Vec::new(),
        };
        let dynamic_sink: &mut dyn StreamSink = &mut sink;
        provider
            .stream_chat(&request(), &CancellationToken::new(), dynamic_sink)
            .unwrap();
        assert_eq!(sink.seen.len(), 3);
        assert_eq!(sink.seen[0], ProviderEvent::TextDelta { delta: "a".into() });
        assert_eq!(sink.seen[2], finished(Usage::new(3, 4)));
    }

    #[test]
    fn complete_accumulates_text_and_split_tool_call_deltas() {
        let first_id = ToolCallId::from("call_a");
        let events = vec![
            ProviderEvent::TextDelta {
                delta: "Let me ".into(),
            },
            ProviderEvent::TextDelta {
                delta: "check.".into(),
            },
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: Some(first_id.clone()),
                name: Some("read_file".into()),
                arguments_delta: "{\"path\":".into(),
            },
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments_delta: "\"a.txt\"}".into(),
            },
            ProviderEvent::ToolCallDelta {
                index: 1,
                id: None,
                name: Some("list_dir".into()),
                arguments_delta: String::new(),
            },
            ProviderEvent::Usage {
                usage: Usage::new(5, 1),
            },
            ProviderEvent::Finished {
                finish_reason: FinishReason::ToolCalls,
                usage: Usage::new(9, 4),
            },
        ];
        let provider = FakeProvider::new(events);
        let response = provider
            .complete(&request(), &CancellationToken::new())
            .unwrap();

        assert_eq!(response.finish_reason, FinishReason::ToolCalls);
        assert_eq!(response.usage, Usage::new(9, 4));
        assert_eq!(response.text(), "Let me check.");
        assert_eq!(response.content.len(), 3);
        assert_eq!(
            response.content[1],
            Content::tool_call(first_id, "read_file", serde_json::json!({"path": "a.txt"}))
        );
        let (generated_id, name, arguments) = response.content[2].as_tool_call().unwrap();
        assert!(generated_id.as_str().starts_with("call_"));
        assert_eq!(name, "list_dir");
        assert_eq!(arguments, &serde_json::json!({}));
    }

    #[test]
    fn sink_can_cancel_a_stream() {
        let provider = FakeProvider::new(vec![
            ProviderEvent::TextDelta {
                delta: "one".into(),
            },
            ProviderEvent::TextDelta {
                delta: "two".into(),
            },
            finished(Usage::default()),
        ]);
        let mut sink = RecordingSink {
            cancel_after: 1,
            seen: Vec::new(),
        };
        let error = provider
            .stream_chat(&request(), &CancellationToken::new(), &mut sink)
            .unwrap_err();
        assert_eq!(error, ProviderError::Cancelled);
        assert_eq!(sink.seen.len(), 1);
    }

    #[test]
    fn cancellation_token_stops_the_stream() {
        let provider = FakeProvider::new(vec![
            ProviderEvent::TextDelta {
                delta: "one".into(),
            },
            finished(Usage::default()),
        ]);
        let token = CancellationToken::new();
        token.cancel();
        let mut sink = RecordingSink {
            cancel_after: usize::MAX,
            seen: Vec::new(),
        };
        let error = provider
            .stream_chat(&request(), &token, &mut sink)
            .unwrap_err();
        assert_eq!(error, ProviderError::Cancelled);
        assert!(sink.seen.is_empty());
    }

    #[test]
    fn complete_reports_a_missing_finished_event() {
        let provider = FakeProvider::new(vec![ProviderEvent::TextDelta {
            delta: "partial".into(),
        }]);
        let error = provider
            .complete(&request(), &CancellationToken::new())
            .unwrap_err();
        assert!(matches!(error, ProviderError::Protocol(_)));
        assert!(error.to_string().contains("Finished"));
    }

    #[test]
    fn complete_reports_invalid_tool_arguments_and_missing_names() {
        let bad_json = FakeProvider::new(vec![
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: Some("t".into()),
                arguments_delta: "{not json".into(),
            },
            finished(Usage::default()),
        ]);
        let error = bad_json
            .complete(&request(), &CancellationToken::new())
            .unwrap_err();
        assert!(matches!(error, ProviderError::Protocol(_)));
        assert!(error.to_string().contains("invalid JSON arguments"));

        let missing_name = FakeProvider::new(vec![
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments_delta: "{}".into(),
            },
            finished(Usage::default()),
        ]);
        let error = missing_name
            .complete(&request(), &CancellationToken::new())
            .unwrap_err();
        assert!(error.to_string().contains("never supplied a name"));
    }

    #[test]
    fn empty_arguments_default_to_an_empty_json_object() {
        let provider = FakeProvider::new(vec![
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: Some(ToolCallId::from("call_x")),
                name: Some("ping".into()),
                arguments_delta: String::new(),
            },
            finished(Usage::default()),
        ]);
        let response = provider
            .complete(&request(), &CancellationToken::new())
            .unwrap();
        assert_eq!(
            response.content,
            vec![Content::tool_call(
                ToolCallId::from("call_x"),
                "ping",
                serde_json::json!({})
            )]
        );
    }

    #[test]
    fn request_and_response_round_trip() {
        let tool = ToolSpec::no_parameters("ping", "ping");
        let req = ChatRequest::new("fake-1", vec![Message::user("sess_1", "hi")])
            .with_tools(vec![tool])
            .with_temperature(0.5)
            .with_max_output_tokens(100)
            .with_session(SessionId::from("sess_1"))
            .with_run(RunId::from("run_1"));
        let json = serde_json::to_string(&req).unwrap();
        let decoded: ChatRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, req);

        let response = ChatResponse {
            content: vec![
                Content::text("hi"),
                Content::tool_call(
                    ToolCallId::from("call_1"),
                    "ping",
                    serde_json::json!({"x": 1}),
                ),
            ],
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::new(2, 3),
        };
        let json = serde_json::to_string(&response).unwrap();
        let decoded: ChatResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, response);
        assert_eq!(response.text(), "hi");
    }

    #[test]
    fn provider_events_and_finish_reasons_round_trip() {
        let events = vec![
            ProviderEvent::TextDelta { delta: "x".into() },
            ProviderEvent::ToolCallDelta {
                index: 2,
                id: Some(ToolCallId::from("call_2")),
                name: Some("t".into()),
                arguments_delta: "{}".into(),
            },
            ProviderEvent::Usage {
                usage: Usage::new(1, 1),
            },
            ProviderEvent::Finished {
                finish_reason: FinishReason::Other("weird".into()),
                usage: Usage::new(2, 2),
            },
        ];
        for event in events {
            let json = serde_json::to_string(&event).unwrap();
            let decoded: ProviderEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, event);
        }
        for reason in [
            FinishReason::Stop,
            FinishReason::Length,
            FinishReason::ToolCalls,
            FinishReason::ContentFilter,
            FinishReason::Cancelled,
            FinishReason::Other("custom".into()),
        ] {
            let json = serde_json::to_string(&reason).unwrap();
            let decoded: FinishReason = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, reason);
        }
        let value = serde_json::to_value(ProviderEvent::TextDelta { delta: "x".into() }).unwrap();
        assert_eq!(value["type"], "text_delta");
    }

    #[test]
    fn model_info_and_error_helpers_behave() {
        let info = ModelInfo::new("fake", "fake-1")
            .with_display_name("Fake One")
            .with_context_window(8_000)
            .with_max_output_tokens(1_000)
            .with_tools();
        assert_eq!(info.display_name.as_deref(), Some("Fake One"));
        assert_eq!(info.context_window, Some(8_000));
        assert!(info.supports_streaming);
        let decoded: ModelInfo =
            serde_json::from_str(&serde_json::to_string(&info).unwrap()).unwrap();
        assert_eq!(decoded, info);

        assert!(ProviderError::Transport("reset".into()).is_retryable());
        assert!(ProviderError::RateLimited {
            retry_after_ms: Some(10)
        }
        .is_retryable());
        assert!(!ProviderError::Cancelled.is_retryable());
        assert!(ProviderError::ModelNotFound("m".into())
            .to_string()
            .contains("m"));
    }

    #[test]
    fn provider_rejects_empty_model() {
        let provider = FakeProvider::new(vec![finished(Usage::default())]);
        let error = provider
            .complete(&ChatRequest::new("", Vec::new()), &CancellationToken::new())
            .unwrap_err();
        assert!(matches!(error, ProviderError::InvalidRequest(_)));
    }

    #[test]
    fn role_helpers_used_in_requests_are_consistent() {
        // Guard against accidental changes to the message roles carried by requests.
        let message = Message::user("sess_1", "hi");
        assert_eq!(message.role, Role::User);
    }
}
