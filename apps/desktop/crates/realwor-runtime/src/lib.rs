//! # realwor-runtime
//!
//! The agent execution loop and permission/approval orchestration for the
//! Realwor desktop coding agent.
//!
//! This crate depends only on [`realwor_agent_core`] contracts and
//! `serde_json`. It contains no provider, tool, network, storage or UI
//! implementation: callers supply a [`Provider`](realwor_agent_core::Provider),
//! registered [`Tool`](realwor_agent_core::Tool)s with permission plans, an
//! [`ApprovalHandler`] and optionally a [`RunStore`]. Tests use in-memory fakes.
//!
//! ## What a run does
//!
//! 1. Creates a [`Run`](realwor_agent_core::Run) from the [`RunSpec`] and emits
//!    [`AgentEvent::RunStarted`](realwor_agent_core::AgentEvent::RunStarted).
//! 2. Builds a [`ChatRequest`](realwor_agent_core::ChatRequest) from the
//!    transcript, the registered tool specs, the session/run ids and the
//!    per-run generation options.
//! 3. Streams the response with
//!    [`Provider::stream_chat`](realwor_agent_core::Provider::stream_chat),
//!    forwarding text deltas live as
//!    [`AgentEvent::TextDelta`](realwor_agent_core::AgentEvent::TextDelta) and
//!    accumulating tool-call deltas by index. A complete
//!    [`AgentEvent::ToolCall`](realwor_agent_core::AgentEvent::ToolCall) is
//!    emitted once the call's arguments are valid JSON.
//! 4. For every tool call: derives the required permission requests from the
//!    tool's registered [`ToolPermission`] plan, evaluates them with the
//!    [`PermissionPolicy`], asks the [`ApprovalHandler`] for `Ask` decisions
//!    (while the run is `WaitingForPermission`), and invokes
//!    [`Tool::call`](realwor_agent_core::Tool::call) only when every request was
//!    allowed. Deny rules always win; a handler failure is treated as a denial.
//! 5. Appends the assistant message and one tool-result message per call,
//!    emits [`AgentEvent::ToolResult`](realwor_agent_core::AgentEvent::ToolResult),
//!    and repeats with the enlarged transcript. The loop stops when the model
//!    makes no tool calls (`Completed`), the step limit is reached (`Failed`),
//!    the run is cancelled (`Cancelled`) or a fatal error occurs (`Failed`).
//! 6. Emits [`AgentEvent::RunFinished`](realwor_agent_core::AgentEvent::RunFinished)
//!    with the terminal status and usage, and returns a [`RunOutcome`] holding
//!    the final run, transcript, produced messages and every event.
//!
//! ## Streaming status
//!
//! Streaming is implemented through `Provider::stream_chat`. Text deltas are
//! emitted live. Agent-core's event vocabulary has no partial tool-call event,
//! so tool-call deltas are accumulated and emitted as complete `ToolCall`
//! events at the end of the model call. The runtime never calls
//! `Provider::complete`; it owns the accumulation itself so it can emit those
//! live events.
//!
//! ## Persistence
//!
//! [`AgentRuntime::run_with_store`] writes the run on every lifecycle change
//! (including `WaitingForPermission`/`Running` around an approval), upserts each
//! produced message, and appends each event through the store's
//! [`EventStore`](realwor_agent_core::EventStore) implementation. The session
//! record is owned by the caller. See the [`runtime`] module docs for details
//! and failure behaviour.
//!
//! ## Example (in-memory fakes)
//!
//! ```
//! use std::sync::Arc;
//! use realwor_agent_core::{
//!     AgentEvent, CancellationToken, ChatRequest, FinishReason, Message, ModelInfo,
//!     PermissionMode, PermissionPolicy, Provider, ProviderError, ProviderEvent, StreamControl,
//!     RunStatus, StreamSink, Usage,
//! };
//! use realwor_runtime::{AgentRuntime, RunSpec};
//!
//! struct OneLine;
//! impl Provider for OneLine {
//!     fn id(&self) -> &str { "one-line" }
//!     fn models(&self) -> Vec<ModelInfo> { vec![ModelInfo::new("one-line", "m1")] }
//!     fn stream_chat(
//!         &self,
//!         _request: &ChatRequest,
//!         cancellation: &CancellationToken,
//!         sink: &mut dyn StreamSink,
//!     ) -> Result<(), ProviderError> {
//!         for event in [
//!             ProviderEvent::TextDelta { delta: "hi".into() },
//!             ProviderEvent::Finished { finish_reason: FinishReason::Stop, usage: Usage::new(1, 2) },
//!         ] {
//!             if cancellation.is_cancelled() { return Err(ProviderError::Cancelled); }
//!             if sink.on_event(event) == StreamControl::Cancel { return Err(ProviderError::Cancelled); }
//!         }
//!         Ok(())
//!     }
//! }
//!
//! let workspace = std::env::temp_dir();
//! let policy = PermissionPolicy::new(PermissionMode::ReadOnly, &workspace).unwrap();
//! let runtime = AgentRuntime::new(Arc::new(OneLine), policy);
//! let spec = RunSpec::new(
//!     "sess_demo",
//!     "run_demo",
//!     "m1",
//!     vec![Message::user("sess_demo", "hello")],
//! );
//! let mut seen: Vec<&'static str> = Vec::new();
//! let mut sink = |event: &AgentEvent| seen.push(event.kind());
//! let outcome = runtime.run(spec, &mut sink);
//! assert_eq!(outcome.status, RunStatus::Completed);
//! assert_eq!(outcome.messages.last().unwrap().text_content(), "hi");
//! assert_eq!(seen.first(), Some(&"run_started"));
//! assert_eq!(seen.last(), Some(&"run_finished"));
//! ```
//!
//! ## Enforcement invariant and trust boundary
//!
//! Tools are trusted, permission-unaware code. For every tool call the runtime
//! derives the required permission requests from the tool's registered
//! [`ToolPermission`] plan, evaluates every one with the policy, asks the
//! [`ApprovalHandler`] for `Ask` decisions, and invokes
//! [`Tool::call`](realwor_agent_core::Tool::call) only when every request was
//! allowed. Deny rules are re-checked after every user interaction and a
//! handler failure is treated as a denial. If a plan declares no requirements
//! (for example [`NoPermissionRequired`]), the runtime still obtains a
//! baseline policy decision (a read of the workspace root) before invoking the
//! tool, so no tool runs without a policy decision.
//!
//! The runtime can guarantee this only for the requirements a plan *declares*:
//! permission plans are trusted configuration, not model output, and the
//! runtime cannot verify that a plan mentions every path or program a tool
//! actually touches. Register every tool that can access paths, processes or
//! the network with a plan covering its arguments; [`PathPermission`],
//! [`CommandPermission`], [`FnPermission`] and [`PermissionList`] cover the
//! common shapes. See [`tool_registry`].

#![deny(missing_docs)]

pub mod approval;
pub mod events;
pub mod runtime;
pub mod tool_registry;

pub use approval::{ApprovalError, ApprovalHandler, DenyAllApproval};
pub use events::{EventSink, NoopEventSink};
pub use runtime::{AgentRuntime, RunOutcome, RunSpec, RunStore, DEFAULT_MAX_STEPS};
pub use tool_registry::{
    CommandPermission, FnPermission, NoPermissionRequired, PathPermission, PermissionList,
    PermissionSpecError, RegisteredTool, ToolCallInfo, ToolPermission, ToolRegistry,
};
