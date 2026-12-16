//! Offline tests for the OpenAI-compatible Chat Completions adapter.
//!
//! All fixtures are synthetic documents modelled on the documented wire
//! format; no live API is contacted.

mod common;

use std::io::Cursor;
use std::sync::Arc;

use common::{body_json, header, FakeTransport, RecordingSink, OPENAI_TEXT, OPENAI_TOOL_CALLS};
use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, Message, Provider, ProviderError,
    ProviderEvent, ToolCallId, ToolSpec, Usage,
};
use realwor_providers::{HttpResponse, OpenAiProvider, ProviderConfig};

fn provider(transport: Arc<FakeTransport>) -> OpenAiProvider {
    OpenAiProvider::with_transport(
        ProviderConfig::new("https://api.example.test/v1", "gpt-4o-mini").with_api_key("sk-test"),
        transport,
    )
}

fn simple_request() -> ChatRequest {
    ChatRequest::new(
        "gpt-4o-mini",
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
                Content::text("Let me check."),
                Content::tool_call(
                    ToolCallId::from("call_1"),
                    "read_file",
                    serde_json::json!({"path": "a.txt"}),
                ),
            ],
        ),
        Message::tool_result("sess_test", ToolCallId::from("call_1"), "file body", false),
    ];
    ChatRequest::new("gpt-4o-mini", messages)
        .with_tools(vec![read_file])
        .with_temperature(0.5)
        .with_max_output_tokens(256)
        .with_stop_sequences(vec!["END".into()])
}

#[test]
fn text_fixture_completes_and_request_json_matches_openai_shape() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let provider = provider(transport.clone());

    let response = provider
        .complete(&full_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.text(), "Hello, world");
    assert_eq!(response.finish_reason, FinishReason::Stop);
    assert_eq!(
        response.usage,
        Usage {
            input_tokens: 12,
            output_tokens: 4,
            cached_input_tokens: 3,
            reasoning_tokens: 1,
        }
    );
    assert_eq!(response.content, vec![Content::text("Hello, world")]);

    assert_eq!(transport.request_count(), 1, "exactly one HTTP attempt");
    let recorded = transport.requests().remove(0);
    assert_eq!(recorded.url, "https://api.example.test/v1/chat/completions");
    assert_eq!(
        header(&recorded.headers, "authorization"),
        Some("Bearer sk-test")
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
        "model": "gpt-4o-mini",
        "stream": true,
        "stream_options": {"include_usage": true},
        "messages": [
            {"role": "system", "content": "You are a careful agent."},
            {"role": "user", "content": "Read a.txt"},
            {
                "role": "assistant",
                "content": "Let me check.",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "arguments": "{\"path\":\"a.txt\"}"
                    }
                }]
            },
            {"role": "tool", "tool_call_id": "call_1", "content": "file body"}
        ],
        "tools": [{
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a file",
                "parameters": {
                    "type": "object",
                    "properties": {"path": {"type": "string"}},
                    "required": ["path"],
                    "additionalProperties": false
                }
            }
        }],
        "temperature": 0.5,
        "max_tokens": 256,
        "stop": ["END"]
    });
    assert_eq!(body_json(&recorded), expected);
}

#[test]
fn tool_call_deltas_are_aggregated_by_index_and_never_retried() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TOOL_CALLS);
    let provider = provider(transport.clone());
    let request = full_request();

    let mut sink = RecordingSink::new();
    provider
        .stream_chat(&request, &CancellationToken::new(), &mut sink)
        .unwrap();
    assert_eq!(transport.request_count(), 1, "no automatic retry");

    let deltas: Vec<(u32, Option<String>, Option<String>, String)> = sink
        .events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments_delta,
            } => Some((
                *index,
                id.as_ref().map(ToString::to_string),
                name.clone(),
                arguments_delta.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        deltas,
        vec![
            (
                0,
                Some("call_read".to_owned()),
                Some("read_file".to_owned()),
                String::new()
            ),
            (0, None, None, "{\"path\":".to_owned()),
            (0, None, None, "\"a.txt\"}".to_owned()),
            (
                1,
                Some("call_ping".to_owned()),
                Some("ping".to_owned()),
                String::new()
            ),
        ]
    );

    // Exactly one Finished event, and it is last.
    assert_eq!(
        sink.events
            .iter()
            .filter(|event| matches!(event, ProviderEvent::Finished { .. }))
            .count(),
        1
    );
    assert!(matches!(
        sink.events.last(),
        Some(ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage
        }) if *usage == Usage::new(20, 9)
    ));

    // Provider::complete aggregates the same deltas into typed content blocks.
    transport.push_sse(OPENAI_TOOL_CALLS);
    let response = provider
        .complete(&request, &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Let me check.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.usage, Usage::new(20, 9));
    assert_eq!(
        response.content,
        vec![
            Content::text("Let me check."),
            Content::tool_call(
                ToolCallId::from("call_read"),
                "read_file",
                serde_json::json!({"path": "a.txt"}),
            ),
            Content::tool_call(ToolCallId::from("call_ping"), "ping", serde_json::json!({}),),
        ]
    );
    assert_eq!(transport.request_count(), 2);
}

