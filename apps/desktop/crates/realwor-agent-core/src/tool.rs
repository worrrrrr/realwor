//! Tool contract.
//!
//! A [`Tool`] is an object-safe, synchronous command the agent can invoke after
//! the model emits a tool call. This crate deliberately defines **no concrete
//! tools**: filesystem, shell, search, editing and network tools belong in a
//! separate crate so that permission checks and the runtime stay in control.
//!
//! Tools receive arguments as JSON (validated against the JSON schema in their
//! [`ToolSpec`]) and a [`ToolContext`]. They must check
//! [`CancellationToken::is_cancelled`](crate::CancellationToken::is_cancelled)
//! at safe points in long-running work. A tool never performs permission
//! prompts or path sandboxing itself; the runtime evaluates
//! [`crate::permission::PermissionPolicy`] *before* calling
//! [`Tool::call`].

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cancel::CancellationToken;

/// Description of a tool as advertised to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Unique tool name, for example `read_file`.
    pub name: String,
    /// Human- and model-readable description of what the tool does.
    pub description: String,
    /// JSON Schema for the tool's arguments. A tool with no parameters should
    /// use an object schema with no properties (see [`ToolSpec::no_parameters`]).
    pub parameters: serde_json::Value,
}

impl ToolSpec {
    /// Create a spec with an explicit JSON schema for its parameters.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: serde_json::Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }

    /// Create a spec for a tool that takes no arguments.
    pub fn no_parameters(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self::new(
            name,
            description,
            serde_json::json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        )
    }
}

/// Execution context passed to every tool call.
///
/// The context is intentionally small. The runtime enforces permissions before
/// calling the tool, so tools do not need to consult the policy. Tools should
/// still treat `workspace_root` as the default base for relative paths.
#[derive(Clone, Debug)]
pub struct ToolContext {
    /// Root directory of the session's workspace. Tools should resolve
    /// relative paths against this directory rather than the process working
    /// directory.
    pub workspace_root: PathBuf,
    /// Cooperative cancellation flag shared with the run. Long-running tools
    /// must poll it and stop promptly.
    pub cancellation: CancellationToken,
}

impl ToolContext {
    /// Create a context with a fresh, not-yet-cancelled token.
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            cancellation: CancellationToken::new(),
        }
    }

    /// Replace the cancellation token, for example with the run's token.
    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = cancellation;
        self
    }

    /// Whether cancellation has been requested for this tool call.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
}

/// Successful (or in-band failed) result of running a tool.
///
/// `is_error == true` means the tool executed and is reporting a failure to the
/// model (for example a non-zero exit code or a missing file), so the model can
/// react and try again. A [`ToolError`] instead means the tool could not
/// produce a result at all; the runtime converts it into an error event or an
/// error tool result for the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// Text returned to the model and stored in a tool-result content block.
    pub content: String,
    /// Whether the tool ran but reported a failure.
    #[serde(default)]
    pub is_error: bool,
}

impl ToolResult {
    /// Create a successful result.
    pub fn success(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    /// Create an in-band error result.
    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }
}

/// Error that prevented a tool from producing a [`ToolResult`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// Arguments did not match the tool's JSON schema or could not be decoded.
    InvalidArguments(String),
    /// A referenced resource (file, tool, provider) was not found.
    NotFound(String),
    /// The runtime's permission policy denied the requested operation.
    PermissionDenied(String),
    /// The call was cancelled before it could finish.
    Cancelled,
    /// The operation is not supported by this tool or environment.
    Unsupported(String),
    /// The operation ran and failed unexpectedly (I/O, process, parse, ...).
    Execution(String),
    /// Any other tool failure.
    Other(String),
}

impl fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArguments(message) => {
                write!(formatter, "invalid tool arguments: {message}")
            }
            Self::NotFound(message) => write!(formatter, "not found: {message}"),
            Self::PermissionDenied(message) => write!(formatter, "permission denied: {message}"),
            Self::Cancelled => formatter.write_str("tool call cancelled"),
            Self::Unsupported(message) => write!(formatter, "unsupported: {message}"),
            Self::Execution(message) => write!(formatter, "tool execution failed: {message}"),
            Self::Other(message) => write!(formatter, "tool error: {message}"),
        }
    }
}

impl std::error::Error for ToolError {}

/// Object-safe contract for an agent tool.
///
/// The trait is synchronous and `Send + Sync` so a runtime can hold tools
/// behind `Arc<dyn Tool>` and call them from a worker thread. Streaming output
/// from a long-running tool is not part of this contract; tools return one
/// result. Implementations must not block forever without polling the
/// cancellation token in their context.
///
/// Object safety: [`spec`](Tool::spec) and [`call`](Tool::call) have no
/// generic parameters and return concrete types, so `Box<dyn Tool>` and
/// `&dyn Tool` are valid.
pub trait Tool: Send + Sync {
    /// Describe the tool (name, description and JSON schema for arguments).
    fn spec(&self) -> ToolSpec;

