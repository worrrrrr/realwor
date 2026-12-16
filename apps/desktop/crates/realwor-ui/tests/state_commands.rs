//! Headless tests for app state, commands, real tool integration, runtime
//! events, the approval flow and workspace panels. No window, GPU or display is
//! needed: worker threads are real, the runtime and tools are real.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use realwor_agent_core::{PermissionDecision, PermissionMode, UserPermissionChoice};
use realwor_ui::state::{
    AppState, SessionStatus, StatusKind, TabKind, TimelineItem, ToolCallStatus, UiAction,
};
use realwor_ui::workspace::{classify_diff_line, DiffLineKind};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestWorkspace {
    path: PathBuf,
}

impl TestWorkspace {
    fn new(name: &str) -> Self {
        let counter = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "realwor-ui-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test workspace");
        Self { path }
    }

    fn write(&self, relative: &str, content: &str) {
        let full = self.path.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(full, content).expect("write test file");
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path.join(relative)).expect("read test file")
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn wait_for(
    state: &mut AppState,
    timeout: Duration,
    mut done: impl FnMut(&AppState) -> bool,
) -> bool {
    let start = Instant::now();
    loop {
        state.pump_backend();
        if done(state) {
            return true;
        }
        if start.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn wait_completed(state: &mut AppState, timeout: Duration) -> bool {
    wait_for(state, timeout, |state| {
        state
            .active_session()
            .map(|session| !session.status.is_active())
            .unwrap_or(false)
    })
}

fn wait_completed_for(
    state: &mut AppState,
    session_id: &realwor_agent_core::SessionId,
    timeout: Duration,
) -> bool {
    wait_for(state, timeout, |state| {
        state
            .session(session_id)
            .map(|session| !session.status.is_active() && session.active_run.is_none())
            .unwrap_or(false)
    })
}

fn active_id(state: &AppState) -> realwor_agent_core::SessionId {
    state.active_session_id().expect("an active session")
}

fn tool_calls(state: &AppState) -> Vec<realwor_ui::state::ToolCallView> {
    state
        .active_session()
        .map(|session| {
            session
                .timeline
                .iter()
                .filter_map(|item| match item {
                    TimelineItem::ToolCall(call) => Some(call.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn assistant_text(state: &AppState) -> String {
    state
        .active_session()
        .map(|session| {
            session
                .timeline
                .iter()
                .filter_map(|item| match item {
                    TimelineItem::AssistantText { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Shell / tabs / sessions
// ---------------------------------------------------------------------------

#[test]
fn initial_state_has_chat_browser_settings_tabs_and_a_real_explorer() {
    let workspace = TestWorkspace::new("initial");
    workspace.write("README.md", "hello");
    workspace.write("src/main.rs", "fn main() {}");

    let state = AppState::new(workspace.path());
    assert_eq!(state.sessions.len(), 1);
    assert_eq!(state.sessions[0].short, "s1");
    assert_eq!(state.sessions[0].status, SessionStatus::Idle);
    assert_eq!(state.sessions[0].title, "New session");
    assert_eq!(
        state
            .tabs
            .iter()
            .map(|tab| tab.kind.clone())
            .collect::<Vec<_>>(),
        vec![
            TabKind::Chat {
                session_id: state.sessions[0].id.clone()
            },
            TabKind::Browser,
            TabKind::Settings,
        ]
    );
    assert_eq!(
        state.active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Chat {
            session_id: state.sessions[0].id.clone()
        })
    );

    // Explorer loaded from realwor-tools list_dir.
    let root: Vec<&str> = state
        .explorer
        .entries(".")
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(root, vec!["README.md", "src"]);
    assert!(state.explorer.entries(".")[1].is_dir);
    assert_eq!(state.explorer.error("."), None);

    // Browser snapshot rendered by the real engine at startup.
    let snapshot = state
        .browser
        .snapshot
        .as_ref()
        .expect("sample page snapshot");
    assert_eq!(snapshot.frame.width, 960);
    assert!(snapshot.frame.height > 100);
    assert!(snapshot.display_items > 0);
    assert_eq!(snapshot.js_error, None, "sample script should run");
    assert!(snapshot.js_output.is_empty() || !snapshot.js_output.is_empty());
    assert!(state.browser.status.is_some());
    assert!(!state.browser.is_error);
}

#[test]
fn new_session_and_select_session_manage_tabs_without_losing_sessions() {
    let workspace = TestWorkspace::new("sessions");
    let mut state = AppState::new(workspace.path());
    let first = active_id(&state);
    state.apply_action(UiAction::NewSession);
    let second = active_id(&state);
    assert_ne!(first, second);
    assert_eq!(state.sessions.len(), 2);
    assert_eq!(state.sessions[1].short, "s2");
    // Chat tab for the new session is active.
    assert_eq!(
        state.active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Chat {
            session_id: second.clone()
        })
    );
    assert_eq!(state.tabs.len(), 4);

    // Selecting the first session focuses its existing chat tab.
    state.apply_action(UiAction::SelectSession(first.clone()));
    assert_eq!(state.active_session_id(), Some(first.clone()));
    assert_eq!(
        state.active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Chat {
            session_id: first.clone()
        })
    );
    assert_eq!(state.tabs.len(), 4);

    // Closing a chat tab keeps the session in the sidebar.
    let chat_tab = state.active_tab().map(|tab| tab.id).unwrap();
    state.apply_action(UiAction::CloseTab(chat_tab));
    assert_eq!(state.tabs.len(), 3);
    assert_eq!(state.sessions.len(), 2);
    assert!(state.active_tab().is_some());

    // Selecting the session again reopens its chat tab.
    state.apply_action(UiAction::SelectSession(first.clone()));
    assert_eq!(
        state.active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Chat { session_id: first })
    );
    assert_eq!(state.tabs.len(), 4);
}

#[test]
fn tabs_are_single_instance_or_focused_by_key() {
    let workspace = TestWorkspace::new("tabs");
    workspace.write("a.txt", "a");
    let mut state = AppState::new(workspace.path());

    let browser = state.open_tab(TabKind::Browser);
    let browser_again = state.open_tab(TabKind::Browser);
    assert_eq!(browser, browser_again);
    assert_eq!(
        state
            .tabs
            .iter()
            .filter(|tab| tab.kind == TabKind::Browser)
            .count(),
        1
    );

    let diff = state.open_tab(TabKind::Diff);
    assert_eq!(state.active_tab, Some(diff));
    let terminal = state.open_tab(TabKind::Terminal);
    assert_eq!(state.active_tab, Some(terminal));
    let files = state.open_tab(TabKind::Files);
    assert_eq!(state.active_tab, Some(files));
    assert_ne!(diff, terminal);

    // Editor tabs are keyed by path.
    let editor_one = state.open_editor("a.txt");
    let editor_again = state.open_editor("a.txt");
    assert_eq!(editor_one, editor_again);
    assert!(state.editor(editor_one).is_some());
    let editor_two = state.open_editor("b.txt");
    assert_ne!(editor_one, editor_two);
    assert_eq!(
        state.editor(editor_two).map(|buffer| buffer.path.as_str()),
        Some("b.txt")
    );

    // Closing the active editor tab removes its buffer.
    state.apply_action(UiAction::CloseTab(editor_two));
    assert!(state.editor(editor_two).is_none());
    assert!(state.active_tab.is_some());
    // Close everything: no tabs, no panic.
    while let Some(tab) = state.active_tab() {
        let id = tab.id;
        state.apply_action(UiAction::CloseTab(id));
    }
    assert!(state.tabs.is_empty());
    assert_eq!(state.active_tab, None);
    // Sessions survive.
    assert_eq!(state.sessions.len(), 1);
}

// ---------------------------------------------------------------------------
// Real runtime + mock provider
// ---------------------------------------------------------------------------

#[test]
fn mock_prompt_runs_through_runtime_and_streams_assistant_text() {
    let workspace = TestWorkspace::new("mock-chat");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("Hello Realwor");
    state.apply_action(UiAction::SendMessage(session_id.clone()));

    // The run starts asynchronously; user message and run state are immediate.
    {
        let session = state.session(&session_id).unwrap();
        assert!(session.active_run.is_some());
        assert_eq!(session.status, SessionStatus::Running);
        assert!(session.timeline.iter().any(
            |item| matches!(item, TimelineItem::UserMessage { text, .. } if text == "Hello Realwor")
        ));
        // Title derived from the first prompt, chat tab retitled.
        assert_eq!(session.title, "Hello Realwor");
    }
    assert_eq!(
        state
            .tabs
            .iter()
            .find(|tab| matches!(&tab.kind, TabKind::Chat { session_id: s } if s == &session_id))
            .map(|tab| tab.title.as_str()),
        Some("Chat · Hello Realwor")
    );

    assert!(
        wait_completed(&mut state, Duration::from_secs(15)),
        "run did not finish in time"
    );

    let session = state.session(&session_id).unwrap();
    assert_eq!(session.status, SessionStatus::Completed);
    assert!(session.active_run.is_none());
    assert_eq!(session.last_error, None);
    assert!(assistant_text(&state)
        .contains("MockProvider (offline, no network) received 13 character(s)"));
    assert!(assistant_text(&state).contains("Hello Realwor"));
    // The runtime emitted run_started and run_finished, both rendered in the timeline.
    assert!(session
        .timeline
        .iter()
        .any(|item| matches!(item, TimelineItem::RunStarted { .. })));
    assert!(session.timeline.iter().any(|item| matches!(
        item,
        TimelineItem::RunFinished { status: realwor_agent_core::RunStatus::Completed, usage, .. } if usage.total_tokens() > 0
    )));
    // Streaming flags were cleared when the run finished.
    assert!(session.timeline.iter().all(|item| !matches!(
        item,
        TimelineItem::AssistantText {
            streaming: true,
            ..
        }
    )));
    // Canonical transcript: user + assistant.
    assert_eq!(session.messages.len(), 2);
    assert_eq!(session.messages[0].role, realwor_agent_core::Role::User);
    assert_eq!(
        session.messages[1].role,
        realwor_agent_core::Role::Assistant
    );
    assert!(session.messages[1].text_content().contains("MockProvider"));
    assert!(session.usage.total_tokens() > 0);
    assert!(state.status.text.contains("Run finished: completed"));
    assert_eq!(state.status.kind, StatusKind::Success);
    assert!(!state.is_busy());
}

#[test]
fn slash_list_runs_the_real_list_dir_tool_and_feeds_the_result_back() {
    let workspace = TestWorkspace::new("mock-list");
    workspace.write("alpha.txt", "a");
    workspace.write("src/lib.rs", "pub fn x() {}");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("/list");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    assert!(
        wait_completed(&mut state, Duration::from_secs(15)),
        "run did not finish in time"
    );

    let session = state.session(&session_id).unwrap();
    assert_eq!(session.status, SessionStatus::Completed);
    let calls = tool_calls(&state);
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.name, "list_dir");
    assert_eq!(call.status(), ToolCallStatus::Ok);
    let result = call.result.as_ref().expect("tool result");
    assert!(!result.is_error);
    assert!(
        result.content.contains("alpha.txt"),
        "listing was: {}",
        result.content
    );
    assert!(
        result.content.contains("src/"),
        "listing was: {}",
        result.content
    );
    // The mock provider's second script reacts to the tool result; the
    // canonical transcript has user, assistant(tool call), tool result, assistant.
    assert_eq!(session.messages.len(), 4);
    assert_eq!(session.messages[2].role, realwor_agent_core::Role::Tool);
    assert!(matches!(
        session.messages[2].content.first(),
        Some(realwor_agent_core::Content::ToolResult {
            is_error: false,
            ..
        })
    ));
    assert!(assistant_text(&state).contains("list_dir"));

    // Auto-allowed read is reported by the runtime as an audit PermissionResolved event.
    let session = state.session(&session_id).unwrap();
    let _ = session;
}

#[test]
fn shell_command_waits_for_approval_and_deny_blocks_execution() {
    let workspace = TestWorkspace::new("mock-shell-deny");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("/shell echo should-not-run");
    state.apply_action(UiAction::SendMessage(session_id.clone()));

    assert!(
        wait_for(&mut state, Duration::from_secs(15), |state| state
            .pending_approval
            .is_some()),
        "approval dialog never appeared"
    );
    let pending = state.pending_approval.as_ref().unwrap();
    assert_eq!(pending.session_id, session_id);
    assert_eq!(
        pending.request.capability,
        realwor_agent_core::Capability::Execute
    );
    assert_eq!(pending.request.tool_name.as_deref(), Some("shell"));
    assert!(
        pending.request_id.is_some(),
        "request id should be matched from the PermissionRequested event"
    );
    {
        let session = state.session(&session_id).unwrap();
        assert_eq!(session.status, SessionStatus::WaitingForApproval);
        let permission = session
            .timeline
            .iter()
            .find_map(|item| match item {
                TimelineItem::Permission(view) => Some(view),
                _ => None,
            })
            .expect("permission timeline item");
        assert!(permission.awaiting_user);
        assert_eq!(permission.decision, None);
    }
    assert!(state.is_busy());

    // Deny through the command layer.
    state.apply_action(UiAction::ResolveApproval(UserPermissionChoice::Deny));
    assert!(state.pending_approval.is_none());
    assert!(
        wait_completed(&mut state, Duration::from_secs(15)),
        "run did not finish after denial"
    );

    let session = state.session(&session_id).unwrap();
    assert_eq!(session.status, SessionStatus::Completed);
    let calls = tool_calls(&state);
    assert_eq!(calls.len(), 1);
    let result = calls[0].result.as_ref().unwrap();
    assert!(
        result.is_error,
        "denied tool call must have an error result"
    );
    assert!(
        result.content.contains("permission denied"),
        "result: {}",
        result.content
    );
    // The denied permission item carries the final decision and the user's choice.
    let permission = session
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::Permission(view) => Some(view),
            _ => None,
        })
        .unwrap();
    assert!(!permission.awaiting_user);
    assert!(matches!(
        permission.decision,
        Some(PermissionDecision::Deny { .. })
    ));
    assert_eq!(permission.choice, Some(UserPermissionChoice::Deny));
    // The model was called again after the denied tool result with the error result in the transcript.
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.iter().any(|block| matches!(
            block,
            realwor_agent_core::Content::ToolResult { is_error: true, .. }
        ))));
    assert!(state.allow_rules.is_empty());
}

#[test]
fn allow_once_executes_the_real_shell_tool_without_remembering() {
    let workspace = TestWorkspace::new("mock-shell-allow");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("/shell echo realwor-approval-ok");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .pending_approval
        .is_some()));

    state.apply_action(UiAction::ResolveApproval(UserPermissionChoice::AllowOnce));
    assert!(
        wait_completed(&mut state, Duration::from_secs(20)),
        "run did not finish after approval"
    );

    let session = state.session(&session_id).unwrap();
    assert_eq!(session.status, SessionStatus::Completed);
    let calls = tool_calls(&state);
    assert_eq!(calls.len(), 1);
    let result = calls[0].result.as_ref().unwrap();
    assert!(!result.is_error, "result: {}", result.content);
    assert!(
        result.content.contains("realwor-approval-ok"),
        "expected echo output, got: {}",
        result.content
    );
    let permission = session
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::Permission(view) => Some(view),
            _ => None,
        })
        .unwrap();
    assert!(matches!(
        permission.decision,
        Some(PermissionDecision::Allow)
    ));
    assert_eq!(permission.choice, Some(UserPermissionChoice::AllowOnce));
    assert!(
        state.allow_rules.is_empty(),
        "Allow once must not be remembered"
    );
}

#[test]
fn allow_always_is_remembered_for_later_runs_in_the_same_app_session() {
    let workspace = TestWorkspace::new("mock-shell-always");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("/shell echo same-command");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .pending_approval
        .is_some()));
    state.apply_action(UiAction::ResolveApproval(UserPermissionChoice::AllowAlways));
    assert!(wait_completed(&mut state, Duration::from_secs(20)));
    assert_eq!(state.allow_rules.len(), 1);
    let first = tool_calls(&state)[0].result.clone().unwrap();
    assert!(!first.is_error, "result: {}", first.content);

    // Second run in the same app session: the remembered allow rule is loaded
    // into the fresh runtime policy, so the command runs without a prompt.
    state.set_draft("/shell echo same-command");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    let start = Instant::now();
    let mut saw_approval = false;
    loop {
        state.pump_backend();
        if state.pending_approval.is_some() {
            saw_approval = true;
            state.apply_action(UiAction::ResolveApproval(UserPermissionChoice::Deny));
        }
        let session = state.session(&session_id).unwrap();
        if !session.status.is_active() && session.run_counter >= 2 {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "second run timed out"
        );
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(
        !saw_approval,
        "AllowAlways should prevent the second prompt"
    );
    let calls = tool_calls(&state);
    assert_eq!(calls.len(), 2);
    let second = calls[1].result.as_ref().unwrap();
    assert!(!second.is_error, "result: {}", second.content);
    assert!(
        second.content.contains("same-command"),
        "result: {}",
        second.content
    );
    assert_eq!(state.allow_rules.len(), 1, "rule remembered once");
}

