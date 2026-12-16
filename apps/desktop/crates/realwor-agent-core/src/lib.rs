//! # realwor-agent-core
//!
//! Pure-Rust domain model and contracts for the Realwor desktop coding agent.
//!
//! This crate contains **no network or tool I/O**: it has no HTTP client, no
//! filesystem or shell tools, no database and no UI. It defines the data
//! types and object-safe contracts that the provider, tool, storage, runtime
//! and UI crates build on. The only filesystem access is the path resolution
//! used by the permission policy to compare paths safely.
//!
//! ## Modules at a glance
//!
//! * [`ids`] — typed, stable identifiers (`SessionId`, `RunId`, `MessageId`,
//!   `ToolCallId`, `PermissionRequestId`).
//! * [`message`] — [`Message`], [`Role`] and [`Content`] (text, tool call,
//!   tool result); [`usage::Usage`] token accounting.
//! * [`session`] — [`Session`], [`Run`] and the [`RunStatus`] lifecycle.
//! * [`provider`] — the [`Provider`] contract, [`ChatRequest`]/[`ChatResponse`],
//!   [`ModelInfo`], and streaming [`ProviderEvent`]s. Synchronous by design; see
//!   the module docs for the rationale and the cancellation rules.
//! * [`tool`] — the [`Tool`] contract, [`ToolSpec`] (JSON schema parameters),
//!   [`ToolContext`] and [`ToolResult`]/[`ToolError`].
//! * [`permission`] — [`PermissionMode`], [`PermissionRequest`],
//!   [`PermissionDecision`], [`PermissionPolicy`] (workspace path
//!   canonicalization, capability ceilings, deny-wins rules, allow-always
//!   grants).
//! * [`event`] — [`AgentEvent`] and [`EventRecord`] for streaming output.
//! * [`store`] — object-safe [`SessionStore`]/[`EventStore`] traits and an
//!   [`InMemoryStore`].
//! * [`error`] — [`AgentError`] plus the focused module errors.
//!
//! ## Design choices
//!
//! * **Pure Rust, minimal dependencies.** Only `serde` and `serde_json` are
//!   used. Time is milliseconds since the UNIX epoch as `u64`; ids are prefixed
//!   opaque strings; no async runtime, UUID or logging dependency is required.
//! * **Synchronous, cancellation-friendly contracts.** [`Provider`] and
//!   [`Tool`] are object-safe blocking traits. Cancellation is cooperative via
//!   [`CancellationToken`], and provider streams also let the sink return
//!   [`StreamControl::Cancel`]. The runtime is expected to run calls on worker
//!   threads; no executor is prescribed here.
//! * **Deny-wins permissions.** [`PermissionPolicy::evaluate`] resolves paths
//!   against the canonical workspace root, applies deny rules first, then the
//!   mode ceiling, then allow rules and finally the mode's auto-allow/ask
//!   behaviour. Remembered "allow always" grants cannot lift a mode ceiling or
//!   override a deny rule. See [`permission`].
//! * **Storage is a trait, not a dependency.** Implementations can be swapped
//!   for SQLite or files later; the in-memory store is for tests and previews.
//!
//! ## Example
//!
//! ```
//! use realwor_agent_core::{Content, Message, Role, Session};
//!
//! let session = Session::new(None);
//! let message = Message::user(session.id.clone(), "Hello");
//! assert_eq!(message.role, Role::User);
//! assert!(matches!(&message.content[0], Content::Text { text } if text == "Hello"));
//! let json = serde_json::to_string(&message).unwrap();
//! let decoded: Message = serde_json::from_str(&json).unwrap();
//! assert_eq!(decoded, message);
//! ```

pub mod cancel;
pub mod error;
pub mod event;
pub mod ids;
pub mod message;
pub mod permission;
pub mod provider;
pub mod session;
pub mod store;
pub mod time;
pub mod tool;
pub mod usage;

pub use cancel::CancellationToken;
pub use error::AgentError;
pub use event::{AgentEvent, EventRecord};
pub use ids::{MessageId, PermissionRequestId, RunId, SessionId, ToolCallId};
pub use message::{Content, Message, Role};
pub use permission::{
    AskReason, Capability, DenialReason, PermissionDecision, PermissionError, PermissionMode,
    PermissionPolicy, PermissionRequest, PermissionRule, PermissionTarget, RuleEffect, RuleScope,
    UserPermissionChoice,
};
pub use provider::{
    ChatRequest, ChatResponse, FinishReason, ModelInfo, Provider, ProviderError, ProviderEvent,
    StreamControl, StreamSink,
};
pub use session::{Run, RunStatus, RunStatusError, Session};
pub use store::{EventStore, InMemoryStore, SessionStore};
pub use time::now_unix_millis;
pub use tool::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
pub use usage::Usage;
