//! Integration tests that use only the crate's public API, as later crates
//! (provider, store, runtime, UI) will. They compose the contracts into a
//! small run rather than testing internals.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use realwor_agent_core::{
    AgentEvent, AskReason, ChatRequest, Content, EventStore, FinishReason, InMemoryStore, Message,
    MessageId, ModelInfo, PermissionDecision, PermissionMode, PermissionPolicy, PermissionRequest,
    PermissionRequestId, Provider, ProviderError, ProviderEvent, Run, RunStatus, Session,
    SessionStore, StreamControl, StreamSink, Tool, ToolCallId, ToolContext, ToolError, ToolResult,
    ToolSpec, Usage, UserPermissionChoice,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Self-cleaning temporary directory unique per test.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "realwor-agent-core-public-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        fs::create_dir_all(&path).unwrap();
        let path = fs::canonicalize(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ScriptedProvider;

impl Provider for ScriptedProvider {
    fn id(&self) -> &str {
        "scripted"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo::new("scripted", "scripted-1").with_tools()]
    }

    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancellation: &realwor_agent_core::CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        if request.model != "scripted-1" {
            return Err(ProviderError::ModelNotFound(request.model.clone()));
        }
        let events = [
            ProviderEvent::TextDelta {
                delta: "Running ".into(),
            },
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: Some(ToolCallId::from("call_public")),
                name: Some("echo".into()),
                arguments_delta: "{\"text\":".into(),
            },
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments_delta: "\"hello\"}".into(),
            },
            ProviderEvent::Finished {
                finish_reason: FinishReason::ToolCalls,
                usage: Usage::new(7, 3),
            },
        ];
        for event in events {
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            if sink.on_event(event) == StreamControl::Cancel {
                return Err(ProviderError::Cancelled);
            }
        }
        Ok(())
    }
}

struct EchoTool;

impl Tool for EchoTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "echo",
            "Echo the given text",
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

#[test]
fn provider_and_tool_contracts_work_through_public_trait_objects() {
    let temp = TempDir::new("contracts");
    let session = Session::new(Some(temp.path.clone()));
    let provider: Box<dyn Provider> = Box::new(ScriptedProvider);
    let tool: Box<dyn Tool> = Box::new(EchoTool);

    let request = ChatRequest::new(
        "scripted-1",
        vec![Message::user(session.id.clone(), "say hello")],
    )
    .with_tools(vec![tool.spec()])
    .with_session(session.id.clone());
    let response = provider
        .complete(&request, &realwor_agent_core::CancellationToken::new())
        .unwrap();
    assert_eq!(response.text(), "Running ");
    assert_eq!(response.finish_reason, FinishReason::ToolCalls);
    assert_eq!(response.usage, Usage::new(7, 3));

    let (call_id, name, arguments) = response.content[1].as_tool_call().unwrap();
    assert_eq!(call_id, &ToolCallId::from("call_public"));
    assert_eq!(name, "echo");
    assert_eq!(arguments, &serde_json::json!({"text": "hello"}));

    let context = ToolContext::new(&temp.path);
    let result = tool.call(arguments.clone(), &context).unwrap();
    assert_eq!(result, ToolResult::success("hello"));

    // The response can be persisted as an assistant message and the tool
    // result as a tool message.
    let assistant = Message::assistant(session.id.clone(), response.content.clone());
    let tool_message = Message::tool_result(
        session.id.clone(),
        call_id.clone(),
        result.content.clone(),
        result.is_error,
    );
    assert_eq!(assistant.text_content(), "Running ");
    assert!(matches!(&assistant.content[1], Content::ToolCall { .. }));
    assert!(matches!(
        &tool_message.content[0],
        Content::ToolResult {
            is_error: false,
            ..
        }
    ));

    // Cancelling before the call stops it without producing a response.
    let token = realwor_agent_core::CancellationToken::new();
    token.cancel();
    assert_eq!(
        provider.complete(&request, &token).unwrap_err(),
        ProviderError::Cancelled
    );
}