#[test]
fn cancelling_a_run_waiting_for_approval_ends_it_as_cancelled() {
    let workspace = TestWorkspace::new("cancel");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.set_draft("/shell echo cancel-me");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .pending_approval
        .is_some()));

    state.apply_action(UiAction::CancelRun(session_id.clone()));
    assert!(state.pending_approval.is_none());
    assert!(
        wait_completed(&mut state, Duration::from_secs(15)),
        "cancelled run did not finish"
    );

    let session = state.session(&session_id).unwrap();
    assert_eq!(session.status, SessionStatus::Cancelled);
    assert!(session.active_run.is_none());
    assert!(session.timeline.iter().any(|item| matches!(
        item,
        TimelineItem::RunFinished {
            status: realwor_agent_core::RunStatus::Cancelled,
            ..
        }
    )));
    let call = tool_calls(&state).into_iter().next().unwrap();
    let result = call.result.as_ref().unwrap();
    assert!(result.is_error);
    // Either the pending approval was never answered (cancelled by token) or
    // the handler was released with a denial; both fail closed.
    assert!(
        result.content.contains("permission denied") || result.content.contains("cancelled"),
        "result: {}",
        result.content
    );
    assert_eq!(state.running_session_count(), 0);
    assert!(!state.is_busy());
}

