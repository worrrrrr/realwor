//! Cancellable, line-oriented reading of a streaming [`HttpResponse`].
//!
//! [`Transport::send`] is synchronous and may block in DNS, connect, TLS, or
//! while waiting for the next token. To keep cooperative cancellation prompt
//! even in those phases, one short-lived worker thread performs the blocking
//! transport call and body reads and forwards response chunks over an mpsc
//! channel. The provider call itself never blocks on the network: it waits on
//! the channel with a short timeout and checks the [`CancellationToken`]
//! between waits. If the token is cancelled (or the sink asks to cancel), the
//! call returns [`ProviderError::Cancelled`] promptly and drops the receiver;
//! the worker then stops at its next send.
//!
//! Deliberate limitation: dropping the receiver cannot preempt a thread that is
//! blocked inside the transport or body reader. Such a worker is abandoned
//! until the underlying I/O returns (the bundled [`UreqTransport`] bounds this
//! with connect and per-read timeouts). The provider call's result does not
//! depend on that thread finishing.

use std::io::{ErrorKind, Read};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use realwor_agent_core::{CancellationToken, ProviderError};

use crate::transport::{HttpRequest, HttpResponse, Transport};

/// How often a blocked provider call wakes up to check for cancellation.
pub(crate) const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Chunk size used when draining a response body.
const READ_CHUNK_BYTES: usize = 8 * 1024;

/// Upper bound for a single response line. SSE and NDJSON lines are small;
/// one large tool-call argument could be bigger than usual, but 16 MiB is far
/// beyond any legitimate single line and protects against a broken peer.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Events sent from the transport worker to the provider call.
enum TransportEvent {
    Head {
        status: u16,
        headers: Vec<(String, String)>,
    },
    Chunk(Vec<u8>),
    End,
    Error(ProviderError),
}

/// Reader for a streaming HTTP response that cooperatively honours a
/// cancellation token.
pub(crate) struct ResponseReader {
    rx: Receiver<TransportEvent>,
    buffer: Vec<u8>,
    cancellation: CancellationToken,
    poll_interval: Duration,
    status: u16,
    headers: Vec<(String, String)>,
    eof: bool,
}

impl ResponseReader {
    /// Start the transport worker for `request` and wait for the response
    /// headers. Returns [`ProviderError::Cancelled`] if the token is cancelled
    /// while waiting.
    pub(crate) fn new(
        transport: Arc<dyn Transport>,
        request: HttpRequest,
        cancellation: CancellationToken,
        poll_interval: Duration,
    ) -> Result<Self, ProviderError> {
        let (sender, rx) = mpsc::channel();
        thread::Builder::new()
            .name("realwor-provider-http".to_owned())
            .spawn(move || pump_response(transport, request, sender))
            .map_err(|error| {
                ProviderError::Transport(format!(
                    "failed to start provider transport thread: {error}"
                ))
            })?;

        let mut reader = Self {
            rx,
            buffer: Vec::new(),
            cancellation,
            // If the caller supplied a zero interval, avoid a busy spin.
            poll_interval: poll_interval.max(Duration::from_millis(1)),
            status: 0,
            headers: Vec::new(),
            eof: false,
        };

        loop {
            if reader.cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            match reader.rx.recv_timeout(reader.poll_interval) {
                Ok(TransportEvent::Head { status, headers }) => {
                    reader.status = status;
                    reader.headers = headers;
                    return Ok(reader);
                }
                Ok(TransportEvent::Error(error)) => return Err(error),
                Ok(TransportEvent::Chunk(_)) | Ok(TransportEvent::End) => {
                    return Err(ProviderError::Transport(
                        "provider transport returned a body before response headers".into(),
                    ))
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(ProviderError::Transport(
                        "provider transport closed before returning a response".into(),
                    ))
                }
            }
        }
    }

    /// HTTP status code of the response.
    pub(crate) fn status(&self) -> u16 {
        self.status
    }

