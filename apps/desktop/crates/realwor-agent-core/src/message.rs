//! Conversation messages and their content blocks.
//!
//! A message is a role plus an ordered list of content. Assistant turns may
//! contain text and tool calls; tool output is stored as a tool-result block in
//! a `Tool` message. Stored messages are the canonical transcript and are also
//! what a [`crate::provider::ChatRequest`] carries to a provider; providers
//! translate roles and blocks to their wire format and ignore storage metadata
//! such as timestamps and ids.

use serde::{Deserialize, Serialize};

use crate::ids::{MessageId, RunId, SessionId, ToolCallId};
use crate::time::now_unix_millis;
use crate::usage::Usage;

/// Who produced a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Instructions that frame the run (system prompt).
    System,
    /// Input from the user.
    User,
    /// Output from the model (text and/or tool calls).
    Assistant,
    /// Output returned by a tool; normally carries only tool-result blocks.
    Tool,
}

/// One block of message content.
///
/// Serialized as a JSON object tagged by `"type"`: `"text"`, `"tool_call"` or
/// `"tool_result"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    /// Plain text.
    Text {
        /// The text itself.
        text: String,
    },
    /// A request from the model to invoke a tool.
    ToolCall {
        /// Correlation id, echoed by the matching [`Content::ToolResult`].
        id: ToolCallId,
        /// Registered tool name.
        name: String,
        /// Arguments as a JSON value; the tool's JSON schema describes its
        /// expected shape.
        arguments: serde_json::Value,
    },
    /// The result of executing a tool call.
    ToolResult {
        /// Id of the [`Content::ToolCall`] this result answers.
        call_id: ToolCallId,
        /// Text output of the tool. Structured output should be serialized by
        /// the tool into this string.
        content: String,
        /// Whether the tool ran but reported a failure. This is distinct from
        /// a [`crate::ToolError`], which means the tool could not run at all.
        #[serde(default)]
        is_error: bool,
    },
}

impl Content {
    /// Create a [`Content::Text`] block.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// Create a [`Content::ToolCall`] block.
    pub fn tool_call(
        id: ToolCallId,
        name: impl Into<String>,
        arguments: serde_json::Value,
    ) -> Self {
        Self::ToolCall {
            id,
            name: name.into(),
            arguments,
        }
    }

    /// Create a [`Content::ToolResult`] block.
    pub fn tool_result(call_id: ToolCallId, content: impl Into<String>, is_error: bool) -> Self {
        Self::ToolResult {
            call_id,
            content: content.into(),
            is_error,
        }
    }

    /// Borrow the text when this is a text block.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text { text } => Some(text),
            _ => None,
        }
    }

    /// Borrow `(id, name, arguments)` when this is a tool call.
    pub fn as_tool_call(&self) -> Option<(&ToolCallId, &str, &serde_json::Value)> {
        match self {
            Self::ToolCall {
                id,
                name,
                arguments,
            } => Some((id, name, arguments)),
            _ => None,
        }
    }

    /// Borrow `(call_id, content, is_error)` when this is a tool result.
    pub fn as_tool_result(&self) -> Option<(&ToolCallId, &str, bool)> {
        match self {
            Self::ToolResult {
                call_id,
                content,
                is_error,
            } => Some((call_id, content, *is_error)),
            _ => None,
        }
    }
}

