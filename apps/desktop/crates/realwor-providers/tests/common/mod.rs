//! Shared offline test helpers: a scripted transport, a recording sink and
//! fixture contents. No network is used anywhere in these tests.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::{Mutex, MutexGuard};

use realwor_agent_core::{ProviderError, ProviderEvent, StreamControl, StreamSink};
use realwor_providers::{HttpRequest, HttpResponse, Transport};

pub const OPENAI_TEXT: &str = include_str!("../fixtures/openai_text.sse");
pub const OPENAI_TOOL_CALLS: &str = include_str!("../fixtures/openai_tool_calls.sse");
pub const ANTHROPIC_TEXT: &str = include_str!("../fixtures/anthropic_text.sse");
pub const ANTHROPIC_TOOL_USE: &str = include_str!("../fixtures/anthropic_tool_use.sse");
pub const OLLAMA_TEXT: &str = include_str!("../fixtures/ollama_text.ndjson");
pub const OLLAMA_TOOL_CALL: &str = include_str!("../fixtures/ollama_tool_call.ndjson");

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// In-memory transport. Every request is recorded and answered from a queue of
/// scripted responses. An empty queue is a test bug and returns an error.
pub struct FakeTransport {
    requests: Mutex<Vec<HttpRequest>>,
    responses: Mutex<VecDeque<Result<HttpResponse, ProviderError>>>,
}

impl FakeTransport {
    pub fn new() -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push_response(&self, response: HttpResponse) -> &Self {
        lock(&self.responses).push_back(Ok(response));
        self
    }

    pub fn push_error(&self, error: ProviderError) -> &Self {
        lock(&self.responses).push_back(Err(error));
        self
    }

    pub fn push_sse(&self, body: &str) -> &Self {
        self.push_response(HttpResponse::from_text(200, "text/event-stream", body))
    }

    pub fn push_json(&self, body: &str) -> &Self {
        self.push_response(HttpResponse::from_text(200, "application/json", body))
    }

    pub fn push_ndjson(&self, body: &str) -> &Self {
        self.push_response(HttpResponse::from_text(200, "application/x-ndjson", body))
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        lock(&self.requests).clone()
    }

    pub fn request_count(&self) -> usize {
        lock(&self.requests).len()
    }
}

impl Default for FakeTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for FakeTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, ProviderError> {
        lock(&self.requests).push(request.clone());
        let response = lock(&self.responses).pop_front();
        response.unwrap_or_else(|| {
            Err(ProviderError::Other(
                "test transport has no scripted response left".into(),
            ))
        })
    }
}

/// Sink that records every event and can request cancellation after a fixed
/// number of events.
pub struct RecordingSink {
    pub events: Vec<ProviderEvent>,
    pub cancel_after: usize,
}

impl RecordingSink {
    pub fn new() -> Self {
        Self {
            events: Vec::new(),
            cancel_after: usize::MAX,
        }
    }

    pub fn cancelling_after(events: usize) -> Self {
        Self {
            events: Vec::new(),
            cancel_after: events,
        }
    }
}

impl Default for RecordingSink {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamSink for RecordingSink {
    fn on_event(&mut self, event: ProviderEvent) -> StreamControl {
        self.events.push(event);
        if self.events.len() >= self.cancel_after {
            StreamControl::Cancel
        } else {
            StreamControl::Continue
        }
    }
}

/// Body reader that hands out at most `chunk` bytes per `read`, to exercise
/// SSE/NDJSON lines split across transport chunks.
pub struct ChunkedReader {
    data: Vec<u8>,
    position: usize,
    chunk: usize,
}

impl ChunkedReader {
    pub fn new(data: &str, chunk: usize) -> Self {
        Self {
            data: data.as_bytes().to_vec(),
            position: 0,
            chunk: chunk.max(1),
        }
    }
}

impl Read for ChunkedReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.data.len() || buffer.is_empty() {
            return Ok(0);
        }
        let count = self
            .chunk
            .min(buffer.len())
            .min(self.data.len() - self.position);
        buffer[..count].copy_from_slice(&self.data[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

/// Case-insensitive header lookup for recorded requests.
pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Parse a recorded request body as JSON.
pub fn body_json(request: &HttpRequest) -> serde_json::Value {
    serde_json::from_str(&request.body).expect("recorded request body is valid JSON")
}
