//! Offline contract tests: SSE decoding, cooperative cancellation, scripted
//! provider chains and object safety. No test in this file opens a socket.

mod common;

use std::io::{self, Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::{ChunkedReader, FakeTransport, RecordingSink, OPENAI_TEXT, OPENAI_TOOL_CALLS};
use realwor_agent_core::{
    CancellationToken, ChatRequest, Content, FinishReason, Message, Provider, ProviderError,
    ProviderEvent, Role, SessionId, StreamControl, StreamSink, ToolCallId, Usage,
};
use realwor_providers::{
    HttpRequest, HttpResponse, MockProvider, OpenAiProvider, ProviderConfig, SseDecoder, Transport,
};

fn request() -> ChatRequest {
    ChatRequest::new(
        "gpt-4o-mini",
        vec![
            Message::system("sess_test", "You are a careful agent."),
            Message::user("sess_test", "hi"),
        ],
    )
}

fn openai_provider(transport: Arc<dyn Transport>) -> OpenAiProvider {
    OpenAiProvider::with_transport(
        ProviderConfig::new("https://api.example.test/v1", "gpt-4o-mini"),
        transport,
    )
}

#[test]
fn sse_decoder_handles_multiline_data_comments_unknown_fields_and_eof_flush() {
    let mut decoder = SseDecoder::new();
    assert_eq!(decoder.push_line(": keep-alive"), None);
    assert_eq!(decoder.push_line("event: custom"), None);
    assert_eq!(decoder.push_line("id: 42"), None);
    assert_eq!(decoder.push_line("retry: 1500"), None);
    assert_eq!(decoder.push_line("unknown: ignored"), None);
    assert_eq!(decoder.push_line("data: first line"), None);
    assert_eq!(decoder.push_line("data:second line"), None);
    assert_eq!(decoder.push_line("data:"), None);
    let event = decoder.push_line("").expect("blank line dispatches");
    assert_eq!(event.event.as_deref(), Some("custom"));
    assert_eq!(event.data, "first line\nsecond line\n");
    assert_eq!(event.id.as_deref(), Some("42"));
    assert_eq!(event.retry, Some(1500));

    // A block without data dispatches nothing and resets the event type.
    assert_eq!(decoder.push_line("event: ignored"), None);
    assert_eq!(decoder.push_line(""), None);
    assert_eq!(decoder.push_line("data: only"), None);
    let event = decoder.push_line("").unwrap();
    assert_eq!(event.event, None);
    assert_eq!(event.data, "only");

    // CRLF content passed straight to the decoder (without the line reader)
    // is accepted as well.
    assert_eq!(decoder.push_line("data: crlf\r"), None);
    let event = decoder
        .push_line("\r")
        .expect("CR-only blank line dispatches");
    assert_eq!(event.data, "crlf");

    // EOF without the terminating blank line is flushed by finish().
    assert_eq!(decoder.push_line("data: last"), None);
    let event = decoder.finish().expect("pending event is flushed");
    assert_eq!(event.data, "last");
    assert_eq!(decoder.finish(), None);
}

#[test]
fn pre_cancelled_token_does_not_call_transport_or_emit_events() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let provider = openai_provider(transport.clone());
    let token = CancellationToken::new();
    token.cancel();
    let mut sink = RecordingSink::new();

    let error = provider
        .stream_chat(&request(), &token, &mut sink)
        .unwrap_err();

    assert_eq!(error, ProviderError::Cancelled);
    assert!(sink.events.is_empty());
    assert_eq!(transport.request_count(), 0);
}

#[test]
fn sink_cancel_stops_the_stream_and_no_finished_event_follows() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let provider = openai_provider(transport.clone());
    let mut sink = RecordingSink::cancelling_after(1);

    let error = provider
        .stream_chat(&request(), &CancellationToken::new(), &mut sink)
        .unwrap_err();

    assert_eq!(error, ProviderError::Cancelled);
    assert_eq!(
        sink.events,
        vec![ProviderEvent::TextDelta {
            delta: "Hello".into()
        }]
    );
    assert_eq!(transport.request_count(), 1);
}

