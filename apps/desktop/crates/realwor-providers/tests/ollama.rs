//! Offline tests for the Ollama native `/api/chat` adapter.

mod common;

use std::sync::Arc;

use common::{body_json, header, FakeTransport, OLLAMA_TEXT, OLLAMA_TOOL_CALL};
use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, Message, Provider, ProviderError,
    ToolCallId, ToolSpec, Usage,
};
use realwor_providers::{OllamaProvider, ProviderConfig};

fn provider(transport: Arc<FakeTransport>) -> OllamaProvider {
    OllamaProvider::with_transport(
        ProviderConfig::new("http://localhost:11434", "llama3.2").with_api_key("ollama-proxy-key"),
        transport,
    )
}

fn simple_request() -> ChatRequest {
    ChatRequest::new(
        "llama3.2",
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
        Message::tool_result("sess_test", ToolCallId::from("call_1"), "file body", false),
    ];
    ChatRequest::new("llama3.2", messages)
        .with_tools(vec![read_file])
        .with_temperature(0.5)
        .with_max_output_tokens(128)
        .with_stop_sequences(vec!["END".into()])
}

#[test]
fn text_ndjson_fixture_completes_with_usage() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson(OLLAMA_TEXT);
    let provider = provider(transport.clone());

    let response = provider
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.text(), "The weather is sunny.");
    assert_eq!(response.finish_reason, FinishReason::Stop);
    assert_eq!(response.usage, Usage::new(26, 12));
    assert_eq!(
        response.content,
        vec![Content::text("The weather is sunny.")]
    );

    assert_eq!(transport.request_count(), 1);
    let recorded = transport.requests().remove(0);
    assert_eq!(recorded.url, "http://localhost:11434/api/chat");
    assert_eq!(
        header(&recorded.headers, "content-type"),
        Some("application/json")
    );
    assert_eq!(
        header(&recorded.headers, "accept"),
        Some("application/x-ndjson")
    );
    assert_eq!(
        header(&recorded.headers, "authorization"),
        Some("Bearer ollama-proxy-key")
    );

    let expected = serde_json::json!({
        "model": "llama3.2",
        "stream": true,
        "messages": [
            {"role": "system", "content": "You are a careful agent."},
            {"role": "user", "content": "Read a.txt"}
        ]
    });
    assert_eq!(body_json(&recorded), expected);
}

#[test]
fn tool_call_ndjson_fixture_generates_an_id_and_reports_tool_calls() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson(OLLAMA_TOOL_CALL);

    let response = provider(transport)
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.usage, Usage::new(30, 8));
    assert_eq!(response.content.len(), 1);
    let (id, name, arguments) = response.content[0].as_tool_call().unwrap();
    assert!(id.as_str().starts_with("call_"));
    assert_eq!(name, "read_file");
    assert_eq!(arguments, &serde_json::json!({"path": "a.txt"}));
}

#[test]
fn request_json_uses_ollama_message_and_options_shapes() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson(OLLAMA_TEXT);

    provider(transport.clone())
        .complete(&full_request(), &CancellationToken::new())
        .unwrap();

    let recorded = transport.requests().remove(0);
    let expected = serde_json::json!({
        "model": "llama3.2",
        "stream": true,
        "messages": [
            {"role": "system", "content": "You are a careful agent."},
            {"role": "user", "content": "Read a.txt"},
            {
                "role": "assistant",
                "content": "Reading.",
                "tool_calls": [{
                    "function": {
                        "name": "read_file",
                        "arguments": {"path": "a.txt"}
                    }
                }]
            },
            {"role": "tool", "content": "file body", "tool_name": "read_file"}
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
        "options": {
            "temperature": 0.5,
            "num_predict": 128,
            "stop": ["END"]
        }
    });
    assert_eq!(body_json(&recorded), expected);
}