    /// Response headers.
    pub(crate) fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// Look up a response header by case-insensitive name.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        crate::transport::header_value(&self.headers, name)
    }

    /// Read the next line, without its `\n` or `\r\n` terminator.
    ///
    /// Returns `Ok(None)` at end of stream. A final line without a trailing
    /// newline is still returned. Invalid UTF-8 is reported as
    /// [`ProviderError::Protocol`]. Cancellation is checked before every
    /// blocking wait.
    pub(crate) fn next_line(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if self.cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            if let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let mut line: Vec<u8> = self.buffer.drain(..=position).collect();
                line.pop(); // trailing '\n'
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return decode_line(line).map(Some);
            }
            if self.eof {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                let mut line = std::mem::take(&mut self.buffer);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return decode_line(line).map(Some);
            }

            match self.next_event()? {
                Some(TransportEvent::Chunk(data)) => {
                    self.buffer.extend_from_slice(&data);
                    if self.buffer.len() > MAX_LINE_BYTES {
                        return Err(ProviderError::Protocol(format!(
                            "provider response line exceeds {MAX_LINE_BYTES} bytes"
                        )));
                    }
                }
                Some(TransportEvent::Head { .. }) => {}
                Some(TransportEvent::Error(error)) => return Err(error),
                Some(TransportEvent::End) | None => {}
            }
        }
    }

    /// Read the rest of the response body, at most `limit` bytes.
    ///
    /// Used for error bodies and for providers that answer with one complete
    /// JSON document instead of a stream. Cancellation is honoured while
    /// reading.
    pub(crate) fn read_to_end_up_to(mut self, limit: usize) -> Result<Vec<u8>, ProviderError> {
        let mut out = std::mem::take(&mut self.buffer);
        if out.len() > limit {
            out.truncate(limit);
            return Ok(out);
        }
        while out.len() < limit && !self.eof {
            match self.next_event()? {
                Some(TransportEvent::Chunk(data)) => {
                    let remaining = limit - out.len();
                    if data.len() > remaining {
                        out.extend_from_slice(&data[..remaining]);
                        break;
                    }
                    out.extend_from_slice(&data);
                }
                Some(TransportEvent::Error(error)) => return Err(error),
                Some(TransportEvent::Head { .. }) | Some(TransportEvent::End) | None => {}
            }
        }
        Ok(out)
    }

    /// Wait for the next transport event, waking periodically to check
    /// cancellation. `End` is reported as `Ok(None)`; a disconnected channel
    /// before `End` is a transport failure.
    fn next_event(&mut self) -> Result<Option<TransportEvent>, ProviderError> {
        loop {
            if self.cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            match self.rx.recv_timeout(self.poll_interval) {
                Ok(TransportEvent::Head { .. }) => continue,
                Ok(TransportEvent::End) => {
                    self.eof = true;
                    return Ok(None);
                }
                Ok(TransportEvent::Chunk(data)) => return Ok(Some(TransportEvent::Chunk(data))),
                Ok(TransportEvent::Error(error)) => return Err(error),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    self.eof = true;
                    return Err(ProviderError::Transport(
                        "provider response stream closed unexpectedly".into(),
                    ));
                }
            }
        }
    }
}

fn decode_line(line: Vec<u8>) -> Result<String, ProviderError> {
    String::from_utf8(line).map_err(|error| {
        ProviderError::Protocol(format!("provider response is not valid UTF-8: {error}"))
    })
}

/// Worker loop: block on the transport, then forward response bytes until the
/// body ends, the transport fails, or the consumer goes away.
fn pump_response(
    transport: Arc<dyn Transport>,
    request: HttpRequest,
    sender: mpsc::Sender<TransportEvent>,
) {
    let response = match transport.send(&request) {
        Ok(response) => response,
        Err(error) => {
            let _ = sender.send(TransportEvent::Error(error));
            return;
        }
    };
    let HttpResponse {
        status,
        headers,
        mut body,
    } = response;
    if sender
        .send(TransportEvent::Head { status, headers })
        .is_err()
    {
        return;
    }
    let mut buffer = [0u8; READ_CHUNK_BYTES];
    loop {
        match body.read(&mut buffer) {
            Ok(0) => {
                let _ = sender.send(TransportEvent::End);
                break;
            }
            Ok(read) => {
                let event = TransportEvent::Chunk(buffer[..read].to_vec());
                if sender.send(event).is_err() {
                    break;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = sender.send(TransportEvent::Error(ProviderError::Transport(format!(
                    "failed to read provider response body: {error}"
                ))));
                break;
            }
        }
    }
}
