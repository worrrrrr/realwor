//! Top-level error type for runtime, storage and UI boundaries.
//!
//! The contract modules define their own focused error types
//! ([`ProviderError`], [`ToolError`], [`PermissionError`] and
//! [`RunStatusError`]). [`AgentError`] wraps them for
//! APIs that sit above several subsystems (stores, runtime orchestration, UI
//! commands) so callers have one error type with `std::error::Error::source`
//! chains preserved. Events and stored data never carry `AgentError`; they use
//! strings or serializable decision types instead, keeping the persisted
//! format independent of error implementation details.

use std::fmt;
use std::io;

use crate::permission::PermissionError;
use crate::provider::ProviderError;
use crate::session::RunStatusError;
use crate::tool::ToolError;

/// Error returned by high-level agent APIs.
#[derive(Debug)]
pub enum AgentError {
    /// An I/O operation failed, with a context string describing the action.
    Io {
        /// What was being attempted (for example "saving session").
        context: String,
        /// The underlying I/O error.
        source: io::Error,
    },
    /// JSON serialization or deserialization failed.
    Serialization(serde_json::Error),
    /// A provider call failed.
    Provider(ProviderError),
    /// A tool call failed.
    Tool(ToolError),
    /// A permission operation failed.
    Permission(PermissionError),
    /// A run status transition was invalid.
    RunState(RunStatusError),
    /// A requested entity does not exist.
    NotFound {
        /// Entity kind (for example "session").
        kind: &'static str,
        /// Identifier that was looked up.
        id: String,
    },
    /// A caller supplied invalid input or an invalid state was encountered.
    InvalidInput(String),
    /// The operation was cancelled.
    Cancelled,
}

impl AgentError {
    /// Build an I/O error with a context message.
    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    /// Build a not-found error.
    pub fn not_found(kind: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            kind,
            id: id.into(),
        }
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { context, source } => {
                write!(formatter, "I/O error while {context}: {source}")
            }
            Self::Serialization(error) => write!(formatter, "serialization error: {error}"),
            Self::Provider(error) => write!(formatter, "provider error: {error}"),
            Self::Tool(error) => write!(formatter, "tool error: {error}"),
            Self::Permission(error) => write!(formatter, "permission error: {error}"),
            Self::RunState(error) => write!(formatter, "run state error: {error}"),
            Self::NotFound { kind, id } => write!(formatter, "{kind} not found: {id}"),
            Self::InvalidInput(message) => write!(formatter, "invalid input: {message}"),
            Self::Cancelled => formatter.write_str("operation cancelled"),
        }
    }
}

impl std::error::Error for AgentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Serialization(error) => Some(error),
            Self::Provider(error) => Some(error),
            Self::Tool(error) => Some(error),
            Self::Permission(error) => Some(error),
            Self::RunState(error) => Some(error),
            Self::NotFound { .. } | Self::InvalidInput(_) | Self::Cancelled => None,
        }
    }
}

impl From<io::Error> for AgentError {
    fn from(source: io::Error) -> Self {
        Self::Io {
            context: "performing I/O".into(),
            source,
        }
    }
}

impl From<serde_json::Error> for AgentError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(error)
    }
}

impl From<ProviderError> for AgentError {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

impl From<ToolError> for AgentError {
    fn from(error: ToolError) -> Self {
        Self::Tool(error)
    }
}

impl From<PermissionError> for AgentError {
    fn from(error: PermissionError) -> Self {
        Self::Permission(error)
    }
}

impl From<RunStatusError> for AgentError {
    fn from(error: RunStatusError) -> Self {
        Self::RunState(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permission::PermissionMode;
    use crate::session::RunStatus;

    #[test]
    fn display_and_source_chains_are_useful() {
        let io_error = AgentError::io(
            "reading file",
            io::Error::new(io::ErrorKind::NotFound, "gone"),
        );
        assert!(io_error.to_string().contains("reading file"));
        assert!(io_error.to_string().contains("gone"));
        assert!(std::error::Error::source(&io_error).is_some());

        let provider: AgentError = ProviderError::Transport("reset".into()).into();
        assert!(provider.to_string().contains("transport error: reset"));
        assert!(std::error::Error::source(&provider).is_some());

        let tool: AgentError = ToolError::Cancelled.into();
        assert_eq!(tool.to_string(), "tool error: tool call cancelled");
        assert!(std::error::Error::source(&tool).is_some());

        let permission: AgentError = PermissionError::ModeCeiling {
            mode: PermissionMode::ReadOnly,
            capability: crate::Capability::Write,
        }
        .into();
        assert!(permission.to_string().contains("read_only"));
        assert!(std::error::Error::source(&permission).is_some());

        let run_state: AgentError = RunStatusError {
            from: RunStatus::Queued,
            to: RunStatus::Completed,
        }
        .into();
        assert!(run_state.to_string().contains("queued -> completed"));
        assert!(std::error::Error::source(&run_state).is_some());

        let not_found = AgentError::not_found("session", "sess_x");
        assert_eq!(not_found.to_string(), "session not found: sess_x");
        assert!(std::error::Error::source(&not_found).is_none());

        let invalid = AgentError::InvalidInput("bad".into());
        assert_eq!(invalid.to_string(), "invalid input: bad");
        assert_eq!(AgentError::Cancelled.to_string(), "operation cancelled");

        let serialization: AgentError = serde_json::from_str::<i32>("nope").unwrap_err().into();
        assert!(serialization.to_string().contains("serialization error"));
    }

    #[test]
    fn errors_can_be_used_as_boxed_std_errors() {
        let error: Box<dyn std::error::Error + Send + Sync> =
            Box::new(AgentError::not_found("run", "run_1"));
        assert!(error.to_string().contains("run_1"));
    }
}