struct TokenCancellingSink {
    token: CancellationToken,
    events: Vec<ProviderEvent>,
}

impl StreamSink for TokenCancellingSink {
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
        self.events.push(event);
        self.token.cancel();
        StreamControl::Continue
    }
}

#[test]
fn token_cancellation_between_events_stops_the_stream_without_finished() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let provider = openai_provider(transport.clone());
    let token = CancellationToken::new();
    let mut sink = TokenCancellingSink {
        token: token.clone(),
        events: Vec::new(),
    };

    let error = provider
        .stream_chat(&request(), &token, &mut sink)
        .unwrap_err();

    assert_eq!(error, ProviderError::Cancelled);
    assert_eq!(
        sink.events,
        vec![ProviderEvent::TextDelta {
            delta: "Hello".into()
        }]
    );
    assert!(!sink
        .events
        .iter()
        .any(|event| matches!(event, ProviderEvent::Finished { .. })));
    assert_eq!(transport.request_count(), 1);
}

/// Transport that blocks in `send` until its gate is opened.
struct GatedTransport {
    gate: Arc<(Mutex<bool>, Condvar)>,
    requests: AtomicUsize,
}

impl Transport for GatedTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, ProviderError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let (lock, condition) = &*self.gate;
        let mut released = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while !*released {
            let (guard, timeout) = condition
                .wait_timeout(released, Duration::from_secs(10))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            released = guard;
            if timeout.timed_out() {
                break;
            }
        }
        Ok(HttpResponse::from_text(
            200,
            "text/event-stream",
            OPENAI_TEXT,
        ))
    }
}

#[test]
fn cancellation_is_prompt_while_transport_blocks_before_response_headers() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let transport = Arc::new(GatedTransport {
        gate: gate.clone(),
        requests: AtomicUsize::new(0),
    });
    let provider = openai_provider(transport.clone());
    let token = CancellationToken::new();
    let call_token = token.clone();
    let call_request = request();

    let handle = std::thread::spawn(move || provider.complete(&call_request, &call_token));

    let deadline = Instant::now() + Duration::from_secs(5);
    while transport.requests.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "transport was never entered");
        std::thread::sleep(Duration::from_millis(5));
    }

    let cancelled_at = Instant::now();
    token.cancel();
    let result = handle.join().expect("provider thread panicked");
    let elapsed = cancelled_at.elapsed();
    assert_eq!(result, Err(ProviderError::Cancelled));
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation took {elapsed:?}"
    );
    assert_eq!(
        transport.requests.load(Ordering::SeqCst),
        1,
        "no second HTTP attempt after cancellation"
    );

    // Let the blocked transport worker finish and exit.
    let (lock, condition) = &*gate;
    *lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
    condition.notify_all();
}

/// Body reader that returns one initial chunk, then blocks until its gate is
/// opened (and then reports EOF).
struct GatedBody {
    first: Option<Vec<u8>>,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Read for GatedBody {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(mut data) = self.first.take() {
            let count = data.len().min(buffer.len());
            buffer[..count].copy_from_slice(&data[..count]);
            if count < data.len() {
                data.drain(..count);
                self.first = Some(data);
            }
            return Ok(count);
        }
        let (lock, condition) = &*self.gate;
        let mut released = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while !*released {
            let (guard, timeout) = condition
                .wait_timeout(released, Duration::from_secs(10))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            released = guard;
            if timeout.timed_out() {
                break;
            }
        }
        Ok(0)
    }
}

struct NotifyingSink {
    notify: mpsc::Sender<()>,
    events: Vec<ProviderEvent>,
}

impl StreamSink for NotifyingSink {
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
        if self.events.is_empty() {
            let _ = self.notify.send(());
        }
        self.events.push(event);
        StreamControl::Continue
    }
}