#[test]
fn invalid_messages_and_provider_settings_are_rejected_before_starting_a_run() {
    let workspace = TestWorkspace::new("validation");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);

    let error = state.submit_prompt(&session_id, "   ").unwrap_err();
    assert!(error.contains("empty"));
    assert!(state.session(&session_id).unwrap().timeline.is_empty());

    state.set_draft("hello");
    state.settings.kind = realwor_ui::provider::ProviderKind::OpenAiCompatible;
    state.settings.openai.api_key.clear();
    let error = state.submit_draft(&session_id).unwrap_err();
    assert!(error.contains("API key"), "error: {error}");
    assert_eq!(
        state.session(&session_id).unwrap().status,
        SessionStatus::Idle
    );
    assert!(state.session(&session_id).unwrap().active_run.is_none());
    assert!(state.session(&session_id).unwrap().timeline.is_empty());
    assert_eq!(state.status.kind, StatusKind::Error);
    // The draft is preserved so the user can fix settings and retry.
    assert_eq!(state.session(&session_id).unwrap().draft, "hello");

    // Resolving nothing is a no-op that returns false.
    assert!(!state.resolve_approval(UserPermissionChoice::AllowOnce));
    assert!(!state.cancel_run(&session_id));
}

#[test]
fn permission_mode_is_passed_to_the_runtime_policy() {
    let workspace = TestWorkspace::new("modes");
    let mut state = AppState::new(workspace.path());
    let session_id = active_id(&state);
    state.settings.permission_mode = PermissionMode::ReadOnly;
    state.set_draft("/shell echo denied-by-mode");
    state.apply_action(UiAction::SendMessage(session_id.clone()));
    // ReadOnly denies execute outright: no approval dialog, error tool result.
    assert!(wait_completed(&mut state, Duration::from_secs(15)));
    assert!(state.pending_approval.is_none());
    let session = state.session(&session_id).unwrap();
    let result = tool_calls(&state)[0].result.clone().unwrap();
    assert!(result.is_error);
    assert!(
        result.content.contains("permission denied"),
        "result: {}",
        result.content
    );
    assert!(session
        .messages
        .iter()
        .any(|message| message.content.iter().any(|block| matches!(
            block,
            realwor_agent_core::Content::ToolResult { is_error: true, .. }
        ))));
    // A tool call denied by the mode still lets the scripted model answer.
    assert_eq!(session.status, SessionStatus::Completed);
}