#[test]
fn complete_json_response_is_accepted_when_the_server_ignores_stream() {
    let body = r#"{
        "id": "chatcmpl-3",
        "object": "chat.completion",
        "model": "gpt-4o-mini",
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": "Done.",
                "tool_calls": [{
                    "id": "call_json",
                    "type": "function",
                    "function": {"name": "ping", "arguments": "{}"}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
    }"#;
    let transport = Arc::new(FakeTransport::new());
    transport.push_json(body);
    let response = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.text(), "Done.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.usage, Usage::new(5, 2));
    assert_eq!(
        response.content,
        vec![
            Content::text("Done."),
            Content::tool_call(ToolCallId::from("call_json"), "ping", serde_json::json!({})),
        ]
    );
    assert_eq!(transport.request_count(), 1);
}

fn openai_error(response: HttpResponse) -> ProviderError {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(response);
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert_eq!(transport.request_count(), 1, "the adapter must not retry");
    error
}

#[test]
fn http_errors_are_classified_and_never_retried() {
    let authentication = openai_error(HttpResponse::from_text(
        401,
        "application/json",
        r#"{"error":{"message":"Incorrect API key provided","type":"invalid_request_error","code":"invalid_api_key"}}"#,
    ));
    assert!(matches!(
        &authentication,
        ProviderError::Authentication(message) if message.contains("Incorrect API key")
    ));
    assert!(!authentication.is_retryable());

    let invalid = openai_error(HttpResponse::from_text(
        400,
        "application/json",
        r#"{"error":{"message":"Invalid temperature","type":"invalid_request_error"}}"#,
    ));
    assert!(matches!(
        &invalid,
        ProviderError::InvalidRequest(message) if message.contains("Invalid temperature")
    ));

    let missing_model = openai_error(HttpResponse::from_text(
        404,
        "application/json",
        r#"{"error":{"message":"The model `gpt-4o-mini` does not exist","type":"invalid_request_error","code":"model_not_found"}}"#,
    ));
    assert_eq!(
        missing_model,
        ProviderError::ModelNotFound("gpt-4o-mini".to_owned())
    );

    let wrong_endpoint = openai_error(HttpResponse::from_text(
        404,
        "text/plain",
        "404 page not found",
    ));
    assert!(matches!(
        &wrong_endpoint,
        ProviderError::Other(message) if message.contains("HTTP 404")
    ));

    let server_error = openai_error(HttpResponse::from_text(
        500,
        "application/json",
        r#"{"error":{"message":"server exploded","type":"server_error"}}"#,
    ));
    assert!(matches!(
        &server_error,
        ProviderError::Other(message)
            if message.contains("HTTP 500") && message.contains("server exploded")
    ));
}

#[test]
fn rate_limit_reports_retry_after_and_does_not_loop() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(HttpResponse::new(
        429,
        vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("retry-after".to_owned(), "2".to_owned()),
            ("retry-after-ms".to_owned(), "750".to_owned()),
        ],
        Cursor::new(br#"{"error":{"message":"Rate limit reached"}}"#.to_vec()),
    ));
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert_eq!(
        error,
        ProviderError::RateLimited {
            retry_after_ms: Some(750)
        }
    );
    assert!(error.is_retryable());
    assert_eq!(
        transport.request_count(),
        1,
        "the provider reports the rate limit; the runtime decides whether to retry"
    );
}

#[test]
fn transport_failure_is_reported_once_as_a_retryable_transport_error() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_error(ProviderError::Transport("connection refused".into()));
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert_eq!(error, ProviderError::Transport("connection refused".into()));
    assert!(error.is_retryable());
    assert_eq!(transport.request_count(), 1);
}