    /// Execute the tool.
    ///
    /// The runtime must have already checked permissions. Return
    /// [`ToolError::InvalidArguments`] when `arguments` cannot be decoded;
    /// return [`ToolError::Cancelled`] when cancellation stopped the call.
    fn call(
        &self,
        arguments: serde_json::Value,
        context: &ToolContext,
    ) -> Result<ToolResult, ToolError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EchoTool;

    impl Tool for EchoTool {
        fn spec(&self) -> ToolSpec {
            ToolSpec::new(
                "echo",
                "Echo a string back",
                serde_json::json!({
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                    "required": ["text"],
                    "additionalProperties": false
                }),
            )
        }

        fn call(
            &self,
            arguments: serde_json::Value,
            context: &ToolContext,
        ) -> Result<ToolResult, ToolError> {
            if context.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            let text = arguments
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ToolError::InvalidArguments("missing string `text`".into()))?;
            Ok(ToolResult::success(text))
        }
    }

    fn call_through_dyn(
        tool: &dyn Tool,
        arguments: serde_json::Value,
    ) -> Result<ToolResult, ToolError> {
        let context = ToolContext::new("/workspace");
        tool.call(arguments, &context)
    }

    #[test]
    fn tools_are_object_safe_and_callable_without_a_concrete_type() {
        let tools: Vec<Box<dyn Tool>> = vec![Box::new(EchoTool)];
        let spec = tools[0].spec();
        assert_eq!(spec.name, "echo");
        assert_eq!(
            call_through_dyn(tools[0].as_ref(), serde_json::json!({"text": "hi"})).unwrap(),
            ToolResult::success("hi")
        );

        let error = call_through_dyn(tools[0].as_ref(), serde_json::json!({})).unwrap_err();
        assert!(matches!(error, ToolError::InvalidArguments(_)));
    }

    #[test]
    fn tool_spec_serializes_its_json_schema() {
        let spec = ToolSpec::no_parameters("ping", "Ping the runtime");
        assert_eq!(spec.parameters["type"], "object");
        assert_eq!(spec.parameters["additionalProperties"], false);
        assert_eq!(spec.parameters["properties"], serde_json::json!({}));

        let json = serde_json::to_string(&spec).unwrap();
        let decoded: ToolSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, spec);
    }

    #[test]
    fn tool_context_shares_cancellation_and_workspace_root() {
        let token = CancellationToken::new();
        let context = ToolContext::new("/workspace").with_cancellation(token.clone());
        assert_eq!(context.workspace_root, PathBuf::from("/workspace"));
        assert!(!context.is_cancelled());
        token.cancel();
        assert!(context.is_cancelled());
    }

    #[test]
    fn cancelled_tool_returns_cancelled_error() {
        let context = ToolContext::new("/workspace");
        context.cancellation.cancel();
        let error = EchoTool
            .call(serde_json::json!({"text": "hi"}), &context)
            .unwrap_err();
        assert_eq!(error, ToolError::Cancelled);
        assert_eq!(error.to_string(), "tool call cancelled");
    }

    #[test]
    fn tool_results_serialize_and_construct_both_outcomes() {
        let success = ToolResult::success("ok");
        assert!(!success.is_error);
        let error = ToolResult::error("failed");
        assert!(error.is_error);
        for result in [success, error] {
            let json = serde_json::to_string(&result).unwrap();
            let decoded: ToolResult = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, result);
        }
        let default_error: ToolResult = serde_json::from_str(r#"{"content":"x"}"#).unwrap();
        assert!(!default_error.is_error);
    }

    #[test]
    fn tool_errors_display_their_kind_and_message() {
        assert!(ToolError::InvalidArguments("bad".into())
            .to_string()
            .contains("invalid tool arguments: bad"));
        assert!(ToolError::NotFound("file".into())
            .to_string()
            .contains("not found: file"));
        assert!(ToolError::PermissionDenied("no".into())
            .to_string()
            .contains("permission denied: no"));
        assert!(ToolError::Unsupported("no".into())
            .to_string()
            .contains("unsupported: no"));
        assert!(ToolError::Execution("boom".into())
            .to_string()
            .contains("tool execution failed: boom"));
        assert!(ToolError::Other("x".into())
            .to_string()
            .contains("tool error: x"));

        let error: Box<dyn std::error::Error> = Box::new(ToolError::Cancelled);
        assert_eq!(error.to_string(), "tool call cancelled");
    }
}