#[test]
fn cancellation_is_prompt_while_waiting_for_the_next_body_chunk() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let first_chunk = "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"first\"},\"finish_reason\":null}]}\n\n";
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(HttpResponse::new(
        200,
        vec![("content-type".to_owned(), "text/event-stream".to_owned())],
        GatedBody {
            first: Some(first_chunk.as_bytes().to_vec()),
            gate: gate.clone(),
        },
    ));
    let provider = openai_provider(transport);
    let token = CancellationToken::new();
    let call_token = token.clone();
    let (notify, notified) = mpsc::channel();

    let handle = std::thread::spawn(move || {
        let mut sink = NotifyingSink {
            notify,
            events: Vec::new(),
        };
        let result = provider.stream_chat(&request(), &call_token, &mut sink);
        (result, sink.events)
    });

    notified
        .recv_timeout(Duration::from_secs(5))
        .expect("first text delta was not delivered");
    let cancelled_at = Instant::now();
    token.cancel();
    let (result, events) = handle.join().expect("provider thread panicked");
    let elapsed = cancelled_at.elapsed();

    assert_eq!(result, Err(ProviderError::Cancelled));
    assert_eq!(
        events,
        vec![ProviderEvent::TextDelta {
            delta: "first".into()
        }]
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation took {elapsed:?}"
    );

    // Let the blocked body reader finish and exit.
    let (lock, condition) = &*gate;
    *lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
    condition.notify_all();
}

#[test]
fn fixtures_are_reassembled_from_tiny_body_chunks() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(HttpResponse::new(
        200,
        vec![("content-type".to_owned(), "text/event-stream".to_owned())],
        ChunkedReader::new(OPENAI_TOOL_CALLS, 7),
    ));
    let response = openai_provider(transport)
        .complete(&request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Let me check.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.content.len(), 3);
}

#[test]
fn invalid_utf8_in_a_stream_is_a_protocol_error() {
    let transport = Arc::new(FakeTransport::new());
    transport.push_response(HttpResponse::new(
        200,
        vec![("content-type".to_owned(), "text/event-stream".to_owned())],
        Cursor::new(vec![0xff, 0xfe, b'\n']),
    ));
    let error = openai_provider(transport.clone())
        .complete(&request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Protocol(message) if message.contains("UTF-8")
    ));
    assert_eq!(transport.request_count(), 1);
}

#[test]
fn mock_provider_scripted_chain_drives_a_multi_turn_tool_loop() {
    let mock = Arc::new(MockProvider::new().with_model("mock-1"));
    mock.push_events([
        ProviderEvent::TextDelta {
            delta: "I will read it.".into(),
        },
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some(ToolCallId::from("call_read")),
            name: Some("read_file".into()),
            arguments_delta: "{\"path\":\"a.txt\"}".into(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::new(10, 5),
        },
    ]);
    mock.push_text("The file says hello.");
    let provider: Arc<dyn Provider> = mock.clone();

    let session = SessionId::from("sess_test");
    let mut transcript = vec![
        Message::system(session.clone(), "sys"),
        Message::user(session.clone(), "Read a.txt"),
    ];
    let mut responses = Vec::new();
    for _ in 0..2 {
        let request = ChatRequest::new(provider.models()[0].id.clone(), transcript.clone());
        let response = provider
            .complete(&request, &CancellationToken::new())
            .unwrap();
        transcript.push(Message::assistant(
            session.clone(),
            response.content.clone(),
        ));
        for block in &response.content {
            if let Content::ToolCall {
                id,
                name,
                arguments,
            } = block
            {
                transcript.push(Message::tool_result(
                    session.clone(),
                    id.clone(),
                    format!("{name}:{arguments}"),
                    false,
                ));
            }
        }
        responses.push(response);
    }

    assert_eq!(responses[0].finish_reason, FinishReason::ToolCalls);
    assert_eq!(responses[0].text(), "I will read it.");
    assert_eq!(responses[1].finish_reason, FinishReason::Stop);
    assert_eq!(responses[1].text(), "The file says hello.");
    assert_eq!(responses[1].usage, Usage::default());

    assert_eq!(provider.id(), "mock");
    let models = provider.models();
    assert_eq!(models[0].id, "mock-1");
    assert_eq!(models[0].provider, "mock");
    assert!(models[0].supports_tools);
    assert_eq!(mock.call_count(), 2);
    assert_eq!(mock.pending_scripts(), 0);

    let requests = mock.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].messages.len(), 2);
    assert_eq!(requests[1].messages.len(), 4);
    assert_eq!(requests[1].messages[3].role, Role::Tool);
    assert_eq!(
        requests[1].messages[3].content[0],
        Content::tool_result(
            ToolCallId::from("call_read"),
            "read_file:{\"path\":\"a.txt\"}",
            false
        )
    );
}