#[test]
fn permission_events_and_store_compose_into_a_run_transcript() {
    let temp = TempDir::new("run");
    let workspace = temp.path.join("ws");
    let outside = temp.path.join("outside");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(workspace.join("readme.md"), "hello").unwrap();
    let outside_file = outside.join("secret.txt");
    fs::write(&outside_file, "secret").unwrap();

    let session = Session::new(Some(workspace.clone())).with_title("Demo");
    let mut store = InMemoryStore::new();
    store.upsert_session(session.clone()).unwrap();

    let mut run = Run::new(session.id.clone(), Some("scripted-1".into()));
    run.transition_to(RunStatus::Running).unwrap();
    store.upsert_run(run.clone()).unwrap();

    let user_message =
        Message::user(session.id.clone(), "Read the secret file").with_run(run.id.clone());
    store.upsert_message(user_message.clone()).unwrap();

    let mut policy = PermissionPolicy::new(PermissionMode::WorkspaceWrite, &workspace).unwrap();
    let request = PermissionRequest::read_path(&outside_file)
        .with_run_id(run.id.clone())
        .with_tool_call(ToolCallId::from("call_public"), "read_file");
    assert!(matches!(
        policy.evaluate(&request),
        PermissionDecision::Ask {
            reason: AskReason::OutsideWorkspace { .. }
        }
    ));

    let run_id = run.id.clone();
    let session_id = session.id.clone();
    let assistant_id = MessageId::new();
    let call_id = ToolCallId::from("call_public");
    let request_id = PermissionRequestId::new();

    store
        .append_event(AgentEvent::RunStarted {
            run_id: run_id.clone(),
            session_id: session_id.clone(),
            model: run.model.clone(),
        })
        .unwrap();
    for delta in ["Checking ", "the file."] {
        store
            .append_event(AgentEvent::TextDelta {
                run_id: run_id.clone(),
                message_id: assistant_id.clone(),
                delta: delta.into(),
            })
            .unwrap();
    }
    store
        .append_event(AgentEvent::PermissionRequested {
            run_id: run_id.clone(),
            request_id: request_id.clone(),
            request: request.clone(),
        })
        .unwrap();
    let decision = policy.resolve_user_choice(&request, UserPermissionChoice::AllowAlways);
    assert_eq!(decision, PermissionDecision::Allow);
    store
        .append_event(AgentEvent::PermissionResolved {
            run_id: run_id.clone(),
            request_id,
            decision,
            choice: Some(UserPermissionChoice::AllowAlways),
        })
        .unwrap();
    store
        .append_event(AgentEvent::ToolCall {
            run_id: run_id.clone(),
            call_id: call_id.clone(),
            name: "read_file".into(),
            arguments: serde_json::json!({"path": outside_file}),
        })
        .unwrap();
    store
        .append_event(AgentEvent::ToolResult {
            run_id: run_id.clone(),
            call_id,
            content: "secret".into(),
            is_error: false,
        })
        .unwrap();
    run.add_usage(&Usage::new(10, 5));
    run.complete().unwrap();
    store
        .append_event(AgentEvent::RunFinished {
            run_id: run_id.clone(),
            status: run.status,
            usage: run.usage,
            error: None,
        })
        .unwrap();

    let events = store.list_events(&run_id).unwrap();
    assert_eq!(
        events.iter().map(|record| record.seq).collect::<Vec<_>>(),
        (1..=8).collect::<Vec<_>>()
    );
    assert_eq!(
        events
            .iter()
            .map(|record| record.event.kind())
            .collect::<Vec<_>>(),
        vec![
            "run_started",
            "text_delta",
            "text_delta",
            "permission_requested",
            "permission_resolved",
            "tool_call",
            "tool_result",
            "run_finished",
        ]
    );
    assert!(events.last().unwrap().event.is_terminal());
    assert!(events[..7].iter().all(|record| !record.event.is_terminal()));
    assert_eq!(
        store
            .list_events_since(&run_id, 5)
            .unwrap()
            .iter()
            .map(|record| record.seq)
            .collect::<Vec<_>>(),
        vec![6, 7, 8]
    );

    // "Allow always" means the same read is now auto-allowed.
    assert_eq!(policy.evaluate(&request), PermissionDecision::Allow);

    // Finish the transcript and update the run in the store.
    let mut assistant = Message::assistant(
        session_id.clone(),
        vec![Content::text("Checking the file.")],
    )
    .with_run(run_id.clone())
    .with_usage(Usage::new(10, 5));
    assistant.id = assistant_id;
    store.upsert_message(assistant.clone()).unwrap();
    store.upsert_run(run.clone()).unwrap();

    assert_eq!(
        store.list_messages(&session_id).unwrap(),
        vec![user_message, assistant]
    );
    assert_eq!(store.get_session(&session_id).unwrap(), Some(session));
    assert_eq!(store.get_run(&run_id).unwrap(), Some(run));
    assert_eq!(store.list_sessions().unwrap().len(), 1);
    assert_eq!(store.list_runs(&session_id).unwrap().len(), 1);

    // The session store's creation-time ordering is stable for a single entry.
    let listed = store.list_sessions().unwrap();
    assert_eq!(listed[0].id, session_id);
}