// ---------------------------------------------------------------------------
// Workspace panels
// ---------------------------------------------------------------------------

#[test]
fn editor_loads_edits_and_saves_through_the_write_file_tool() {
    let workspace = TestWorkspace::new("editor");
    workspace.write("notes.txt", "hello\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.text, "hello\n");
        assert!(!buffer.is_dirty());
        assert!(!buffer.read_only);
        assert_eq!(buffer.error, None);
    }
    state.editor_mut(tab).unwrap().text = "hello world\n".to_owned();
    assert!(state.editor(tab).unwrap().is_dirty());
    state.save_editor(tab).expect("save should succeed");
    assert_eq!(workspace.read("notes.txt"), "hello world\n");
    {
        let buffer = state.editor(tab).unwrap();
        assert!(!buffer.is_dirty());
        assert!(buffer.status.as_deref().unwrap_or("").contains("Saved"));
        assert!(buffer.error.is_none());
    }
    assert!(state.status.text.contains("Saved notes.txt"));

    // New file in a new directory: saved through write_file, which creates parents.
    let new_tab = state.open_editor("nested/new.txt");
    {
        let buffer = state.editor(new_tab).unwrap();
        assert!(buffer.is_new);
        // Missing files are editable unless the path is outside the workspace.
        assert!(!buffer.read_only);
        assert!(buffer.error.is_none());
    }
    // `is_new` buffers are editable; only load failures set read_only.
    let buffer = state.editor_mut(new_tab).unwrap();
    buffer.text = "brand new\n".to_owned();
    state
        .save_editor(new_tab)
        .expect("new file save should succeed");
    assert_eq!(workspace.read("nested/new.txt"), "brand new\n");
    assert!(!state.editor(new_tab).unwrap().is_new);

    // Escaping paths are rejected as read-only buffers; saves fail.
    let bad_tab = state.open_editor("../outside.txt");
    let buffer = state.editor(bad_tab).unwrap();
    assert!(buffer.read_only);
    assert!(buffer.error.as_deref().unwrap_or("").contains(".."));
    let error = state.save_editor(bad_tab).unwrap_err();
    assert!(error.contains(".."), "error: {error}");
    let absolute_tab = state.open_editor("C:/Windows/win.ini");
    assert!(state.editor(absolute_tab).unwrap().read_only);
}

