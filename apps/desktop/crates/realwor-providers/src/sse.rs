//! Incremental Server-Sent Events decoder.
//!
//! The decoder implements the event-dispatch rules of the HTML SSE
//! specification that matter for model provider streams: lines are grouped
//! into events terminated by a blank line, multiple `data:` lines are joined
//! with newlines, comments and unknown fields are ignored, and one optional
//! space after the colon is stripped. It does not do any I/O, so it can be fed
//! recorded fixtures line by line.
//!
//! [`SseDecoder::finish`] is a deliberate leniency for provider streams: at
//! end of input it flushes a pending event whose terminating blank line was
//! omitted. Strict SSE would discard it, but several compatible servers omit
//! the final blank line after their last chunk.

/// One dispatched Server-Sent Event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// Value of the `event:` field, if the sender supplied one. `None` means
    /// the default event type (`message`).
    pub event: Option<String>,
    /// Data lines joined by `\n`, with the final newline removed.
    pub data: String,
    /// Last event id seen on the stream, if any.
    pub id: Option<String>,
    /// Reconnection delay in milliseconds, if the sender supplied one.
    pub retry: Option<u64>,
}

/// Incremental SSE parser. Feed it one line at a time via
/// [`SseDecoder::push_line`].
#[derive(Clone, Debug, Default)]
pub struct SseDecoder {
    data: String,
    event: Option<String>,
    last_event_id: Option<String>,
    retry: Option<u64>,
}

impl SseDecoder {
    /// Create an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one line without its line terminator.
    ///
    /// Returns an [`SseEvent`] when the line completes an event, otherwise
    /// `None`.
    pub fn push_line(&mut self, line: &str) -> Option<SseEvent> {
        // Accept callers that pass a trailing CR (CRLF input split on LF).
        let line = line.strip_suffix('\r').unwrap_or(line);

        if line.is_empty() {
            if self.data.is_empty() {
                // A blank line with no data ends any pending event type but
                // dispatches nothing.
                self.event = None;
                return None;
            }
            let mut data = std::mem::take(&mut self.data);
            if data.ends_with('\n') {
                data.pop();
            }
            return Some(SseEvent {
                event: self.event.take(),
                data,
                id: self.last_event_id.clone(),
                retry: self.retry,
            });
        }

        // Comment line.
        if line.starts_with(':') {
            return None;
        }

        let (field, value) = match line.find(':') {
            Some(index) => {
                let value = &line[index + 1..];
                (&line[..index], value.strip_prefix(' ').unwrap_or(value))
            }
            None => (line, ""),
        };

        match field {
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "event" => self.event = Some(value.to_owned()),
            "id" => {
                if !value.contains('\0') {
                    self.last_event_id = Some(value.to_owned());
                }
            }
            "retry" => match value.parse::<u64>() {
                Ok(milliseconds)
                    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) =>
                {
                    self.retry = Some(milliseconds);
                }
                _ => {}
            },
            // Unknown fields are ignored per the SSE specification.
            _ => {}
        }
        None
    }

    /// Flush a pending event at end of input.
    ///
    /// This is lenient with respect to strict SSE (see the module docs): if
    /// data was accumulated without a final blank line, the event is
    /// dispatched. Returns `None` when nothing is pending.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if self.data.is_empty() {
            self.event = None;
            return None;
        }
        self.push_line("")
    }
}
