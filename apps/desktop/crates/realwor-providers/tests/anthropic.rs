//! Offline tests for the Anthropic Messages adapter.

mod common;

use std::io::Cursor;
use std::sync::Arc;

use common::{body_json, header, FakeTransport, ANTHROPIC_TEXT, ANTHROPIC_TOOL_USE};
use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, Message, Provider, ProviderError,
    ToolCallId, ToolSpec, Usage,
};
use realwor_providers::{AnthropicProvider, HttpResponse, ProviderConfig};

fn provider(transport: Arc<FakeTransport>) -> AnthropicProvider {
    AnthropicProvider::with_transport(
        ProviderConfig::new("https://api.example.test", "claude-3-5-sonnet-20241022")
            .with_api_key("sk-ant-test"),
        transport,
    )
}

fn simple_request() -> ChatRequest {
    ChatRequest::new(
        "claude-3-5-sonnet-20241022",
        vec![
            Message::system("sess_test", "You are a careful agent."),
            Message::user("sess_test", "Read a.txt"),
        ],
    )
}

fn full_request() -> ChatRequest {
    let read_file = ToolSpec::new(
        "read_file",
        "Read a file",
        serde_json::json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"],
            "additionalProperties": false
        }),
    );
    let messages = vec![
        Message::system("sess_test", "You are a careful agent."),
        Message::user("sess_test", "Read a.txt"),
        Message::assistant(
            "sess_test",
            vec![
                Content::text("Reading."),
                Content::tool_call(
                    ToolCallId::from("call_1"),
                    "read_file",
                    serde_json::json!({"path": "a.txt"}),
                ),
            ],
        ),
        Message::tool_result(
            "sess_test",
            ToolCallId::from("call_1"),
            "permission denied",
            true,
        ),
        Message::user("sess_test", "Thanks"),
    ];
    ChatRequest::new("claude-3-5-sonnet-20241022", messages)
        .with_tools(vec![read_file])
        .with_temperature(0.5)
        .with_max_output_tokens(512)
        .with_stop_sequences(vec!["END".into()])
}

#[test]
fn text_fixture_completes_with_usage_and_default_max_tokens() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(ANTHROPIC_TEXT);
    let provider = provider(transport.clone());

    let response = provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.text(), "Hello, world");
    assert_eq!(response.finish_reason, FinishReason::Stop);
    // input = 25 uncached + 5 cache-creation + 10 cache-read
    assert_eq!(
        response.usage,
        Usage {
            input_tokens: 40,
            output_tokens: 15,
            cached_input_tokens: 10,
            reasoning_tokens: 0,
        }
    );
    assert_eq!(response.content, vec![Content::text("Hello, world")]);

    assert_eq!(transport.request_count(), 1);
    let recorded = transport.requests().remove(0);
    assert_eq!(recorded.url, "https://api.example.test/v1/messages");
    assert_eq!(header(&recorded.headers, "x-api-key"), Some("sk-ant-test"));
    assert_eq!(
        header(&recorded.headers, "anthropic-version"),
        Some("2023-06-01")
    );
    assert_eq!(
        header(&recorded.headers, "content-type"),
        Some("application/json")
    );
    assert_eq!(
        header(&recorded.headers, "accept"),
        Some("text/event-stream")
    );

    let expected = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "max_tokens": 4096,
        "stream": true,
        "system": "You are a careful agent.",
        "messages": [{
            "role": "user",
            "content": [{"type": "text", "text": "Read a.txt"}]
        }]
    });
    assert_eq!(body_json(&recorded), expected);
}

#[test]
fn tool_use_fixture_ignores_thinking_and_aggregates_tool_input_json() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(ANTHROPIC_TOOL_USE);

    let response = provider(transport)
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.text(), "Checking.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(
        response.usage,
        Usage {
            input_tokens: 30,
            output_tokens: 22,
            cached_input_tokens: 0,
            reasoning_tokens: 0,
        }
    );
    assert_eq!(
        response.content,
        vec![
            Content::text("Checking."),
            Content::tool_call(
                ToolCallId::from("toolu_read"),
                "read_file",
                serde_json::json!({"path": "README.md"}),
            ),
            Content::tool_call(
                ToolCallId::from("toolu_ping"),
                "ping",
                serde_json::json!({}),
            ),
        ]
    );
}

#[test]
fn request_json_hoists_system_merges_turns_and_uses_input_schema_tools() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(ANTHROPIC_TEXT);
    let provider = AnthropicProvider::with_transport(
        ProviderConfig::new("https://api.example.test/v1", "claude-3-5-sonnet-20241022")
            .with_api_key("sk-ant-test"),
        transport.clone(),
    );

    provider
        .complete(&full_request(), &CancellationToken::new())
        .unwrap();

    let recorded = transport.requests().remove(0);
    // A base URL ending in /v1 must not become /v1/v1/messages.
    assert_eq!(recorded.url, "https://api.example.test/v1/messages");

    let expected = serde_json::json!({
        "model": "claude-3-5-sonnet-20241022",
        "max_tokens": 512,
        "stream": true,
        "system": "You are a careful agent.",
        "messages": [
            {
                "role": "user",
                "content": [{"type": "text", "text": "Read a.txt"}]
            },
            {
                "role": "assistant",
                "content": [
                    {"type": "text", "text": "Reading."},
                    {
                        "type": "tool_use",
                        "id": "call_1",
                        "name": "read_file",
                        "input": {"path": "a.txt"}
                    }
                ]
            },
            {
                "role": "user",
                "content": [
                    {
                        "type": "tool_result",
                        "tool_use_id": "call_1",
                        "content": "permission denied",
                        "is_error": true
                    },
                    {"type": "text", "text": "Thanks"}
                ]
            }
        ],
        "tools": [{
            "name": "read_file",
            "description": "Read a file",
            "input_schema": {
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"],
                "additionalProperties": false
            }
        }],
        "temperature": 0.5,
        "stop_sequences": ["END"]
    });
    assert_eq!(body_json(&recorded), expected);
}