/// A stored message in a session transcript.
///
/// `id`, `session_id` and `created_at_ms` are storage metadata. `run_id`
/// associates the message with the run that produced it when applicable.
/// `usage`, when present, is the model usage for an assistant message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// Stable message id.
    pub id: MessageId,
    /// Session this message belongs to.
    pub session_id: SessionId,
    /// Who produced the message.
    pub role: Role,
    /// Ordered content blocks.
    pub content: Vec<Content>,
    /// Run that produced this message, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    /// Creation time in milliseconds since the UNIX epoch.
    #[serde(default)]
    pub created_at_ms: u64,
    /// Model usage for an assistant turn, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl Message {
    /// Create a message with a fresh id and the current timestamp.
    pub fn new(session_id: impl Into<SessionId>, role: Role, content: Vec<Content>) -> Self {
        Self {
            id: MessageId::new(),
            session_id: session_id.into(),
            role,
            content,
            run_id: None,
            created_at_ms: now_unix_millis(),
            usage: None,
        }
    }

    /// Create a user message containing a single text block.
    pub fn user(session_id: impl Into<SessionId>, text: impl Into<String>) -> Self {
        Self::new(session_id, Role::User, vec![Content::text(text)])
    }

    /// Create a system message containing a single text block.
    pub fn system(session_id: impl Into<SessionId>, text: impl Into<String>) -> Self {
        Self::new(session_id, Role::System, vec![Content::text(text)])
    }

    /// Create an assistant message from arbitrary content blocks.
    pub fn assistant(session_id: impl Into<SessionId>, content: Vec<Content>) -> Self {
        Self::new(session_id, Role::Assistant, content)
    }

    /// Create a tool message with one tool-result block.
    pub fn tool_result(
        session_id: impl Into<SessionId>,
        call_id: ToolCallId,
        content: impl Into<String>,
        is_error: bool,
    ) -> Self {
        Self::new(
            session_id,
            Role::Tool,
            vec![Content::tool_result(call_id, content, is_error)],
        )
    }

    /// Associate the message with a run.
    pub fn with_run(mut self, run_id: RunId) -> Self {
        self.run_id = Some(run_id);
        self
    }

    /// Attach model usage to the message.
    pub fn with_usage(mut self, usage: Usage) -> Self {
        self.usage = Some(usage);
        self
    }

    /// Concatenate all text blocks, in order. Non-text blocks are ignored.
    pub fn text_content(&self) -> String {
        let mut text = String::new();
        for block in &self.content {
            if let Content::Text { text: part } = block {
                text.push_str(part);
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionId {
        SessionId::from("sess_test")
    }

    #[test]
    fn message_with_all_content_types_round_trips() {
        let call_id = ToolCallId::from("call_1");
        let message = Message {
            id: MessageId::from("msg_1"),
            session_id: session(),
            role: Role::Assistant,
            content: vec![
                Content::text("thinking"),
                Content::tool_call(
                    call_id.clone(),
                    "read_file",
                    serde_json::json!({"path": "a.txt"}),
                ),
                Content::tool_result(call_id.clone(), "file body", false),
            ],
            run_id: Some(RunId::from("run_1")),
            created_at_ms: 1_700_000_000_000,
            usage: Some(Usage::new(10, 5)),
        };

        let json = serde_json::to_string(&message).unwrap();
        let decoded: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, message);

        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["content"][0]["type"], "text");
        assert_eq!(value["content"][1]["type"], "tool_call");
        assert_eq!(value["content"][2]["type"], "tool_result");
        assert_eq!(value["role"], "assistant");
        assert_eq!(value["id"], "msg_1");
    }

    #[test]
    fn constructors_produce_expected_roles_and_text() {
        let user = Message::user(session(), "hello");
        assert_eq!(user.role, Role::User);
        assert_eq!(user.text_content(), "hello");
        assert_eq!(
            user.content[0],
            Content::Text {
                text: "hello".into()
            }
        );
        assert!(user.run_id.is_none());
        assert!(user.usage.is_none());

        let system = Message::system(session(), "rules");
        assert_eq!(system.role, Role::System);

        let call_id = ToolCallId::from("call_1");
        let tool = Message::tool_result(session(), call_id.clone(), "failed", true);
        assert_eq!(tool.role, Role::Tool);
        assert_eq!(
            tool.content[0],
            Content::ToolResult {
                call_id,
                content: "failed".into(),
                is_error: true
            }
        );

        let assistant = Message::assistant(session(), vec![Content::text("a"), Content::text("b")])
            .with_run(RunId::from("run_1"))
            .with_usage(Usage::new(1, 2));
        assert_eq!(assistant.role, Role::Assistant);
        assert_eq!(assistant.text_content(), "ab");
        assert_eq!(assistant.run_id, Some(RunId::from("run_1")));
        assert_eq!(assistant.usage, Some(Usage::new(1, 2)));
    }

    #[test]
    fn content_accessors_only_match_their_own_variant() {
        let call_id = ToolCallId::from("call_1");
        let text = Content::text("hi");
        assert_eq!(text.as_text(), Some("hi"));
        assert!(text.as_tool_call().is_none());
        assert!(text.as_tool_result().is_none());

        let args = serde_json::json!({"path": "x"});
        let call = Content::tool_call(call_id.clone(), "read", args.clone());
        assert_eq!(call.as_tool_call(), Some((&call_id, "read", &args)));
        assert!(call.as_text().is_none());

        let result = Content::tool_result(call_id.clone(), "ok", false);
        assert_eq!(result.as_tool_result(), Some((&call_id, "ok", false)));
    }

    #[test]
    fn content_serializes_flat_and_can_be_read_back() {
        let json = serde_json::json!({
            "type": "tool_result",
            "call_id": "call_x",
            "content": "done"
        });
        let decoded: Content = serde_json::from_value(json).unwrap();
        assert_eq!(
            decoded,
            Content::ToolResult {
                call_id: ToolCallId::from("call_x"),
                content: "done".into(),
                is_error: false
            }
        );
    }

    #[test]
    fn role_serialization_is_snake_case() {
        assert_eq!(
            serde_json::to_string(&Role::Assistant).unwrap(),
            "\"assistant\""
        );
        assert_eq!(serde_json::to_string(&Role::Tool).unwrap(), "\"tool\"");
        let role: Role = serde_json::from_str("\"system\"").unwrap();
        assert_eq!(role, Role::System);
    }
}