#[test]
fn multiple_tool_calls_across_lines_get_unique_indices() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson(concat!(
        "{\"message\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"function\":{\"name\":\"first\",\"arguments\":{\"x\":1}}}]},\"done\":false}\n",
        "{\"message\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"function\":{\"name\":\"second\",\"arguments\":{\"y\":2}}}]},\"done\":false}\n",
        "{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\"}\n",
    ));

    let response = provider(transport)
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.usage, Usage::default());
    assert_eq!(response.content.len(), 2);
    let (first_id, first_name, first_args) = response.content[0].as_tool_call().unwrap();
    let (second_id, second_name, second_args) = response.content[1].as_tool_call().unwrap();
    assert_ne!(first_id, second_id);
    assert_eq!(first_name, "first");
    assert_eq!(first_args, &serde_json::json!({"x": 1}));
    assert_eq!(second_name, "second");
    assert_eq!(second_args, &serde_json::json!({"y": 2}));
}

fn ollama_error(response: realwor_providers::HttpResponse) -> (ProviderError, usize) {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(response);
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    (error, transport.request_count())
}

#[test]
fn http_errors_are_classified_and_stream_errors_are_reported() {
    let (missing_model, attempts) = ollama_error(realwor_providers::HttpResponse::from_text(
        404,
        "application/json",
        r#"{"error":"model 'llama3.2' not found, try pulling it first"}"#,
    ));
    assert_eq!(
        missing_model,
        ProviderError::ModelNotFound("llama3.2".to_owned())
    );
    assert_eq!(attempts, 1);

    let (server_error, attempts) = ollama_error(realwor_providers::HttpResponse::from_text(
        500,
        "application/json",
        r#"{"error":"internal boom"}"#,
    ));
    assert!(matches!(
        &server_error,
        ProviderError::Other(message)
            if message.contains("HTTP 500") && message.contains("internal boom")
    ));
    assert_eq!(attempts, 1);

    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson("{\"error\":\"boom while generating\"}\n");
    let error = provider(transport.clone())
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Other(message) if message.contains("boom while generating")
    ));
    assert_eq!(transport.request_count(), 1);
}

#[test]
fn malformed_or_truncated_ndjson_is_a_protocol_error() {
    let cases: [(&str, &str); 4] = [
        ("this is not json\n", "invalid JSON line"),
        ("[1, 2, 3]\n", "not a JSON object"),
        (
            "{\"message\":{\"role\":\"assistant\",\"content\":\"partial\"},\"done\":false}\n",
            "done event",
        ),
        (
            "{\"message\":{\"role\":\"assistant\",\"tool_calls\":[{\"function\":{\"arguments\":{}}}]},\"done\":false}\n",
            "no function name",
        ),
    ];
    for (body, expected) in cases {
        let transport = Arc::new(FakeTransport::new());
        transport.push_ndjson(body);
        let error = provider(transport.clone())
            .complete(&simple_request(), &CancellationToken::new())
            .unwrap_err();
        assert!(
            matches!(&error, ProviderError::Protocol(message) if message.contains(expected)),
            "body {body:?} produced unexpected error {error:?}"
        );
        assert_eq!(transport.request_count(), 1);
    }
}

#[test]
fn full_endpoint_and_api_base_are_not_duplicated() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_ndjson(OLLAMA_TEXT);
    transport.push_ndjson(OLLAMA_TEXT);

    let full = OllamaProvider::with_transport(
        ProviderConfig::new("http://localhost:11434/api/chat", "llama3.2"),
        transport.clone(),
    );
    full.complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    let api_base = OllamaProvider::with_transport(
        ProviderConfig::new("http://localhost:11434/api", "llama3.2"),
        transport.clone(),
    );
    api_base
        .complete(&simple_request(), &CancellationToken::new())
        .unwrap();

    let requests = transport.requests();
    assert_eq!(requests[0].url, "http://localhost:11434/api/chat");
    assert_eq!(requests[1].url, "http://localhost:11434/api/chat");
}