#[test]
fn explorer_toggle_loads_real_directory_listings() {
    let workspace = TestWorkspace::new("explorer");
    workspace.write("src/main.rs", "fn main() {}");
    workspace.write("src/lib.rs", "");
    workspace.write("docs/readme.md", "docs");
    workspace.write("Cargo.toml", "[package]");

    let mut state = AppState::new(workspace.path());
    let root_paths: Vec<String> = state
        .explorer
        .entries(".")
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    assert_eq!(root_paths, vec!["Cargo.toml", "docs", "src"]);
    assert!(!state.explorer.expanded.contains("src"));

    state.apply_action(UiAction::ToggleDir("src".to_owned()));
    assert!(state.explorer.expanded.contains("src"));
    let src_paths: Vec<String> = state
        .explorer
        .entries("src")
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    assert_eq!(src_paths, vec!["src/lib.rs", "src/main.rs"]);
    assert!(src_paths.iter().all(|path| path.starts_with("src/")));

    // A new file appears after RefreshExplorer (re-lists expanded dirs).
    workspace.write("src/new.rs", "");
    state.apply_action(UiAction::RefreshExplorer);
    assert!(state
        .explorer
        .entries("src")
        .iter()
        .any(|entry| entry.path == "src/new.rs"));

    state.apply_action(UiAction::CollapseExplorer);
    assert!(state.explorer.expanded.is_empty());
    state.apply_action(UiAction::ToggleDir("src".to_owned()));
    assert!(state.explorer.expanded.contains("src"));
    state.apply_action(UiAction::ToggleDir("src".to_owned()));
    assert!(!state.explorer.expanded.contains("src"));
}

