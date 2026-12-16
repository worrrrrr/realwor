//! Integration tests for the runtime loop using only the public API and
//! in-memory fakes for the provider, tools, approval handler and store.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use realwor_agent_core::{
    AgentError, AgentEvent, CancellationToken, Capability, ChatRequest, Content, DenialReason,
    EventRecord, EventStore, FinishReason, InMemoryStore, Message, MessageId, ModelInfo,
    PermissionDecision, PermissionMode, PermissionPolicy, PermissionRequest, PermissionRule,
    PermissionTarget, Provider, ProviderError, ProviderEvent, Role, RuleScope, Run, RunId,
    RunStatus, Session, SessionId, SessionStore, StreamControl, StreamSink, Tool, ToolCallId,
    ToolContext, ToolError, ToolResult, ToolSpec, Usage, UserPermissionChoice,
};
use realwor_runtime::{
    AgentRuntime, ApprovalError, ApprovalHandler, CommandPermission, FnPermission, NoopEventSink,
    PathPermission, PermissionSpecError, RunSpec, RunStore, ToolCallInfo, ToolRegistry,
};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Canonicalize and strip the Windows `\\?\` prefix, matching what
/// `PermissionPolicy` stores for its workspace root.
fn clean_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest.to_owned());
        }
    }
    path
}

/// Self-cleaning temporary workspace with one inside and one outside file.
struct TestWorkspace {
    root: PathBuf,
    workspace: PathBuf,
    outside_file: PathBuf,
}

impl TestWorkspace {
    fn new(label: &str) -> Self {
        let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let raw = std::env::temp_dir().join(format!(
            "realwor-runtime-test-{}-{}-{}",
            std::process::id(),
            label,
            unique
        ));
        let workspace = raw.join("ws");
        let outside = raw.join("outside");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(workspace.join("inside.txt"), "inside").unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        let root = clean_path(fs::canonicalize(&raw).unwrap());
        let workspace = root.join("ws");
        let outside_file = root.join("outside").join("secret.txt");
        Self {
            root,
            workspace,
            outside_file,
        }
    }

    fn policy(&self, mode: PermissionMode) -> PermissionPolicy {
        PermissionPolicy::new(mode, &self.workspace).unwrap()
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Provider that replays scripted event lists, one per model call.
struct FakeProvider {
    scripts: Mutex<VecDeque<Vec<ProviderEvent>>>,
    requests: Mutex<Vec<ChatRequest>>,
    calls: AtomicUsize,
}

impl FakeProvider {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        })
    }

    fn push(&self, events: Vec<ProviderEvent>) {
        self.scripts.lock().unwrap().push_back(events);
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Provider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo::new("fake", "fake-model").with_tools()]
    }

    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(request.clone());
        let script = self
            .scripts
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| ProviderError::Other("no scripted response".into()))?;
        for event in script {
            if cancellation.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            if sink.on_event(event) == StreamControl::Cancel {
                return Err(ProviderError::Cancelled);
            }
        }
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        Ok(())
    }
}

/// Provider that emits one text delta, cancels the shared token and returns
/// `ProviderError::Cancelled` (as a provider honoring the contract would).
struct CancelDuringStreamProvider {
    token: CancellationToken,
    calls: AtomicUsize,
}

impl Provider for CancelDuringStreamProvider {
    fn id(&self) -> &str {
        "cancel-stream"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo::new("cancel-stream", "fake-model")]
    }

    fn stream_chat(
        &self,
        _request: &ChatRequest,
        cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        if sink.on_event(ProviderEvent::TextDelta {
            delta: "partial".into(),
        }) == StreamControl::Cancel
        {
            return Err(ProviderError::Cancelled);
        }
        self.token.cancel();
        Err(ProviderError::Cancelled)
    }
}

/// Provider that emits partial text and then fails with a transport error.
struct DisconnectedProvider;

impl Provider for DisconnectedProvider {
    fn id(&self) -> &str {
        "disconnected"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo::new("disconnected", "fake-model")]
    }

    fn stream_chat(
        &self,
        _request: &ChatRequest,
        _cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        sink.on_event(ProviderEvent::TextDelta {
            delta: "half ".into(),
        });
        Err(ProviderError::Transport("connection reset".into()))
    }
}

/// Provider that returns `Ok(())` without ever emitting `Finished`.
struct UnfinishedProvider;

impl Provider for UnfinishedProvider {
    fn id(&self) -> &str {
        "unfinished"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![ModelInfo::new("unfinished", "fake-model")]
    }

    fn stream_chat(
        &self,
        _request: &ChatRequest,
        _cancellation: &CancellationToken,
        sink: &mut dyn StreamSink,
    ) -> Result<(), ProviderError> {
        sink.on_event(ProviderEvent::TextDelta {
            delta: "no finish".into(),
        });
        Ok(())
    }
}

/// Tool that records invocations and contexts, optionally cancels a token while
/// running, and otherwise echoes `text` or returns `ok`.
struct TestTool {
    name: &'static str,
    invocations: AtomicUsize,
    received: Mutex<Vec<serde_json::Value>>,
    contexts: Mutex<Vec<(PathBuf, bool)>>,
    cancel_on_call: Option<CancellationToken>,
    fail: bool,
}

impl TestTool {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            invocations: AtomicUsize::new(0),
            received: Mutex::new(Vec::new()),
            contexts: Mutex::new(Vec::new()),
            cancel_on_call: None,
            fail: false,
        }
    }

    fn cancel_on_call(mut self, token: CancellationToken) -> Self {
        self.cancel_on_call = Some(token);
        self
    }

    fn fail(mut self) -> Self {
        self.fail = true;
        self
    }

    fn invocations(&self) -> usize {
        self.invocations.load(Ordering::SeqCst)
    }

    fn received(&self) -> Vec<serde_json::Value> {
        self.received.lock().unwrap().clone()
    }

    fn contexts(&self) -> Vec<(PathBuf, bool)> {
        self.contexts.lock().unwrap().clone()
    }
}

impl Tool for TestTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            self.name,
            format!("Test tool `{}`", self.name),
            serde_json::json!({"type": "object"}),
        )
    }

    fn call(
        &self,
        arguments: serde_json::Value,
        context: &ToolContext,
    ) -> Result<ToolResult, ToolError> {
        self.invocations.fetch_add(1, Ordering::SeqCst);
        self.contexts
            .lock()
            .unwrap()
            .push((context.workspace_root.clone(), context.is_cancelled()));
        self.received.lock().unwrap().push(arguments.clone());
        if let Some(token) = &self.cancel_on_call {
            token.cancel();
        }
        if self.fail {
            return Err(ToolError::Execution("boom".into()));
        }
        let content = arguments
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("ok")
            .to_owned();
        Ok(ToolResult::success(content))
    }
}

/// Approval handler that answers from a script and records every request.
/// An unexpected request fails closed with an error.
struct RecordingApproval {
    answers: Mutex<VecDeque<Result<UserPermissionChoice, ApprovalError>>>,
    requests: Mutex<Vec<PermissionRequest>>,
}

impl RecordingApproval {
    fn new(answers: Vec<Result<UserPermissionChoice, ApprovalError>>) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.into()),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn requests(&self) -> Vec<PermissionRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl ApprovalHandler for RecordingApproval {
    fn approve(&self, request: &PermissionRequest) -> Result<UserPermissionChoice, ApprovalError> {
        self.requests.lock().unwrap().push(request.clone());
        match self.answers.lock().unwrap().pop_front() {
            Some(answer) => answer,
            None => Err(ApprovalError::Unavailable("no scripted answer".into())),
        }
    }
}

/// Store wrapper that records every run status written to the session store.
struct RecordingStore {
    inner: InMemoryStore,
    run_statuses: Vec<RunStatus>,
}

impl RecordingStore {
    fn new() -> Self {
        Self {
            inner: InMemoryStore::new(),
            run_statuses: Vec::new(),
        }
    }

    fn run_statuses(&self) -> &[RunStatus] {
        &self.run_statuses
    }
}

impl SessionStore for RecordingStore {
    fn upsert_session(&mut self, session: Session) -> Result<(), AgentError> {
        self.inner.upsert_session(session)
    }

    fn get_session(&self, id: &SessionId) -> Result<Option<Session>, AgentError> {
        self.inner.get_session(id)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, AgentError> {
        self.inner.list_sessions()
    }

    fn delete_session(&mut self, id: &SessionId) -> Result<bool, AgentError> {
        self.inner.delete_session(id)
    }

    fn upsert_run(&mut self, run: Run) -> Result<(), AgentError> {
        self.run_statuses.push(run.status);
        self.inner.upsert_run(run)
    }

    fn get_run(&self, id: &RunId) -> Result<Option<Run>, AgentError> {
        self.inner.get_run(id)
    }

    fn list_runs(&self, session_id: &SessionId) -> Result<Vec<Run>, AgentError> {
        self.inner.list_runs(session_id)
    }

    fn upsert_message(&mut self, message: Message) -> Result<(), AgentError> {
        self.inner.upsert_message(message)
    }

    fn get_message(&self, id: &MessageId) -> Result<Option<Message>, AgentError> {
        self.inner.get_message(id)
    }

    fn list_messages(&self, session_id: &SessionId) -> Result<Vec<Message>, AgentError> {
        self.inner.list_messages(session_id)
    }
}

impl EventStore for RecordingStore {
    fn append_event(&mut self, event: AgentEvent) -> Result<EventRecord, AgentError> {
        self.inner.append_event(event)
    }

    fn list_events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, AgentError> {
        self.inner.list_events(run_id)
    }

    fn list_events_since(
        &self,
        run_id: &RunId,
        after_seq: u64,
    ) -> Result<Vec<EventRecord>, AgentError> {
        self.inner.list_events_since(run_id, after_seq)
    }
}

// ---------------------------------------------------------------------------
// Event/script helpers
// ---------------------------------------------------------------------------

/// One tool call to place in a scripted provider response.
struct ScriptCall {
    id: Option<&'static str>,
    name: &'static str,
    arguments: serde_json::Value,
}

fn call(id: Option<&'static str>, name: &'static str, arguments: serde_json::Value) -> ScriptCall {
    ScriptCall {
        id,
        name,
        arguments,
    }
}

/// Build one scripted response. Text chunks are emitted first, then each tool
/// call in two argument deltas (to exercise delta accumulation), then Finished.
fn script(
    text_chunks: &[&str],
    calls: &[ScriptCall],
    finish: FinishReason,
    usage: (u64, u64),
) -> Vec<ProviderEvent> {
    let mut events = Vec::new();
    for chunk in text_chunks {
        events.push(ProviderEvent::TextDelta {
            delta: (*chunk).to_owned(),
        });
    }
    for (index, call) in calls.iter().enumerate() {
        let json = call.arguments.to_string();
        let mut split = json.len() / 2;
        while !json.is_char_boundary(split) {
            split += 1;
        }
        let (first, second) = json.split_at(split);
        events.push(ProviderEvent::ToolCallDelta {
            index: index as u32,
            id: call.id.map(ToolCallId::from),
            name: Some(call.name.to_owned()),
            arguments_delta: first.to_owned(),
        });
        events.push(ProviderEvent::ToolCallDelta {
            index: index as u32,
            id: None,
            name: None,
            arguments_delta: second.to_owned(),
        });
    }
    events.push(ProviderEvent::Finished {
        finish_reason: finish,
        usage: Usage::new(usage.0, usage.1),
    });
    events
}

fn text_script(text_chunks: &[&str], usage: (u64, u64)) -> Vec<ProviderEvent> {
    script(text_chunks, &[], FinishReason::Stop, usage)
}

fn tool_script(calls: &[ScriptCall], usage: (u64, u64)) -> Vec<ProviderEvent> {
    script(&[], calls, FinishReason::ToolCalls, usage)
}

fn kinds(events: &[AgentEvent]) -> Vec<&'static str> {
    events.iter().map(AgentEvent::kind).collect()
}

fn permission_resolutions(
    events: &[AgentEvent],
) -> Vec<(PermissionDecision, Option<UserPermissionChoice>)> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::PermissionResolved {
                decision, choice, ..
            } => Some((decision.clone(), *choice)),
            _ => None,
        })
        .collect()
}

fn permission_requests_in(events: &[AgentEvent]) -> Vec<PermissionRequest> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::PermissionRequested { request, .. } => Some(request.clone()),
            _ => None,
        })
        .collect()
}

fn tool_results_in(events: &[AgentEvent]) -> Vec<(ToolCallId, String, bool)> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolResult {
                call_id,
                content,
                is_error,
                ..
            } => Some((call_id.clone(), content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Basic loop
// ---------------------------------------------------------------------------

#[test]
fn text_turn_streams_text_and_completes() {
    let workspace = TestWorkspace::new("text");
    let provider = FakeProvider::new();
    provider.push(text_script(&["Hel", "lo ", "world"], (10, 5)));
    let runtime = AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    let user = Message::user("sess_text", "Say hello");
    let spec = RunSpec::new("sess_text", "run_text", "fake-model", vec![user.clone()]);

    let mut live: Vec<AgentEvent> = Vec::new();
    let mut sink = |event: &AgentEvent| live.push(event.clone());
    let outcome = runtime.run(spec, &mut sink);

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.steps, 1);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(outcome.usage, Usage::new(10, 5));
    assert_eq!(outcome.finish_reason, Some(FinishReason::Stop));
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "text_delta",
            "text_delta",
            "text_delta",
            "run_finished"
        ]
    );
    // The callback saw exactly the events the outcome recorded.
    assert_eq!(live, outcome.events);

    // Deterministic assistant message id derived from the run id.
    assert_eq!(outcome.produced_messages.len(), 1);
    let assistant = &outcome.produced_messages[0];
    assert_eq!(assistant.role, Role::Assistant);
    assert_eq!(assistant.id, MessageId::from("msg_run_text_m1"));
    assert_eq!(assistant.text_content(), "Hello world");
    assert_eq!(assistant.usage, Some(Usage::new(10, 5)));
    assert_eq!(assistant.run_id, Some(RunId::from("run_text")));
    assert_eq!(assistant.session_id, SessionId::from("sess_text"));

    assert_eq!(outcome.messages.len(), 2);
    assert_eq!(outcome.messages[0], user);
    assert_eq!(outcome.messages[1], *assistant);

    // Every text delta is addressed to the assistant message.
    for event in &outcome.events {
        if let AgentEvent::TextDelta { message_id, .. } = event {
            assert_eq!(message_id, &assistant.id);
        }
    }

    match outcome.events.last() {
        Some(AgentEvent::RunFinished {
            status,
            usage,
            error,
            ..
        }) => {
            assert_eq!(*status, RunStatus::Completed);
            assert_eq!(*usage, Usage::new(10, 5));
            assert!(error.is_none());
        }
        other => panic!("expected RunFinished last, got {other:?}"),
    }
    assert_eq!(outcome.run.status, RunStatus::Completed);
    assert!(outcome.run.started_at_ms.is_some());
    assert!(outcome.run.finished_at_ms.is_some());

    assert_eq!(provider.call_count(), 1);
    let requests = provider.requests();
    assert_eq!(requests[0].model, "fake-model");
    assert_eq!(requests[0].messages, vec![user]);
    assert!(requests[0].tools.is_empty());
    assert_eq!(requests[0].session_id, Some(SessionId::from("sess_text")));
    assert_eq!(requests[0].run_id, Some(RunId::from("run_text")));
}

#[test]
fn tool_call_round_trip_feeds_result_back_to_model() {
    let workspace = TestWorkspace::new("tool");
    let provider = FakeProvider::new();
    provider.push(script(
        &["Let me "],
        &[call(
            Some("call_echo"),
            "echo",
            serde_json::json!({"text": "hi"}),
        )],
        FinishReason::ToolCalls,
        (20, 5),
    ));
    provider.push(text_script(&["Done."], (30, 7)));
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let spec = RunSpec::new(
        "sess_tool",
        "run_tool",
        "fake-model",
        vec![Message::user("sess_tool", "echo hi")],
    );
    let outcome = runtime.run(spec, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.steps, 2);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(outcome.usage, Usage::new(50, 12));
    assert_eq!(outcome.finish_reason, Some(FinishReason::Stop));
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "text_delta",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    // The tool was registered without permissions, so its call receives only
    // the baseline auto-allow policy decision (no user prompt).
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(PermissionDecision::Allow, None)]
    );

    // Tool saw the parsed, split-accumulated arguments and the run context.
    assert_eq!(echo.invocations(), 1);
    assert_eq!(echo.received(), vec![serde_json::json!({"text": "hi"})]);
    let contexts = echo.contexts();
    assert_eq!(contexts.len(), 1);
    assert_eq!(contexts[0].0, workspace.workspace);
    assert!(!contexts[0].1, "tool context token should not be cancelled");

    // Transcript: user, assistant(tool call), tool result, assistant.
    assert_eq!(outcome.messages.len(), 4);
    assert_eq!(outcome.produced_messages.len(), 3);

    let assistant_with_call = &outcome.produced_messages[0];
    assert_eq!(assistant_with_call.role, Role::Assistant);
    assert_eq!(assistant_with_call.id, MessageId::from("msg_run_tool_m1"));
    assert_eq!(
        assistant_with_call.content,
        vec![
            Content::text("Let me "),
            Content::tool_call(
                ToolCallId::from("call_echo"),
                "echo",
                serde_json::json!({"text": "hi"})
            ),
        ]
    );
    assert_eq!(assistant_with_call.usage, Some(Usage::new(20, 5)));

    let tool_message = &outcome.produced_messages[1];
    assert_eq!(tool_message.role, Role::Tool);
    assert_eq!(tool_message.id, MessageId::from("msg_run_tool_m2"));
    assert_eq!(
        tool_message.content,
        vec![Content::tool_result(
            ToolCallId::from("call_echo"),
            "hi",
            false
        )]
    );
    assert_eq!(tool_message.usage, None);

    let final_assistant = &outcome.produced_messages[2];
    assert_eq!(final_assistant.id, MessageId::from("msg_run_tool_m3"));
    assert_eq!(final_assistant.text_content(), "Done.");
    assert_eq!(final_assistant.usage, Some(Usage::new(30, 7)));

    // Events carry the call and its result with the same id.
    let tool_call_event = outcome
        .events
        .iter()
        .find(|event| matches!(event, AgentEvent::ToolCall { .. }))
        .unwrap();
    match tool_call_event {
        AgentEvent::ToolCall {
            call_id,
            name,
            arguments,
            ..
        } => {
            assert_eq!(call_id, &ToolCallId::from("call_echo"));
            assert_eq!(name, "echo");
            assert_eq!(arguments, &serde_json::json!({"text": "hi"}));
        }
        _ => unreachable!(),
    }
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(ToolCallId::from("call_echo"), "hi".to_owned(), false)]
    );

    // The second model call carries the tool call and its result, plus schemas.
    assert_eq!(provider.call_count(), 2);
    let requests = provider.requests();
    assert_eq!(requests[0].tools, vec![echo.spec()]);
    assert_eq!(requests[1].tools, vec![echo.spec()]);
    assert_eq!(requests[1].messages, outcome.messages[..3].to_vec());
    assert_eq!(requests[1].model, "fake-model");
    assert_eq!(requests[1].run_id, Some(RunId::from("run_tool")));
}

#[test]
fn multiple_tool_calls_run_in_index_order() {
    let workspace = TestWorkspace::new("multi");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[
            call(Some("call_a"), "echo", serde_json::json!({"text": "a"})),
            call(Some("call_b"), "echo", serde_json::json!({"text": "b"})),
        ],
        (5, 5),
    ));
    provider.push(text_script(&["both"], (6, 6)));
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let outcome = runtime.run(
        RunSpec::new(
            "sess_multi",
            "run_multi",
            "fake-model",
            vec![Message::user("sess_multi", "two echos")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.steps, 2);
    assert_eq!(outcome.tool_calls_executed, 2);
    assert_eq!(outcome.usage, Usage::new(11, 11));
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    assert_eq!(
        echo.received(),
        vec![
            serde_json::json!({"text": "a"}),
            serde_json::json!({"text": "b"})
        ]
    );
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![
            (ToolCallId::from("call_a"), "a".to_owned(), false),
            (ToolCallId::from("call_b"), "b".to_owned(), false),
        ]
    );
    // assistant message contains both calls in index order, then two tool
    // result messages, then the final assistant message.
    assert_eq!(outcome.produced_messages.len(), 4);
    match &outcome.produced_messages[0].content[..] {
        [Content::ToolCall { id: first, .. }, Content::ToolCall { id: second, .. }] => {
            assert_eq!(first, &ToolCallId::from("call_a"));
            assert_eq!(second, &ToolCallId::from("call_b"));
        }
        other => panic!("unexpected assistant content: {other:?}"),
    }
}

#[test]
fn tool_call_without_provider_id_gets_a_deterministic_runtime_id() {
    let workspace = TestWorkspace::new("genid");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(None, "echo", serde_json::json!({"text": "x"}))],
        (1, 1),
    ));
    provider.push(text_script(&["done"], (1, 1)));
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let outcome = runtime.run(
        RunSpec::new(
            "sess_gen",
            "run_gen",
            "fake-model",
            vec![Message::user("sess_gen", "go")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    let expected_id = ToolCallId::from("call_run_gen_s1_i0");
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(expected_id.clone(), "x".to_owned(), false)]
    );
    match &outcome.produced_messages[0].content[..] {
        [Content::ToolCall { id, .. }] => assert_eq!(id, &expected_id),
        other => panic!("unexpected assistant content: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Permissions and approvals
// ---------------------------------------------------------------------------

#[test]
fn policy_allow_runs_tool_without_asking() {
    let workspace = TestWorkspace::new("allow");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_w"),
            "writer",
            serde_json::json!({"path": "out.txt"}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["written"], (3, 1)));
    let writer = Arc::new(TestTool::new("writer"));
    let approval = RecordingApproval::new(vec![]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(writer.clone(), PathPermission::write("path"))
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_allow",
            "run_allow",
            "fake-model",
            vec![Message::user("sess_allow", "write a file")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(writer.invocations(), 1);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(PermissionDecision::Allow, None)]
    );
    assert!(permission_requests_in(&outcome.events).is_empty());
    assert!(approval.requests().is_empty());
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(ToolCallId::from("call_w"), "ok".to_owned(), false)]
    );
}

#[test]
fn ask_allow_runs_tool_after_user_approval() {
    let workspace = TestWorkspace::new("ask");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_run"),
            "run",
            serde_json::json!({"program": "echo", "args": ["hi"]}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["done"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::AllowOnce)]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_ask",
            "run_ask",
            "fake-model",
            vec![Message::user("sess_ask", "run echo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(tool.invocations(), 1);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_requested",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );

    let requested = permission_requests_in(&outcome.events);
    assert_eq!(requested.len(), 1);
    let request = &requested[0];
    assert_eq!(request.capability, Capability::Execute);
    assert_eq!(
        request.target,
        PermissionTarget::command("echo", ["hi"], &workspace.workspace)
    );
    assert_eq!(request.run_id, Some(RunId::from("run_ask")));
    assert_eq!(request.tool_call_id, Some(ToolCallId::from("call_run")));
    assert_eq!(request.tool_name.as_deref(), Some("run"));
    // The handler received exactly the correlated request.
    assert_eq!(approval.requests(), requested);
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(
            PermissionDecision::Allow,
            Some(UserPermissionChoice::AllowOnce)
        )]
    );

    let contexts = tool.contexts();
    assert_eq!(contexts[0].0, workspace.workspace);
    assert!(!contexts[0].1);
}

#[test]
fn allow_always_is_remembered_for_later_calls() {
    let workspace = TestWorkspace::new("always");
    let provider = FakeProvider::new();
    let args = serde_json::json!({"program": "echo", "args": ["hi"]});
    provider.push(tool_script(
        &[call(Some("call_1"), "run", args.clone())],
        (5, 2),
    ));
    provider.push(tool_script(&[call(Some("call_2"), "run", args)], (5, 2)));
    provider.push(text_script(&["done"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::AllowAlways)]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_always",
            "run_always",
            "fake-model",
            vec![Message::user("sess_always", "run twice")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.steps, 3);
    assert_eq!(outcome.tool_calls_executed, 2);
    assert_eq!(tool.invocations(), 2);
    // The second identical request was auto-allowed by the remembered rule.
    assert_eq!(approval.requests().len(), 1);
    assert_eq!(permission_requests_in(&outcome.events).len(), 1);
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![
            (
                PermissionDecision::Allow,
                Some(UserPermissionChoice::AllowAlways)
            ),
            (PermissionDecision::Allow, None),
        ]
    );
    assert_eq!(runtime.policy().rules().len(), 1);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_requested",
            "permission_resolved",
            "tool_result",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
}

#[test]
fn ask_deny_skips_tool_and_reports_error_result() {
    let workspace = TestWorkspace::new("deny");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_run"),
            "run",
            serde_json::json!({"program": "echo", "args": ["hi"]}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["understood"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::Deny)]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_deny",
            "run_deny",
            "fake-model",
            vec![Message::user("sess_deny", "run echo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.steps, 2);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(tool.invocations(), 0, "denied tool must not execute");
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_requested",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(
            PermissionDecision::Deny {
                reason: DenialReason::UserDenied
            },
            Some(UserPermissionChoice::Deny)
        )]
    );
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(
            ToolCallId::from("call_run"),
            "permission denied: denied by the user".to_owned(),
            true
        )]
    );
    // The model still receives the error result and its follow-up is stored.
    assert_eq!(outcome.produced_messages.len(), 3);
    assert_eq!(
        outcome.produced_messages[1].content,
        vec![Content::tool_result(
            ToolCallId::from("call_run"),
            "permission denied: denied by the user",
            true
        )]
    );
    assert_eq!(provider.call_count(), 2);
}

#[test]
fn hard_deny_wins_over_allow_rules_and_skips_approval() {
    let workspace = TestWorkspace::new("hard-deny");
    let mut policy = workspace.policy(PermissionMode::WorkspaceWrite);
    policy
        .add_rule(PermissionRule::allow(RuleScope::any(), None))
        .unwrap();
    policy
        .add_rule(PermissionRule::deny(
            RuleScope::path_prefix(&workspace.workspace),
            Some(Capability::Write),
        ))
        .unwrap();
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_w"),
            "writer",
            serde_json::json!({"path": "out.txt"}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["blocked"], (3, 1)));
    let writer = Arc::new(TestTool::new("writer"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::AllowOnce)]);
    let mut runtime = AgentRuntime::new(provider.clone(), policy);
    runtime
        .register_tool(writer.clone(), PathPermission::write("path"))
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_hard",
            "run_hard",
            "fake-model",
            vec![Message::user("sess_hard", "write a file")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(writer.invocations(), 0, "hard-denied tool must not execute");
    assert!(
        approval.requests().is_empty(),
        "hard denial must win before prompting the user"
    );
    assert!(permission_requests_in(&outcome.events).is_empty());
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    let resolutions = permission_resolutions(&outcome.events);
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].1, None);
    match &resolutions[0].0 {
        PermissionDecision::Deny {
            reason: DenialReason::DeniedByRule { capability, .. },
        } => assert_eq!(*capability, Some(Capability::Write)),
        other => panic!("expected a deny-by-rule decision, got {other:?}"),
    }
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(
            ToolCallId::from("call_w"),
            "permission denied: denied by a permission rule".to_owned(),
            true
        )]
    );
}

#[test]
fn missing_approval_handler_fails_closed() {
    let workspace = TestWorkspace::new("no-handler");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_run"),
            "run",
            serde_json::json!({"program": "echo", "args": ["hi"]}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["ok"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    // No approval handler configured: the default must deny.

    let outcome = runtime.run(
        RunSpec::new(
            "sess_nohandler",
            "run_nohandler",
            "fake-model",
            vec![Message::user("sess_nohandler", "run echo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(tool.invocations(), 0);
    assert_eq!(permission_requests_in(&outcome.events).len(), 1);
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(
            PermissionDecision::Deny {
                reason: DenialReason::UserDenied
            },
            Some(UserPermissionChoice::Deny)
        )]
    );
}

#[test]
fn approval_handler_error_fails_closed() {
    let workspace = TestWorkspace::new("handler-error");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_run"),
            "run",
            serde_json::json!({"program": "echo", "args": ["hi"]}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["ok"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let approval = RecordingApproval::new(vec![Err(ApprovalError::Unavailable(
        "window closed".into(),
    ))]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    runtime.set_approval_handler(approval);

    let outcome = runtime.run(
        RunSpec::new(
            "sess_handler_err",
            "run_handler_err",
            "fake-model",
            vec![Message::user("sess_handler_err", "run echo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(tool.invocations(), 0);
    let resolutions = permission_resolutions(&outcome.events);
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].1, None);
    match &resolutions[0].0 {
        PermissionDecision::Deny {
            reason: DenialReason::InvalidRequest { message },
        } => {
            assert!(message.contains("approval handler failed"), "{message}");
            assert!(message.contains("window closed"), "{message}");
        }
        other => panic!("expected InvalidRequest denial, got {other:?}"),
    }
    let results = tool_results_in(&outcome.events);
    assert!(results[0].2);
    assert!(
        results[0]
            .1
            .contains("permission denied: invalid permission request: approval handler failed"),
        "{}",
        results[0].1
    );
    // The handler failed, so no allow rule was remembered.
    assert!(runtime.policy().rules().is_empty());
}

#[test]
fn permission_plan_error_denies_tool() {
    let workspace = TestWorkspace::new("plan-error");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(Some("call_combo"), "combo", serde_json::json!({}))],
        (5, 2),
    ));
    provider.push(text_script(&["ok"], (3, 1)));
    let tool = Arc::new(TestTool::new("combo"));
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::FullAccess),
    );
    runtime
        .register_tool(
            tool.clone(),
            FnPermission::new(
                |_call: &ToolCallInfo| -> Result<Vec<PermissionRequest>, PermissionSpecError> {
                    Err(PermissionSpecError::new("cannot derive target"))
                },
            ),
        )
        .unwrap();
    runtime.set_approval_handler(RecordingApproval::new(vec![]));

    let outcome = runtime.run(
        RunSpec::new(
            "sess_plan",
            "run_plan",
            "fake-model",
            vec![Message::user("sess_plan", "combo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(tool.invocations(), 0);
    let resolutions = permission_resolutions(&outcome.events);
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].1, None);
    match &resolutions[0].0 {
        PermissionDecision::Deny {
            reason: DenialReason::InvalidRequest { message },
        } => {
            assert!(
                message.contains("could not determine required permissions"),
                "{message}"
            );
            assert!(message.contains("cannot derive target"), "{message}");
        }
        other => panic!("expected InvalidRequest denial, got {other:?}"),
    }
    let results = tool_results_in(&outcome.events);
    assert!(results[0].2);
    assert!(results[0]
        .1
        .contains("could not determine required permissions"));
}

#[test]
fn outside_workspace_read_asks_and_runs_after_approval() {
    let workspace = TestWorkspace::new("outside");
    let provider = FakeProvider::new();
    let outside = workspace.outside_file.to_string_lossy().into_owned();
    provider.push(tool_script(
        &[call(
            Some("call_read"),
            "reader",
            serde_json::json!({"path": outside}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["read"], (3, 1)));
    let reader = Arc::new(TestTool::new("reader"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::AllowOnce)]);
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool(reader.clone(), PathPermission::read("path"))
        .unwrap();
    runtime.set_approval_handler(approval.clone());

    let outcome = runtime.run(
        RunSpec::new(
            "sess_outside",
            "run_outside",
            "fake-model",
            vec![Message::user("sess_outside", "read the secret")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(reader.invocations(), 1);
    let requested = permission_requests_in(&outcome.events);
    assert_eq!(requested.len(), 1);
    assert_eq!(requested[0].capability, Capability::Read);
    assert_eq!(
        requested[0].target,
        PermissionTarget::path(workspace.outside_file.clone())
    );
    assert_eq!(
        permission_resolutions(&outcome.events),
        vec![(
            PermissionDecision::Allow,
            Some(UserPermissionChoice::AllowOnce)
        )]
    );
    assert_eq!(
        reader.received(),
        vec![serde_json::json!({"path": workspace.outside_file.to_string_lossy()})]
    );
}

// ---------------------------------------------------------------------------
// Limits, cancellation and errors
// ---------------------------------------------------------------------------

#[test]
fn max_steps_guard_fails_the_run() {
    let workspace = TestWorkspace::new("maxsteps");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_1"),
            "echo",
            serde_json::json!({"text": "1"}),
        )],
        (1, 1),
    ));
    provider.push(tool_script(
        &[call(
            Some("call_2"),
            "echo",
            serde_json::json!({"text": "2"}),
        )],
        (1, 1),
    ));
    provider.push(tool_script(
        &[call(
            Some("call_3"),
            "echo",
            serde_json::json!({"text": "3"}),
        )],
        (1, 1),
    ));
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let spec = RunSpec::new(
        "sess_limit",
        "run_limit",
        "fake-model",
        vec![Message::user("sess_limit", "loop")],
    )
    .with_max_steps(2);
    let outcome = runtime.run(spec, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Failed);
    assert_eq!(outcome.steps, 2);
    assert_eq!(provider.call_count(), 2);
    assert_eq!(echo.invocations(), 2);
    assert_eq!(outcome.tool_calls_executed, 2);
    assert_eq!(outcome.usage, Usage::new(2, 2));
    assert_eq!(
        outcome.error.as_deref(),
        Some("maximum step limit reached (2)")
    );
    assert_eq!(outcome.finish_reason, Some(FinishReason::ToolCalls));
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "error",
            "run_finished"
        ]
    );
    match &outcome.events[outcome.events.len() - 2] {
        AgentEvent::Error { message, fatal, .. } => {
            assert!(fatal);
            assert_eq!(message, "maximum step limit reached (2)");
        }
        other => panic!("expected fatal Error, got {other:?}"),
    }
    match outcome.events.last() {
        Some(AgentEvent::RunFinished {
            status,
            usage,
            error,
            ..
        }) => {
            assert_eq!(*status, RunStatus::Failed);
            assert_eq!(*usage, Usage::new(2, 2));
            assert_eq!(error.as_deref(), Some("maximum step limit reached (2)"));
        }
        other => panic!("expected RunFinished last, got {other:?}"),
    }
    assert_eq!(outcome.run.status, RunStatus::Failed);
    assert_eq!(outcome.run.error, outcome.error);
    assert!(outcome.run.finished_at_ms.is_some());
    assert_eq!(outcome.produced_messages.len(), 4);
}

#[test]
fn cancelled_before_start_does_not_call_provider() {
    let workspace = TestWorkspace::new("precancel");
    let provider = FakeProvider::new();
    provider.push(text_script(&["never"], (9, 9)));
    let runtime = AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    let token = CancellationToken::new();
    token.cancel();
    let spec = RunSpec::new(
        "sess_precancel",
        "run_precancel",
        "fake-model",
        vec![Message::user("sess_precancel", "hi")],
    )
    .with_cancellation(token);
    let outcome = runtime.run(spec, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert_eq!(outcome.steps, 0);
    assert_eq!(provider.call_count(), 0);
    assert!(outcome.produced_messages.is_empty());
    assert_eq!(outcome.usage, Usage::default());
    assert_eq!(outcome.error, None);
    assert_eq!(kinds(&outcome.events), vec!["run_started", "run_finished"]);
    match outcome.events.last() {
        Some(AgentEvent::RunFinished { status, .. }) => {
            assert_eq!(*status, RunStatus::Cancelled);
        }
        other => panic!("expected RunFinished, got {other:?}"),
    }
    assert_eq!(outcome.run.status, RunStatus::Cancelled);
}

#[test]
fn cancellation_during_stream_keeps_partial_text() {
    let workspace = TestWorkspace::new("cancel-stream");
    let token = CancellationToken::new();
    let provider = Arc::new(CancelDuringStreamProvider {
        token: token.clone(),
        calls: AtomicUsize::new(0),
    });
    let runtime = AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    let spec = RunSpec::new(
        "sess_cancel_stream",
        "run_cancel_stream",
        "fake-model",
        vec![Message::user("sess_cancel_stream", "hi")],
    )
    .with_cancellation(token);
    let outcome = runtime.run(spec, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert_eq!(outcome.steps, 1);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.finish_reason, None);
    assert_eq!(outcome.produced_messages.len(), 1);
    assert_eq!(outcome.produced_messages[0].role, Role::Assistant);
    assert_eq!(outcome.produced_messages[0].text_content(), "partial");
    assert_eq!(
        kinds(&outcome.events),
        vec!["run_started", "text_delta", "run_finished"]
    );
    match outcome.events.last() {
        Some(AgentEvent::RunFinished { status, .. }) => {
            assert_eq!(*status, RunStatus::Cancelled);
        }
        other => panic!("expected RunFinished, got {other:?}"),
    }
}

#[test]
fn cancellation_during_tool_call_cancels_remaining_calls() {
    let workspace = TestWorkspace::new("cancel-tool");
    let token = CancellationToken::new();
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[
            call(Some("call_a"), "echo", serde_json::json!({"text": "one"})),
            call(Some("call_b"), "echo", serde_json::json!({"text": "two"})),
        ],
        (5, 2),
    ));
    provider.push(text_script(&["never"], (9, 9)));
    let echo = Arc::new(TestTool::new("echo").cancel_on_call(token.clone()));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let spec = RunSpec::new(
        "sess_cancel_tool",
        "run_cancel_tool",
        "fake-model",
        vec![Message::user("sess_cancel_tool", "two echos")],
    )
    .with_cancellation(token);
    let outcome = runtime.run(spec, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert_eq!(outcome.steps, 1);
    assert_eq!(
        provider.call_count(),
        1,
        "no further model call after cancel"
    );
    assert_eq!(echo.invocations(), 1);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "tool_call",
            "permission_resolved",
            "tool_result",
            "tool_result",
            "run_finished"
        ]
    );
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![
            (ToolCallId::from("call_a"), "one".to_owned(), false),
            (
                ToolCallId::from("call_b"),
                "tool call cancelled".to_owned(),
                true
            ),
        ]
    );
    // Assistant message + results for both announced calls.
    assert_eq!(outcome.produced_messages.len(), 3);
    assert_eq!(outcome.produced_messages[0].role, Role::Assistant);
    assert_eq!(outcome.produced_messages[1].role, Role::Tool);
    assert_eq!(outcome.produced_messages[2].role, Role::Tool);
    match outcome.events.last() {
        Some(AgentEvent::RunFinished { status, .. }) => {
            assert_eq!(*status, RunStatus::Cancelled);
        }
        other => panic!("expected RunFinished, got {other:?}"),
    }
}

#[test]
fn unknown_tool_becomes_an_error_result() {
    let workspace = TestWorkspace::new("unknown");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_missing"),
            "no_such_tool",
            serde_json::json!({"x": 1}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["Sorry"], (3, 1)));
    let runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::FullAccess),
    );
    let outcome = runtime.run(
        RunSpec::new(
            "sess_unknown",
            "run_unknown",
            "fake-model",
            vec![Message::user("sess_unknown", "call a tool")],
        ),
        &mut NoopEventSink,
    );

    // A missing tool is recoverable: the model receives an error result.
    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.steps, 2);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );
    assert!(permission_requests_in(&outcome.events).is_empty());
    assert!(permission_resolutions(&outcome.events).is_empty());
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(
            ToolCallId::from("call_missing"),
            "unknown tool: no_such_tool".to_owned(),
            true
        )]
    );
    assert_eq!(outcome.produced_messages.len(), 3);
    assert_eq!(
        outcome.produced_messages[1].content,
        vec![Content::tool_result(
            ToolCallId::from("call_missing"),
            "unknown tool: no_such_tool",
            true
        )]
    );
    assert_eq!(provider.call_count(), 2);
}

#[test]
fn tool_error_becomes_an_error_result() {
    let workspace = TestWorkspace::new("tool-error");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(Some("call_fail"), "fail_tool", serde_json::json!({}))],
        (5, 2),
    ));
    provider.push(text_script(&["recovered"], (3, 1)));
    let tool = Arc::new(TestTool::new("fail_tool").fail());
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::FullAccess),
    );
    runtime
        .register_tool_without_permissions(tool.clone())
        .unwrap();
    let outcome = runtime.run(
        RunSpec::new(
            "sess_toolerr",
            "run_toolerr",
            "fake-model",
            vec![Message::user("sess_toolerr", "fail")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.steps, 2);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(tool.invocations(), 1);
    assert_eq!(
        tool_results_in(&outcome.events),
        vec![(
            ToolCallId::from("call_fail"),
            "tool execution failed: boom".to_owned(),
            true
        )]
    );
    assert_eq!(outcome.produced_messages.len(), 3);
    assert_eq!(outcome.produced_messages[2].text_content(), "recovered");
}

#[test]
fn invalid_tool_arguments_fail_the_run_without_executing_tools() {
    let workspace = TestWorkspace::new("badjson");
    let provider = FakeProvider::new();
    provider.push(vec![
        ProviderEvent::TextDelta {
            delta: "working ".into(),
        },
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some(ToolCallId::from("call_bad")),
            name: Some("echo".into()),
            arguments_delta: "{\"text\":".into(),
        },
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            arguments_delta: "oops}".into(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::new(4, 2),
        },
    ]);
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let outcome = runtime.run(
        RunSpec::new(
            "sess_badjson",
            "run_badjson",
            "fake-model",
            vec![Message::user("sess_badjson", "echo")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Failed);
    assert_eq!(outcome.steps, 1);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(echo.invocations(), 0, "malformed call must not execute");
    let error = outcome.error.as_deref().unwrap();
    assert!(error.contains("invalid JSON arguments"), "{error}");
    assert_eq!(
        kinds(&outcome.events),
        vec!["run_started", "text_delta", "error", "run_finished"]
    );
    match outcome.events.last() {
        Some(AgentEvent::RunFinished {
            status,
            usage,
            error,
            ..
        }) => {
            assert_eq!(*status, RunStatus::Failed);
            assert_eq!(*usage, Usage::new(4, 2));
            assert_eq!(error.as_deref(), outcome.error.as_deref());
        }
        other => panic!("expected RunFinished, got {other:?}"),
    }
    // Partial assistant text was already streamed, so it is kept as a message.
    assert_eq!(outcome.produced_messages.len(), 1);
    assert_eq!(outcome.produced_messages[0].role, Role::Assistant);
    assert_eq!(outcome.produced_messages[0].text_content(), "working ");
    assert_eq!(outcome.produced_messages[0].usage, Some(Usage::new(4, 2)));
}

#[test]
fn tool_call_without_a_name_fails_the_run() {
    let workspace = TestWorkspace::new("noname");
    let provider = FakeProvider::new();
    provider.push(vec![
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some(ToolCallId::from("call_noname")),
            name: None,
            arguments_delta: "{}".into(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::new(2, 1),
        },
    ]);
    let echo = Arc::new(TestTool::new("echo"));
    let mut runtime =
        AgentRuntime::new(provider.clone(), workspace.policy(PermissionMode::ReadOnly));
    runtime
        .register_tool_without_permissions(echo.clone())
        .unwrap();
    let outcome = runtime.run(
        RunSpec::new(
            "sess_noname",
            "run_noname",
            "fake-model",
            vec![Message::user("sess_noname", "go")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Failed);
    let error = outcome.error.as_deref().unwrap();
    assert!(error.contains("never supplied a name"), "{error}");
    assert_eq!(outcome.steps, 1);
    assert_eq!(outcome.tool_calls_executed, 0);
    assert_eq!(echo.invocations(), 0);
    assert_eq!(
        kinds(&outcome.events),
        vec!["run_started", "error", "run_finished"]
    );
    assert!(permission_resolutions(&outcome.events).is_empty());
    assert!(outcome.produced_messages.is_empty());
    assert_eq!(outcome.run.status, RunStatus::Failed);
}

#[test]
fn provider_transport_error_fails_the_run() {
    let workspace = TestWorkspace::new("provider-error");
    let provider = Arc::new(DisconnectedProvider);
    let runtime = AgentRuntime::new(provider, workspace.policy(PermissionMode::ReadOnly));
    let outcome = runtime.run(
        RunSpec::new(
            "sess_provider_err",
            "run_provider_err",
            "fake-model",
            vec![Message::user("sess_provider_err", "hi")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Failed);
    assert_eq!(outcome.steps, 1);
    let error = outcome.error.as_deref().unwrap();
    assert!(
        error.contains("provider transport error: connection reset"),
        "{error}"
    );
    assert_eq!(outcome.finish_reason, None);
    assert_eq!(
        kinds(&outcome.events),
        vec!["run_started", "text_delta", "error", "run_finished"]
    );
    match &outcome.events[2] {
        AgentEvent::Error { message, fatal, .. } => {
            assert!(fatal);
            assert_eq!(message, error);
        }
        other => panic!("expected fatal Error, got {other:?}"),
    }
    assert_eq!(outcome.produced_messages.len(), 1);
    assert_eq!(outcome.produced_messages[0].text_content(), "half ");
    assert_eq!(outcome.run.status, RunStatus::Failed);
}

#[test]
fn provider_stream_without_finished_fails_the_run() {
    let workspace = TestWorkspace::new("unfinished");
    let provider = Arc::new(UnfinishedProvider);
    let runtime = AgentRuntime::new(provider, workspace.policy(PermissionMode::ReadOnly));
    let outcome = runtime.run(
        RunSpec::new(
            "sess_unfinished",
            "run_unfinished",
            "fake-model",
            vec![Message::user("sess_unfinished", "hi")],
        ),
        &mut NoopEventSink,
    );

    assert_eq!(outcome.status, RunStatus::Failed);
    let error = outcome.error.as_deref().unwrap();
    assert!(
        error.contains("provider stream ended without a Finished event"),
        "{error}"
    );
    assert_eq!(
        kinds(&outcome.events),
        vec!["run_started", "text_delta", "error", "run_finished"]
    );
    assert_eq!(outcome.produced_messages.len(), 1);
    assert_eq!(outcome.produced_messages[0].text_content(), "no finish");
    assert_eq!(outcome.run.status, RunStatus::Failed);
}

// ---------------------------------------------------------------------------
// Persistence and concurrency properties
// ---------------------------------------------------------------------------

#[test]
fn run_with_store_persists_run_messages_and_events() {
    let workspace = TestWorkspace::new("store");
    let provider = FakeProvider::new();
    provider.push(tool_script(
        &[call(
            Some("call_run"),
            "run",
            serde_json::json!({"program": "echo", "args": ["hi"]}),
        )],
        (5, 2),
    ));
    provider.push(text_script(&["all done"], (3, 1)));
    let tool = Arc::new(TestTool::new("run"));
    let approval = RecordingApproval::new(vec![Ok(UserPermissionChoice::AllowOnce)]);
    let mut runtime = AgentRuntime::new(
        provider.clone(),
        workspace.policy(PermissionMode::WorkspaceWrite),
    );
    runtime
        .register_tool(tool.clone(), CommandPermission::new())
        .unwrap();
    runtime.set_approval_handler(approval);

    let mut session = Session::new(Some(workspace.workspace.clone()));
    session.id = SessionId::from("sess_store");
    let user = Message::user("sess_store", "run echo");
    let mut store = RecordingStore::new();
    store.upsert_session(session.clone()).unwrap();
    store.upsert_message(user.clone()).unwrap();

    let spec = RunSpec::new("sess_store", "run_store", "fake-model", vec![user.clone()]);
    let outcome = runtime.run_with_store(spec, &mut store, &mut NoopEventSink);

    assert_eq!(outcome.status, RunStatus::Completed);
    assert_eq!(outcome.tool_calls_executed, 1);
    assert_eq!(
        kinds(&outcome.events),
        vec![
            "run_started",
            "tool_call",
            "permission_requested",
            "permission_resolved",
            "tool_result",
            "text_delta",
            "run_finished"
        ]
    );

    // The run was stored on each lifecycle change, including the approval wait.
    assert_eq!(
        store.run_statuses(),
        &[
            RunStatus::Queued,
            RunStatus::Running,
            RunStatus::WaitingForPermission,
            RunStatus::Running,
            RunStatus::Completed
        ]
    );
    let run_id = RunId::from("run_store");
    assert_eq!(
        store.get_run(&run_id).unwrap(),
        Some(outcome.run.clone()),
        "final run record must be stored"
    );

    let session_id = SessionId::from("sess_store");
    let stored_messages = store.list_messages(&session_id).unwrap();
    let mut expected = vec![user.clone()];
    expected.extend(outcome.produced_messages.iter().cloned());
    assert_eq!(stored_messages, expected);

    let stored_events = store.list_events(&run_id).unwrap();
    assert_eq!(stored_events.len(), outcome.events.len());
    for (index, record) in stored_events.iter().enumerate() {
        assert_eq!(record.seq, index as u64 + 1);
        assert_eq!(record.event, outcome.events[index]);
    }
    assert!(stored_events.last().unwrap().event.is_terminal());

    // The runtime does not create or modify the session record itself.
    assert_eq!(store.get_session(&session_id).unwrap(), Some(session));
}

#[test]
fn runtime_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    fn assert_run_store<T: RunStore + ?Sized>() {}

    assert_send_sync::<AgentRuntime>();
    assert_send_sync::<ToolRegistry>();
    assert_send_sync::<Arc<AgentRuntime>>();
    assert_run_store::<InMemoryStore>();
    assert_run_store::<RecordingStore>();
}
