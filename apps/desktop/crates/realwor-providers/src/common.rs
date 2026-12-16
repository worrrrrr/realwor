//! Small helpers shared by the concrete provider adapters.

use realwor_agent_core::{
    CancellationToken, FinishReason, ProviderError, ProviderEvent, StreamControl, StreamSink,
    ToolSpec,
};
use serde_json::{json, Value};

/// Maximum number of bytes read from a non-2xx error response before it is
/// turned into a [`ProviderError`]. Longer bodies are truncated.
pub(crate) const MAX_ERROR_BODY_BYTES: usize = 256 * 1024;

/// Maximum number of bytes read when a provider returns a complete
/// (non-streaming) JSON response instead of an event stream.
pub(crate) const MAX_JSON_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Deliver one event to the sink with the cancellation checks required by the
/// [`realwor_agent_core::Provider`] contract.
///
/// The token is checked before every event, so an event is never delivered
/// after cancellation. If the sink returns [`StreamControl::Cancel`] the call
/// fails with [`ProviderError::Cancelled`]; adapters must not emit a
/// `Finished` event afterwards.
pub(crate) fn emit(
    sink: &mut dyn StreamSink,
    cancellation: &CancellationToken,
    event: ProviderEvent,
) -> Result<(), ProviderError> {
    if cancellation.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    match sink.on_event(event) {
        StreamControl::Continue => Ok(()),
        StreamControl::Cancel => Err(ProviderError::Cancelled),
    }
}

/// A model that emitted tool-call deltas but reported a plain `stop` still
/// wants its tools executed. Normalize that to [`FinishReason::ToolCalls`] so
/// the runtime does not have to special-case provider quirks.
pub(crate) fn normalize_finish_reason(reason: FinishReason, saw_tool_calls: bool) -> FinishReason {
    match (reason, saw_tool_calls) {
        (FinishReason::Stop, true) => FinishReason::ToolCalls,
        (reason, _) => reason,
    }
}

/// Tools in the `{"type":"function","function":{...}}` shape used by OpenAI
/// Chat Completions and by Ollama's `/api/chat`.
pub(crate) fn function_tools(tools: &[ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            })
        })
        .collect()
}

/// A JSON array of strings.
pub(crate) fn string_array(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}