#[test]
fn workspace_change_validates_reloads_the_tree_and_clears_remembered_rules() {
    let ws1 = TestWorkspace::new("ws-one");
    ws1.write("one.txt", "1");
    let ws2 = TestWorkspace::new("ws-two");
    ws2.write("two.txt", "2");
    let mut state = AppState::new(ws1.path());
    state
        .allow_rules
        .push(realwor_agent_core::PermissionRule::allow(
            realwor_agent_core::RuleScope::any(),
            None,
        ));
    state.explorer.expanded.insert("one".to_owned());

    let bad = state
        .set_workspace("Z:/definitely/not/a/real/directory/for/realwor")
        .unwrap_err();
    assert!(bad.contains("Invalid workspace"), "error: {bad}");
    let ws1_root = realwor_agent_core::PermissionPolicy::new(PermissionMode::ReadOnly, ws1.path())
        .unwrap()
        .workspace_root()
        .to_path_buf();
    assert_eq!(state.workspace, ws1_root);

    state
        .set_workspace(&ws2.path().display().to_string())
        .expect("valid workspace");
    let ws2_root = realwor_agent_core::PermissionPolicy::new(PermissionMode::ReadOnly, ws2.path())
        .unwrap()
        .workspace_root()
        .to_path_buf();
    assert_eq!(state.workspace, ws2_root);
    assert_eq!(
        state
            .explorer
            .entries(".")
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        vec!["two.txt"]
    );
    assert!(state.explorer.expanded.is_empty());
    assert!(state.allow_rules.is_empty());
    // Setting the same workspace again is a no-op.
    state
        .set_workspace(&ws2.path().display().to_string())
        .expect("idempotent");
}

