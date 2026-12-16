//! Streaming agent events.
//!
//! [`AgentEvent`] is the vocabulary the runtime emits while a run executes:
//! lifecycle boundaries, assistant text deltas, tool calls and results,
//! permission requests/resolutions and errors. Events are pure data (serializable
//! with serde) so they can be sent to a UI, stored for replay, or logged.
//!
//! [`EventRecord`] wraps an event with a per-run sequence number and a
//! timestamp. Sequence numbers are assigned by the [`crate::EventStore`] when
//! the event is appended and start at 1 for each run; ordering of records for a
//! run is therefore well defined even if events arrive from different threads.

use serde::{Deserialize, Serialize};

use crate::ids::{MessageId, PermissionRequestId, RunId, SessionId, ToolCallId};
use crate::permission::{PermissionDecision, PermissionRequest, UserPermissionChoice};
use crate::session::RunStatus;
use crate::usage::Usage;

/// One event in the life of a run.
///
/// Serialized as a JSON object tagged by `"type"`: `"run_started"`,
/// `"text_delta"`, `"tool_call"`, `"tool_result"`, `"permission_requested"`,
/// `"permission_resolved"`, `"error"`, or `"run_finished"`.
///
/// Ordering conventions for the runtime:
///
/// * `RunStarted` is first and carries the session and model.
/// * `TextDelta` events grow the assistant message identified by `message_id`;
///   the runtime creates that message and persists the final text.
/// * `ToolCall` announces a complete tool call (id, name, arguments) before
///   execution; `ToolResult` reports its outcome using the same `call_id`.
/// * `PermissionRequested` is emitted only when the policy answered "ask"; the
///   matching `PermissionResolved` carries the final decision and, when the
///   user answered, their choice.
/// * A non-fatal `Error` is informational; a `fatal` error is followed by
///   `RunFinished` with a terminal non-completed status.
/// * `RunFinished` is last, carries the final status and total usage, and
///   terminates the event stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// A run started executing.
    RunStarted {
        /// Run that started.
        run_id: RunId,
        /// Session containing the run.
        session_id: SessionId,
        /// Model id for the run, if selected.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// A chunk of assistant text was produced.
    TextDelta {
        /// Run producing the text.
        run_id: RunId,
        /// Assistant message the delta belongs to.
        message_id: MessageId,
        /// Text fragment to append.
        delta: String,
    },
    /// The model requested a tool call.
    ToolCall {
        /// Run that requested the call.
        run_id: RunId,
        /// Call id shared with the matching [`AgentEvent::ToolResult`].
        call_id: ToolCallId,
        /// Tool name.
        name: String,
        /// Complete arguments as JSON.
        arguments: serde_json::Value,
    },
    /// A tool call finished (successfully or in-band with `is_error`).
    ToolResult {
        /// Run that executed the call.
        run_id: RunId,
        /// Call id from the matching [`AgentEvent::ToolCall`].
        call_id: ToolCallId,
        /// Text result.
        content: String,
        /// Whether the tool reported an in-band failure.
        is_error: bool,
    },
    /// The policy required user approval for an action.
    PermissionRequested {
        /// Run that needs approval.
        run_id: RunId,
        /// Id used by the matching [`AgentEvent::PermissionResolved`].
        request_id: PermissionRequestId,
        /// The request to show the user.
        request: PermissionRequest,
    },
    /// A previously requested (or automatically resolved) permission was
    /// resolved.
    PermissionResolved {
        /// Run the decision applies to.
        run_id: RunId,
        /// Id from the matching [`AgentEvent::PermissionRequested`].
        request_id: PermissionRequestId,
        /// Final decision after policy evaluation / user choice.
        decision: PermissionDecision,
        /// The user's choice when a user answered; `None` if the runtime
        /// resolved the request without asking.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<UserPermissionChoice>,
    },
    /// An error occurred during the run.
    Error {
        /// Run the error belongs to.
        run_id: RunId,
        /// Human-readable error message.
        message: String,
        /// Whether the run cannot continue. A fatal error is followed by a
        /// [`AgentEvent::RunFinished`] with a terminal status.
        fatal: bool,
    },
    /// The run reached a terminal status.
    RunFinished {
        /// Run that finished.
        run_id: RunId,
        /// Terminal status.
        status: RunStatus,
        /// Total token usage accumulated by the run.
        usage: Usage,
        /// Final error message when the run failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

impl AgentEvent {
    /// The run this event belongs to.
    pub fn run_id(&self) -> &RunId {
        match self {
            Self::RunStarted { run_id, .. }
            | Self::TextDelta { run_id, .. }
            | Self::ToolCall { run_id, .. }
            | Self::ToolResult { run_id, .. }
            | Self::PermissionRequested { run_id, .. }
            | Self::PermissionResolved { run_id, .. }
            | Self::Error { run_id, .. }
            | Self::RunFinished { run_id, .. } => run_id,
        }
    }

    /// Stable string name of the event variant, matching its serde `"type"`
    /// tag. Useful for filtering and logs.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::RunStarted { .. } => "run_started",
            Self::TextDelta { .. } => "text_delta",
            Self::ToolCall { .. } => "tool_call",
            Self::ToolResult { .. } => "tool_result",
            Self::PermissionRequested { .. } => "permission_requested",
            Self::PermissionResolved { .. } => "permission_resolved",
            Self::Error { .. } => "error",
            Self::RunFinished { .. } => "run_finished",
        }
    }

    /// Whether this event ends the run's event stream. Only
    /// [`AgentEvent::RunFinished`] is terminal; an error event is not, even
    /// when fatal, because a `RunFinished` must follow it.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::RunFinished { .. })
    }
}