fn anthropic_error(response: HttpResponse) -> (ProviderError, usize) {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(response);
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    (error, transport.request_count())
}

#[test]
fn http_errors_use_anthropic_error_types_and_never_retry() {
    let (authentication, attempts) = anthropic_error(HttpResponse::from_text(
        401,
        "application/json",
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
    ));
    assert!(matches!(
        &authentication,
        ProviderError::Authentication(message) if message.contains("invalid x-api-key")
    ));
    assert_eq!(attempts, 1);

    let (missing, attempts) = anthropic_error(HttpResponse::from_text(
        404,
        "application/json",
        r#"{"type":"error","error":{"type":"not_found_error","message":"model: claude-nope"}}"#,
    ));
    assert_eq!(
        missing,
        ProviderError::ModelNotFound("claude-3-5-sonnet-20241022".to_owned())
    );
    assert_eq!(attempts, 1);

    let (invalid, attempts) = anthropic_error(HttpResponse::from_text(
        400,
        "application/json",
        r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: must be > 0"}}"#,
    ));
    assert!(matches!(
        &invalid,
        ProviderError::InvalidRequest(message) if message.contains("max_tokens")
    ));
    assert_eq!(attempts, 1);

    let (overloaded, attempts) = anthropic_error(HttpResponse::from_text(
        529,
        "application/json",
        r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
    ));
    assert!(matches!(
        &overloaded,
        ProviderError::Other(message) if message.contains("Overloaded")
    ));
    assert_eq!(attempts, 1);

    let (rate_limited, attempts) = anthropic_error(HttpResponse::new(
        429,
        vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("retry-after".to_owned(), "3".to_owned()),
        ],
        Cursor::new(
            br#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#
                .to_vec(),
        ),
    ));
    assert_eq!(
        rate_limited,
        ProviderError::RateLimited {
            retry_after_ms: Some(3000)
        }
    );
    assert_eq!(attempts, 1);

    // A bare 5xx with no Anthropic error envelope falls back to status mapping.
    let (bare, attempts) = anthropic_error(HttpResponse::from_text(
        502,
        "text/html",
        "<html><body>Bad gateway</body></html>",
    ));
    assert!(matches!(
        &bare,
        ProviderError::Other(message) if message.contains("HTTP 502")
    ));
    assert_eq!(attempts, 1);
}

#[test]
fn sse_error_event_is_mapped_and_not_retried() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(
        "event: message_start\n\
         data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n\n\
         event: error\n\
         data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
    );
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Other(message) if message.contains("Overloaded")
    ));
    assert_eq!(transport.request_count(), 1);

    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(
        "event: error\n\
         data: {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}\n\n",
    );
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert_eq!(
        error,
        ProviderError::RateLimited {
            retry_after_ms: None
        }
    );
    assert_eq!(transport.request_count(), 1);
}

#[test]
fn missing_message_stop_or_bad_json_is_a_protocol_error() {
    let without_stop = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
    );
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(without_stop);
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Protocol(message) if message.contains("message_stop")
    ));
    assert_eq!(transport.request_count(), 1);

    let transport = Arc::new(FakeTransport::new());
    transport.push_sse("event: content_block_delta\ndata: {not json}\n\n");
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Protocol(message) if message.contains("invalid JSON")
    ));
    assert_eq!(transport.request_count(), 1);

    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t\",\"input\":{}}}\n\n",
    );
    let error = provider(transport)
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Protocol(message) if message.contains("has no name")
    ));
}

#[test]
fn missing_api_key_fails_authentication_before_transport() {
    let transport = Arc::new(FakeTransport::new());
    let provider = AnthropicProvider::with_transport(
        ProviderConfig::new("https://api.example.test", "claude-3-5-sonnet-20241022"),
        transport.clone(),
    );
    let error = provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Authentication(message) if message.contains("API key")
    ));
    assert_eq!(transport.request_count(), 0);

    // An explicit x-api-key header is an accepted alternative to `with_api_key`.
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(ANTHROPIC_TEXT);
    let provider = AnthropicProvider::with_transport(
        ProviderConfig::new("https://api.example.test", "claude-3-5-sonnet-20241022")
            .with_header("x-api-key", "sk-ant-from-header"),
        transport.clone(),
    );
    provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(
        header(&transport.requests()[0].headers, "x-api-key"),
        Some("sk-ant-from-header")
    );
}