#[test]
fn malformed_streams_are_protocol_errors() {
    let cases: [(&str, &str); 4] = [
        ("data: {not json}\n\n", "invalid JSON"),
        (
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":null}]}\n\n",
            "finish_reason",
        ),
        ("data: [DONE]\n\n", "finish_reason"),
        ("data: [1, 2, 3]\n\n", "not a JSON object"),
    ];
    for (body, expected) in cases {
        let transport = Arc::new(FakeTransport::new());
        transport.push_sse(body);
        let error = provider(transport.clone())
            .complete(&simple_request(), &CancellationToken::new())
            .unwrap_err();
        assert!(
            matches!(&error, ProviderError::Protocol(message) if message.contains(expected)),
            "body {body:?} produced unexpected error {error:?}"
        );
        assert_eq!(transport.request_count(), 1, "no retry on protocol errors");
        assert!(!error.is_retryable());
    }
}

#[test]
fn in_stream_error_object_ends_the_call_without_finishing() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(
        "data: {\"id\":\"x\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"},\"finish_reason\":null}]}\n\n\
         data: {\"error\":{\"message\":\"boom\",\"type\":\"server_error\"}}\n\n",
    );
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Other(message) if message.contains("boom")
    ));
    assert_eq!(transport.request_count(), 1);
}

#[test]
fn lines_split_across_transport_chunks_are_reassembled() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(HttpResponse::new(
        200,
        vec![("content-type".to_owned(), "text/event-stream".to_owned())],
        common::ChunkedReader::new(OPENAI_TOOL_CALLS, 5),
    ));
    let response = provider(transport)
        .complete(&full_request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Let me check.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.content.len(), 3);
}

#[test]
fn stream_usage_can_be_disabled_and_extra_headers_and_id_override_defaults() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let config = ProviderConfig::new("https://api.example.test/v1", "gpt-4o-mini")
        .with_api_key("sk-test")
        .with_provider_id("openrouter")
        .with_header("authorization", "Bearer override")
        .with_header("x-tenant", "t1");
    let provider =
        OpenAiProvider::with_transport(config, transport.clone()).with_stream_usage(false);

    assert_eq!(provider.id(), "openrouter");
    assert_eq!(provider.models()[0].provider, "openrouter");
    assert_eq!(provider.models()[0].id, "gpt-4o-mini");
    assert!(provider.models()[0].supports_tools);
    assert!(provider.models()[0].supports_streaming);

    let response = provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Hello, world");

    let recorded = transport.requests().remove(0);
    assert!(body_json(&recorded).get("stream_options").is_none());
    assert_eq!(
        header(&recorded.headers, "authorization"),
        Some("Bearer override")
    );
    assert_eq!(header(&recorded.headers, "x-tenant"), Some("t1"));
}

#[test]
fn full_endpoint_url_is_not_duplicated_and_bad_base_urls_are_rejected() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let full_endpoint = OpenAiProvider::with_transport(
        ProviderConfig::new(
            "https://api.example.test/v1/chat/completions/",
            "gpt-4o-mini",
        ),
        transport.clone(),
    );
    full_endpoint
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(
        transport.requests()[0].url,
        "https://api.example.test/v1/chat/completions"
    );

    let bad = Arc::new(FakeTransport::new());
    let provider = OpenAiProvider::with_transport(
        ProviderConfig::new("api.example.test/v1", "gpt-4o-mini"),
        bad.clone(),
    );
    let error = provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::InvalidRequest(message) if message.contains("http://")
    ));
    assert_eq!(
        bad.request_count(),
        0,
        "invalid config never reaches transport"
    );
}

#[test]
fn invalid_requests_fail_before_any_transport_call() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let provider = provider(transport.clone());

    let no_model = ChatRequest::new("", vec![Message::user("sess_test", "hi")]);
    assert!(matches!(
        provider.complete(&no_model, &CancellationToken::new()),
        Err(ProviderError::InvalidRequest(_))
    ));

    let no_messages = ChatRequest::new("gpt-4o-mini", Vec::new());
    assert!(matches!(
        provider.complete(&no_messages, &CancellationToken::new()),
        Err(ProviderError::InvalidRequest(_))
    ));

    let nan_temperature = simple_request().with_temperature(f32::NAN);
    assert!(matches!(
        provider.complete(&nan_temperature, &CancellationToken::new()),
        Err(ProviderError::InvalidRequest(message)) if message.contains("temperature")
    ));

    let misplaced_result = ChatRequest::new(
        "gpt-4o-mini",
        vec![Message::assistant(
            "sess_test",
            vec![Content::tool_result(
                ToolCallId::from("call_1"),
                "nope",
                false,
            )],
        )],
    );
    assert!(matches!(
        provider.complete(&misplaced_result, &CancellationToken::new()),
        Err(ProviderError::InvalidRequest(_))
    ));

    assert_eq!(
        transport.request_count(),
        0,
        "invalid requests must not reach the network"
    );
}
