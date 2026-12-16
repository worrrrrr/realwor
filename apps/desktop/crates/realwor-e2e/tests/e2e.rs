use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use realwor_agent_core::{
    Content, EventStore, FinishReason, Message, PermissionMode, PermissionPolicy, ProviderEvent,
    RunStatus, Session, SessionId, SessionStore, ToolCallId, Usage,
};
use realwor_providers::MockProvider;
use realwor_runtime::{AgentRuntime, NoopEventSink, PathPermission, RunSpec};
use realwor_store::RedbStore;
use realwor_tools::ReadFileTool;

fn temp_workspace(label: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("realwor-e2e-tests")
        .join(format!("{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("ws")).unwrap();
    fs::create_dir_all(base.join("data")).unwrap();
    base
}

#[test]
fn real_provider_tool_runtime_and_redb_round_trip() {
    let base = temp_workspace("round-trip");
    let workspace = base.join("ws");
    fs::write(workspace.join("hello.txt"), "hello from e2e\n").unwrap();
    let store_path = base.join("data").join("e2e.redb");

    let provider = Arc::new(MockProvider::new());
    provider.push_events([
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some(ToolCallId::from("call_read")),
            name: Some("read_file".to_string()),
            arguments_delta: "{\"path\":\"hello.txt\"}".to_string(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::default(),
        },
    ]);
    provider.push_text("Finished reading hello.txt");

    let policy = PermissionPolicy::new(PermissionMode::ReadOnly, &workspace).unwrap();
    let mut runtime = AgentRuntime::new(provider.clone(), policy);
    runtime
        .register_tool(Arc::new(ReadFileTool::new()), PathPermission::read("path"))
        .unwrap();

    let session_id = SessionId::from("sess_e2e");
    let run_id = "run_e2e";
    let mut session = Session::new(Some(workspace.clone()));
    session.id = session_id.clone();
    session.title = Some("e2e session".to_string());

    let mut store = RedbStore::open(&store_path).unwrap();
    store.upsert_session(session).unwrap();

    let spec = RunSpec::new(
        session_id.clone(),
        run_id,
        "mock-model",
        vec![Message::user(session_id.clone(), "Read hello.txt")],
    );
    let outcome = runtime.run_with_store(spec, &mut store, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(provider.call_count(), 2);

    let messages = store.list_messages(&session_id).unwrap();
    assert!(
        !messages.is_empty(),
        "runtime should persist produced messages"
    );
    assert!(
        messages.iter().any(|message| {
            message.content.iter().any(|content| {
                matches!(
                    content,
                    Content::ToolResult { content, is_error, .. }
                        if !is_error && content.contains("hello from e2e")
                )
            })
        }),
        "the real read_file tool result should be persisted: {messages:?}"
    );
    assert_eq!(
        messages.last().unwrap().text_content(),
        "Finished reading hello.txt"
    );
    let runs = store.list_runs(&session_id).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Completed);
    let events = store.list_events(&runs[0].id).unwrap();
    assert!(!events.is_empty(), "run events should be persisted");

    store.close().unwrap();
    let reopened = RedbStore::open(&store_path).unwrap();
    let sessions = reopened.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, session_id);
    let persisted_messages = reopened.list_messages(&session_id).unwrap();
    assert_eq!(persisted_messages.len(), messages.len());
    assert_eq!(
        persisted_messages.last().unwrap().text_content(),
        "Finished reading hello.txt"
    );
    let persisted_runs = reopened.list_runs(&session_id).unwrap();
    assert_eq!(persisted_runs.len(), 1);
    assert_eq!(persisted_runs[0].status, RunStatus::Completed);
    assert_eq!(
        reopened.list_events(&persisted_runs[0].id).unwrap().len(),
        events.len()
    );
}