/// An event with its position in the run's event stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventRecord {
    /// Per-run sequence number, starting at 1 and increasing by 1.
    pub seq: u64,
    /// Time the record was appended, in milliseconds since the UNIX epoch.
    pub at_ms: u64,
    /// The event itself.
    pub event: AgentEvent,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::{
        AskReason, Capability, DenialReason, PermissionMode, PermissionTarget,
    };
    use std::path::PathBuf;

    fn run() -> RunId {
        RunId::from("run_evt")
    }

    fn text_event(delta: &str) -> AgentEvent {
        AgentEvent::TextDelta {
            run_id: run(),
            message_id: MessageId::from("msg_1"),
            delta: delta.into(),
        }
    }

    fn events() -> Vec<AgentEvent> {
        vec![
            AgentEvent::RunStarted {
                run_id: run(),
                session_id: SessionId::from("sess_1"),
                model: Some("model-a".into()),
            },
            text_event("hello"),
            AgentEvent::ToolCall {
                run_id: run(),
                call_id: ToolCallId::from("call_1"),
                name: "read_file".into(),
                arguments: serde_json::json!({"path": "a.txt"}),
            },
            AgentEvent::ToolResult {
                run_id: run(),
                call_id: ToolCallId::from("call_1"),
                content: "body".into(),
                is_error: false,
            },
            AgentEvent::PermissionRequested {
                run_id: run(),
                request_id: PermissionRequestId::from("perm_1"),
                request: PermissionRequest::write_path("/outside/file.txt")
                    .with_run_id(run())
                    .with_reason("write outside"),
            },
            AgentEvent::PermissionResolved {
                run_id: run(),
                request_id: PermissionRequestId::from("perm_1"),
                decision: PermissionDecision::Deny {
                    reason: DenialReason::UserDenied,
                },
                choice: Some(UserPermissionChoice::Deny),
            },
            AgentEvent::Error {
                run_id: run(),
                message: "tool failed".into(),
                fatal: false,
            },
            AgentEvent::RunFinished {
                run_id: run(),
                status: RunStatus::Completed,
                usage: Usage::new(10, 20),
                error: None,
            },
        ]
    }

    #[test]
    fn every_event_variant_reports_its_run_and_kind() {
        let expected = [
            "run_started",
            "text_delta",
            "tool_call",
            "tool_result",
            "permission_requested",
            "permission_resolved",
            "error",
            "run_finished",
        ];
        let events = events();
        assert_eq!(events.len(), expected.len());
        for (event, kind) in events.iter().zip(expected) {
            assert_eq!(event.run_id(), &run());
            assert_eq!(event.kind(), kind);
            let json = serde_json::to_value(event).unwrap();
            assert_eq!(json["type"], kind);
        }
    }

    #[test]
    fn every_event_round_trips_through_json() {
        for event in events() {
            let json = serde_json::to_string(&event).unwrap();
            let decoded: AgentEvent = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn only_run_finished_is_terminal() {
        let events = events();
        for event in &events {
            assert_eq!(event.is_terminal(), event.kind() == "run_finished");
        }
        assert!(events.last().unwrap().is_terminal());
    }

    #[test]
    fn permission_events_keep_request_and_decision_payloads() {
        let requested = events()[4].clone();
        let json = serde_json::to_value(&requested).unwrap();
        assert_eq!(json["type"], "permission_requested");
        assert_eq!(json["request"]["target"]["type"], "path");
        assert_eq!(json["request_id"], "perm_1");

        let resolved = events()[5].clone();
        let json = serde_json::to_value(&resolved).unwrap();
        assert_eq!(json["decision"]["decision"], "deny");
        assert_eq!(json["decision"]["reason"]["type"], "user_denied");
        assert_eq!(json["choice"], "deny");

        let allowed = AgentEvent::PermissionResolved {
            run_id: run(),
            request_id: PermissionRequestId::from("perm_2"),
            decision: PermissionDecision::Ask {
                reason: AskReason::ExecuteRequiresApproval,
            },
            choice: None,
        };
        let decoded: AgentEvent =
            serde_json::from_str(&serde_json::to_string(&allowed).unwrap()).unwrap();
        assert_eq!(decoded, allowed);
        let value = serde_json::to_value(&allowed).unwrap();
        assert!(value.get("choice").is_none());
    }

    #[test]
    fn event_record_round_trips() {
        let record = EventRecord {
            seq: 7,
            at_ms: 1_700_000_000_123,
            event: text_event("chunk"),
        };
        let json = serde_json::to_string(&record).unwrap();
        let decoded: EventRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, record);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["seq"], 7);
        assert_eq!(value["at_ms"], 1_700_000_000_123u64);
        assert_eq!(value["event"]["type"], "text_delta");
    }

    #[test]
    fn ask_reason_variants_serialize_with_a_type_tag() {
        // Touch the remaining permission types here to ensure events with
        // denials and asks serialize consistently.
        let decision = PermissionDecision::Ask {
            reason: AskReason::OutsideWorkspace {
                path: PathBuf::from("/tmp/outside"),
            },
        };
        let value = serde_json::to_value(&decision).unwrap();
        assert_eq!(value["decision"], "ask");
        assert_eq!(value["reason"]["type"], "outside_workspace");

        let denial = PermissionDecision::Deny {
            reason: DenialReason::ModeCeiling {
                mode: PermissionMode::ReadOnly,
                capability: Capability::Write,
            },
        };
        let value = serde_json::to_value(&denial).unwrap();
        assert_eq!(value["decision"], "deny");
        assert_eq!(value["reason"]["type"], "mode_ceiling");
        assert_eq!(value["reason"]["mode"], "read_only");
        assert_eq!(value["reason"]["capability"], "write");

        let target = PermissionTarget::command("git", ["status"], "/tmp/ws");
        assert_eq!(serde_json::to_value(target).unwrap()["type"], "command");
    }
}