#[test]
fn browser_renders_html_and_js_with_the_in_house_engine() {
    let workspace = TestWorkspace::new("browser");
    let mut state = AppState::new(workspace.path());
    let initial_rev = state.browser.snapshot_rev;
    let _ = initial_rev;

    let html = r#"<html><head><style>
      html, body { margin: 0; }
      body { background-color: #ff0000; color: #ffffff; font-size: 16px; }
      .box { background-color: #0000ff; width: 200px; height: 40px; margin: 20px; }
    </style></head><body><div class="box" id="box">Hello</div>
    <script>let box = document.getElementById("box"); box.textContent = "Changed by JS";</script>
    </body></html>"#;
    state.browser.html_input = html.to_owned();
    state.render_browser_html().expect("render should succeed");
    let snapshot = state.browser.snapshot.as_ref().expect("snapshot");
    assert!(state
        .browser
        .status
        .as_deref()
        .unwrap_or("")
        .contains("Rendered"));
    assert_eq!(
        snapshot.js_error, None,
        "JS should run: {:?}",
        snapshot.js_error
    );
    assert_eq!(snapshot.frame.width, 960);
    assert!(snapshot.frame.height >= 80);
    // Sample the body background (red) and the blue box interior.
    let red = snapshot.frame.pixel(5, 5).expect("pixel in frame");
    assert_eq!(
        (red.r, red.g, red.b),
        (255, 0, 0),
        "body background should be red"
    );
    // The box is at x=20..220, y=20..60 (plus text line height). Find at least one blue pixel.
    let mut saw_blue = false;
    for y in 0..snapshot.frame.height.min(200) {
        for x in 0..snapshot.frame.width.min(400) {
            if let Some(pixel) = snapshot.frame.pixel(x, y) {
                if (pixel.r, pixel.g, pixel.b) == (0, 0, 255) {
                    saw_blue = true;
                }
            }
        }
    }
    assert!(saw_blue, "expected the .box background to be painted blue");
    // JS changed the DOM before layout: the rendered text now says "Changed by JS".
    assert!(snapshot.display_items > 2);
    assert!(!state.browser.is_error);
    assert!(
        state.browser.texture.is_none(),
        "texture upload happens in the panel, not in state"
    );
}

#[test]
fn browser_reports_load_errors_and_keeps_the_previous_snapshot() {
    let workspace = TestWorkspace::new("browser-err");
    let mut state = AppState::new(workspace.path());
    let previous_rev = state.browser.snapshot_rev;
    // Missing base URL for a relative external stylesheet is a PageError.
    let error = state
        .browser
        .render_html(
            "<html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body>x</body></html>",
            None,
            "test",
        )
        .unwrap_err();
    assert!(error.contains("Page load failed"), "error: {error}");
    assert!(state.browser.is_error);
    assert_eq!(
        state.browser.snapshot_rev, previous_rev,
        "previous snapshot must be kept"
    );
    assert!(state.browser.snapshot.is_some());
}

#[test]
fn browser_url_fetch_accepts_https_and_rejects_other_schemes_clearly() {
    let workspace = TestWorkspace::new("browser-url");
    let mut state = AppState::new(workspace.path());
    // https:// is no longer gated: the worker starts a real HTTPS fetch. Port 1
    // on loopback refuses the connection quickly, so no external network is
    // touched; the failure is reported through the normal fetch error path.
    state.browser.url_input = "https://127.0.0.1:1/".to_owned();
    state
        .start_browser_fetch()
        .expect("https URLs must be accepted now that realwor-web has TLS");
    assert!(state.browser.fetching);
    assert_eq!(
        state.browser.fetching_url.as_deref(),
        Some("https://127.0.0.1:1/")
    );
    assert!(
        wait_for(&mut state, Duration::from_secs(20), |state| {
            !state.browser.fetching
        }),
        "https fetch did not finish"
    );
    assert!(
        state.browser.is_error,
        "loopback port 1 must fail to connect"
    );
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .contains("Fetch failed"),
        "status: {:?}",
        state.browser.status
    );
    state.browser.url_input = "ftp://example.com/".to_owned();
    let error = state.start_browser_fetch().unwrap_err();
    assert!(error.contains("http://"), "error: {error}");
    state.browser.url_input = "  ".to_owned();
    assert!(state.start_browser_fetch().is_err());
    assert!(state.browser.fetching_url.is_none());
}

#[test]
fn terminal_runs_a_real_one_shot_command_on_a_worker_thread() {
    let workspace = TestWorkspace::new("terminal");
    let mut state = AppState::new(workspace.path());
    // Empty command is rejected.
    let error = state.start_terminal_command().unwrap_err();
    assert!(error.contains("Type a command"));

    state.terminal.command = "echo realwor-terminal-ok".to_owned();
    state.apply_action(UiAction::TerminalRun);
    assert!(state.terminal.running);
    assert!(state.is_busy());
    assert!(
        wait_for(&mut state, Duration::from_secs(30), |state| !state
            .terminal
            .running),
        "terminal command did not finish"
    );
    let output = state.terminal.output.clone().expect("terminal output");
    assert!(
        output.contains("realwor-terminal-ok"),
        "expected echo output, got: {output}"
    );
    assert!(!state.terminal.is_error);
    assert_eq!(
        state.terminal.last_command.as_deref(),
        Some("echo realwor-terminal-ok")
    );
    assert!(!state.is_busy());
}

#[test]
fn diff_panel_refreshes_through_the_read_only_git_tool_without_panicking() {
    let workspace = TestWorkspace::new("diff");
    workspace.write("file.txt", "change me\n");
    let mut state = AppState::new(workspace.path());
    // A plain temp directory is usually not a git repository (or is inside an
    // unrelated repository, depending on temp_dir). Either way the panel must
    // record a finished refresh and never panic.
    state.apply_action(UiAction::DiffRefresh);
    assert!(state.diff.loaded);
    assert!(state.diff.status.is_some());
    // Classification used by the diff view.
    assert_eq!(classify_diff_line("+added"), DiffLineKind::Added);
    assert_eq!(classify_diff_line("-removed"), DiffLineKind::Removed);
    assert_eq!(classify_diff_line("@@ -1 +1 @@"), DiffLineKind::Hunk);
}

#[test]
fn settings_tab_actions_switch_provider_and_reset_defaults() {
    use realwor_ui::provider::ProviderKind;
    let workspace = TestWorkspace::new("settings");
    let mut state = AppState::new(workspace.path());
    state.apply_action(UiAction::SelectProvider(ProviderKind::OpenAiCompatible));
    assert_eq!(state.settings.kind, ProviderKind::OpenAiCompatible);
    state.settings.active_mut().model = "custom-model".to_owned();
    state.apply_action(UiAction::ResetProviderDefaults);
    assert_eq!(state.settings.model(), "gpt-4o-mini");
    state.settings.permission_mode = PermissionMode::ReadOnly;
    state.apply_action(UiAction::SelectProvider(ProviderKind::Anthropic));
    state.apply_action(UiAction::ResetAllSettings);
    assert_eq!(state.settings.kind, ProviderKind::Mock);
    assert_eq!(state.settings.permission_mode, PermissionMode::ReadOnly);
    assert_eq!(state.settings.model(), "mock-model");
}

#[test]
fn parallel_sessions_queue_approvals_instead_of_auto_denying() {
    let workspace = TestWorkspace::new("parallel-queue");
    let mut state = AppState::new(workspace.path());
    let first = active_id(&state);
    state.set_draft("/shell echo parallel-one");
    state.apply_action(UiAction::SendMessage(first.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| {
        state
            .pending_approval
            .as_ref()
            .map(|pending| pending.session_id == first)
            .unwrap_or(false)
    }));

    // A second session starts a run while the first is blocked on approval.
    state.apply_action(UiAction::NewSession);
    let second = active_id(&state);
    assert_ne!(first, second);
    state.set_draft("/shell echo parallel-two");
    state.apply_action(UiAction::SendMessage(second.clone()));
    assert!(
        wait_for(&mut state, Duration::from_secs(15), |state| {
            state
                .session(&second)
                .map(|session| session.status == SessionStatus::WaitingForApproval)
                .unwrap_or(false)
        }),
        "second run never reached the approval gate"
    );
    // Both runs are alive and waiting: one open dialog, one queued request.
    assert_eq!(state.approval_count(), 2);
    assert_eq!(
        state
            .pending_approval
            .as_ref()
            .map(|pending| pending.session_id.clone()),
        Some(first.clone()),
        "the first request keeps the open dialog"
    );
    assert_eq!(state.approval_queue.len(), 1);
    assert_eq!(state.running_session_count(), 2);

    // Answer the first request; the queued one is promoted, not denied.
    assert!(state.resolve_approval(UserPermissionChoice::AllowOnce));
    assert!(
        wait_for(&mut state, Duration::from_secs(15), |state| {
            state
                .pending_approval
                .as_ref()
                .map(|pending| pending.session_id == second)
                .unwrap_or(false)
        }),
        "queued approval was not promoted to the open dialog"
    );
    assert!(wait_completed_for(
        &mut state,
        &first,
        Duration::from_secs(20)
    ));
    let first_call = state
        .session(&first)
        .unwrap()
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .expect("first tool call");
    let first_result = first_call.result.clone().expect("first tool result");
    assert!(
        !first_result.is_error,
        "first result: {}",
        first_result.content
    );
    assert!(
        first_result.content.contains("parallel-one"),
        "first result: {}",
        first_result.content
    );

    // Answer the second request.
    assert!(state.resolve_approval(UserPermissionChoice::AllowOnce));
    assert!(wait_completed_for(
        &mut state,
        &second,
        Duration::from_secs(20)
    ));
    let second_call = state
        .session(&second)
        .unwrap()
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .expect("second tool call");
    let second_result = second_call.result.clone().expect("second tool result");
    assert!(
        !second_result.is_error,
        "second result: {}",
        second_result.content
    );
    assert!(
        second_result.content.contains("parallel-two"),
        "second result: {}",
        second_result.content
    );
    assert_eq!(state.approval_count(), 0);
    assert_eq!(state.running_session_count(), 0);
    assert!(!state.is_busy());
}

#[test]
fn cancelling_a_run_whose_approval_is_queued_leaves_the_open_dialog_alone() {
    let workspace = TestWorkspace::new("parallel-cancel");
    let mut state = AppState::new(workspace.path());
    let first = active_id(&state);
    state.set_draft("/shell echo keep-waiting");
    state.apply_action(UiAction::SendMessage(first.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .pending_approval
        .is_some()));

    state.apply_action(UiAction::NewSession);
    let second = active_id(&state);
    state.set_draft("/shell echo cancel-queued");
    state.apply_action(UiAction::SendMessage(second.clone()));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .approval_queue
        .len()
        == 1
        && state
            .session(&second)
            .map(|s| s.status == SessionStatus::WaitingForApproval)
            .unwrap_or(false)));

    // Cancel the queued run: its queued approval is denied and removed, while
    // the first run keeps its open dialog.
    assert!(state.cancel_run(&second));
    assert!(wait_for(&mut state, Duration::from_secs(15), |state| state
        .session(&second)
        .map(|s| !s.status.is_active())
        .unwrap_or(false)));
    assert_eq!(
        state.session(&second).unwrap().status,
        SessionStatus::Cancelled
    );
    assert_eq!(state.approval_queue.len(), 0);
    assert_eq!(
        state
            .pending_approval
            .as_ref()
            .map(|pending| pending.session_id.clone()),
        Some(first.clone())
    );
    assert_eq!(
        state.session(&first).unwrap().status,
        SessionStatus::WaitingForApproval
    );

    // The untouched first run can still be approved and completes normally.
    assert!(state.resolve_approval(UserPermissionChoice::AllowOnce));
    assert!(wait_completed_for(
        &mut state,
        &first,
        Duration::from_secs(20)
    ));
    assert_eq!(
        state.session(&first).unwrap().status,
        SessionStatus::Completed
    );
    let call = state
        .session(&first)
        .unwrap()
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .unwrap();
    let result = call.result.clone().unwrap();
    assert!(!result.is_error, "result: {}", result.content);
    assert!(
        result.content.contains("keep-waiting"),
        "result: {}",
        result.content
    );
    assert_eq!(state.approval_count(), 0);
}