#[test]
fn mock_provider_is_cooperative_and_reports_exhaustion_or_missing_finished() {
    let mock = MockProvider::new();
    mock.push_events([
        ProviderEvent::TextDelta {
            delta: "one".into(),
        },
        ProviderEvent::TextDelta {
            delta: "two".into(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::Stop,
            usage: Usage::new(1, 2),
        },
    ]);

    // Pre-cancelled token: nothing is recorded and the script is not consumed.
    let token = CancellationToken::new();
    token.cancel();
    let mut sink = RecordingSink::new();
    assert_eq!(
        mock.stream_chat(&request(), &token, &mut sink).unwrap_err(),
        ProviderError::Cancelled
    );
    assert!(sink.events.is_empty());
    assert_eq!(mock.call_count(), 0);
    assert_eq!(mock.pending_scripts(), 1);

    // Sink cancellation after the first event.
    let mut sink = RecordingSink::cancelling_after(1);
    let error = mock
        .stream_chat(&request(), &CancellationToken::new(), &mut sink)
        .unwrap_err();
    assert_eq!(error, ProviderError::Cancelled);
    assert_eq!(
        sink.events,
        vec![ProviderEvent::TextDelta {
            delta: "one".into()
        }]
    );
    assert_eq!(mock.call_count(), 1);
    assert_eq!(mock.pending_scripts(), 0);

    // The script queue is exhausted.
    let error = mock
        .complete(&request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Other(message) if message.contains("no scripted response")
    ));
    assert_eq!(mock.call_count(), 2);

    // A script without Finished is a protocol error.
    let mock = MockProvider::new();
    mock.push_events([ProviderEvent::TextDelta {
        delta: "partial".into(),
    }]);
    let error = mock
        .complete(&request(), &CancellationToken::new())
        .unwrap_err();
    assert!(matches!(
        &error,
        ProviderError::Protocol(message) if message.contains("Finished")
    ));

    // Events queued after Finished are never delivered.
    let mock = MockProvider::new();
    mock.push_events([
        ProviderEvent::TextDelta {
            delta: "before".into(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::Stop,
            usage: Usage::default(),
        },
        ProviderEvent::TextDelta {
            delta: "after".into(),
        },
    ]);
    let response = mock
        .complete(&request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "before");
}

#[test]
fn providers_are_object_safe_and_work_behind_dyn_provider() {
    let mock = MockProvider::new()
        .with_id("scripted")
        .with_model("mock-v1");
    mock.push_text("hello through dyn");
    let provider: Box<dyn Provider> = Box::new(mock);
    assert_eq!(provider.id(), "scripted");
    let models = provider.models();
    assert_eq!(models[0].id, "mock-v1");
    assert_eq!(models[0].provider, "scripted");
    let response = provider
        .complete(&request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "hello through dyn");

    let transport = Arc::new(FakeTransport::new());
    transport.push_sse(OPENAI_TEXT);
    let openai: Box<dyn Provider> = Box::new(openai_provider(transport));
    let response = openai
        .complete(&request(), &CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Hello, world");
}
