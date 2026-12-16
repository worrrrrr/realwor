//! Opt-in smoke test for the real `ureq` transport.
//!
//! The normal `cargo test` run never executes this test: it is `#[ignore]`d so
//! the offline suite does not open any socket. It was added to exercise the
//! real transport end to end against a throwaway loopback server (not a live
//! model API).
//!
//! Run it explicitly with:
//!
//! ```text
//! cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-providers \
//!     --test loopback -- --ignored
//! ```

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use common::OPENAI_TOOL_CALLS;
use realwor_agent_core::{CancellationToken, ChatRequest, FinishReason, Message, Provider};
use realwor_providers::{OpenAiProvider, ProviderConfig};

#[test]
#[ignore = "opens a loopback TCP socket; run explicitly with --ignored"]
fn real_ureq_transport_streams_sse_over_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let address = listener.local_addr().expect("loopback address");
    let body = OPENAI_TOOL_CALLS.as_bytes().to_vec();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept connection");

        // Read the request headers and the JSON body (Content-Length is set by
        // ureq) so the client is not answered before it finishes sending.
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let read = stream.read(&mut buffer).expect("read request");
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
            let Some(header_end) = request
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .map(|position| position + 4)
            else {
                continue;
            };
            let headers = String::from_utf8_lossy(&request[..header_end]).to_ascii_lowercase();
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if request.len() >= header_end + content_length {
                break;
            }
        }
        let request_text = String::from_utf8_lossy(&request).to_ascii_lowercase();
        assert!(
            request_text.starts_with("post /v1/chat/completions http/1.1"),
            "unexpected request line: {}",
            request_text.lines().next().unwrap_or("")
        );
        assert!(
            !request_text.contains("\r\nauthorization:"),
            "no API key was configured, so no Authorization header may be sent"
        );

        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).expect("write head");
        stream.flush().expect("flush head");

        // Split the fixture into deliberately awkward pieces so ureq's body
        // reader and the provider's line reassembly are both exercised.
        for chunk in body.chunks(37) {
            stream.write_all(chunk).expect("write chunk");
            stream.flush().expect("flush chunk");
            thread::yield_now();
        }
    });

    let provider = OpenAiProvider::new(ProviderConfig::new(
        format!("http://{address}/v1"),
        "gpt-4o-mini",
    ));
    let request = ChatRequest::new(
        "gpt-4o-mini",
        vec![Message::user("sess_loopback", "read a.txt")],
    );
    let response = provider
        .complete(&request, &CancellationToken::new())
        .expect("complete over loopback");

    assert_eq!(response.text(), "Let me check.");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.content.len(), 3);
    assert_eq!(response.usage.input_tokens, 20);
    assert_eq!(response.usage.output_tokens, 9);

    server.join().expect("loopback server thread panicked");
}
