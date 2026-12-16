//! Restart-style persistence tests for the desktop UI.
//!
//! Each test opens `AppState::open` against a temporary data directory under
//! `apps/desktop/target/realwor-ui-persistence-tests`, drives real mock-provider
//! runs (real runtime, real tools, real redb store), drops the state and reopens
//! it to prove that sessions, transcripts, runs, event streams and settings
//! survive a process-style restart. Data directories are unique per test and
//! removed best-effort on drop.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use realwor_agent_core::{
    AgentEvent, EventStore, PermissionMode, PermissionPolicy, RunStatus, SessionId, SessionStore,
};
use realwor_store::RedbStore;
use realwor_ui::provider::ProviderKind;
use realwor_ui::state::{AppState, SessionStatus, TabKind, TimelineItem, UiAction};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temporary directory under `apps/desktop/target`.
struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let counter = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/realwor-ui-persistence-tests");
        fs::create_dir_all(&base).expect("create persistence test base dir");
        let path = base.join(format!("{name}-{}-{counter}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("create persistence test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Create (if needed) and return a subdirectory.
    fn child(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::create_dir_all(&path).expect("create test subdirectory");
        path
    }
}

impl Drop for TestDir {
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

fn wait_completed_for(state: &mut AppState, session_id: &SessionId, timeout: Duration) -> bool {
    wait_for(state, timeout, |state| {
        state
            .session(session_id)
            .map(|session| {
                // `RunFinished` arrives as the last live event before the
                // worker reports the terminal outcome; last_run_summary is set
                // only once that RunCompleted message has been applied, so
                // waiting for it avoids dropping state while the worker still
                // owns its store handle.
                !session.status.is_active()
                    && session.active_run.is_none()
                    && session.last_run_summary.is_some()
            })
            .unwrap_or(false)
    })
}

fn workspace_root(path: &Path) -> PathBuf {
    PermissionPolicy::new(PermissionMode::ReadOnly, path)
        .expect("valid workspace")
        .workspace_root()
        .to_path_buf()
}

// ---------------------------------------------------------------------------
// Sessions / transcripts / runs / events
// ---------------------------------------------------------------------------

#[test]
fn restart_reopen_restores_sessions_transcripts_runs_and_event_timelines() {
    let root = TestDir::new("restart-history");
    let data_dir = root.child("data");
    let ws = root.child("workspace");
    fs::write(ws.join("hello.txt"), "hi\n").expect("write workspace file");

    let first_prompt = "Hello persisted history";
    let second_prompt = "/list";
    let (s1, s2);
    {
        let mut state = AppState::open(&data_dir, Some(ws.clone())).expect("open persistent state");
        assert!(state.is_persistent());
        assert_eq!(state.data_dir(), Some(data_dir.as_path()));
        assert_eq!(
            state.store_path(),
            Some(data_dir.join("realwor.redb").as_path())
        );
        assert_eq!(
            state.settings_path(),
            Some(data_dir.join("settings.json").as_path())
        );
        assert!(data_dir.join("realwor.redb").is_file());
        assert!(data_dir.join("settings.json").is_file());
        assert_eq!(state.sessions.len(), 1);
        assert_eq!(state.sessions[0].short, "s1");

        s1 = state.active_session_id().expect("active session");
        state.set_draft(first_prompt);
        state.apply_action(UiAction::SendMessage(s1.clone()));
        assert!(
            wait_completed_for(&mut state, &s1, Duration::from_secs(20)),
            "first run did not finish"
        );

        // A second session with /list exercises tool calls/results in the
        // persisted transcript and event stream.
        state.apply_action(UiAction::NewSession);
        s2 = state.active_session_id().expect("second active session");
        assert_ne!(s1, s2);
        state.set_draft(second_prompt);
        state.apply_action(UiAction::SendMessage(s2.clone()));
        assert!(
            wait_completed_for(&mut state, &s2, Duration::from_secs(20)),
            "second run did not finish"
        );

        let first = state.session(&s1).expect("first session");
        assert_eq!(first.messages.len(), 2);
        assert_eq!(first.status, SessionStatus::Completed);
        assert_eq!(first.run_counter, 1);
        assert!(first.usage.total_tokens() > 0);
        let second = state.session(&s2).expect("second session");
        assert_eq!(
            second.messages.len(),
            4,
            "status={:?} last_error={:?} timeline={:?} runs={:?}",
            second.status,
            second.last_error,
            second.timeline,
            second.run_counter
        );
        assert_eq!(second.status, SessionStatus::Completed);
        assert!(second.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::ToolCall(call) if call.name == "list_dir"
        )));
        assert!(
            state.persistence_error.is_none(),
            "unexpected persistence error: {:?}",
            state.persistence_error
        );
    }

    // The database is durable: a fresh handle opened directly with realwor-store
    // sees sessions, messages, runs and event sequences.
    {
        let store =
            RedbStore::open(data_dir.join("realwor.redb")).expect("reopen redb store directly");
        let sessions = store.list_sessions().expect("list sessions");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].id, s1);
        assert_eq!(sessions[1].id, s2);

        let first_messages = store.list_messages(&s1).expect("list messages");
        assert_eq!(first_messages.len(), 2);
        assert!(first_messages[0].text_content().contains(first_prompt));
        assert!(first_messages[1].text_content().contains("MockProvider"));

        let first_runs = store.list_runs(&s1).expect("list runs");
        assert_eq!(first_runs.len(), 1);
        assert_eq!(first_runs[0].status, RunStatus::Completed);
        assert_eq!(first_runs[0].session_id, s1);
        assert!(first_runs[0].usage.total_tokens() > 0);

        let events = store.list_events(&first_runs[0].id).expect("list events");
        assert!(events.len() >= 4, "events: {events:?}");
        assert!(matches!(
            events.first().expect("first event").event,
            AgentEvent::RunStarted { .. }
        ));
        assert!(matches!(
            events.last().expect("last event").event,
            AgentEvent::RunFinished {
                status: RunStatus::Completed,
                ..
            }
        ));
        let seqs: Vec<u64> = events.iter().map(|record| record.seq).collect();
        assert_eq!(seqs, (1..=events.len() as u64).collect::<Vec<_>>());
        assert!(events.iter().any(|record| matches!(
            &record.event,
            AgentEvent::TextDelta { delta, .. } if !delta.is_empty()
        )));

        let second_messages = store.list_messages(&s2).expect("list messages s2");
        assert_eq!(second_messages.len(), 4);
        assert!(second_messages.iter().any(|message| message
            .content
            .iter()
            .any(|block| matches!(block, realwor_agent_core::Content::ToolResult { .. }))));
        let second_runs = store.list_runs(&s2).expect("list runs s2");
        assert_eq!(second_runs.len(), 1);
        let second_events = store
            .list_events(&second_runs[0].id)
            .expect("list events s2");
        assert!(second_events.iter().any(|record| matches!(
            &record.event,
            AgentEvent::ToolCall { name, .. } if name == "list_dir"
        )));
        assert!(second_events
            .iter()
            .any(|record| matches!(&record.event, AgentEvent::ToolResult { .. })));
    }

    // Restart-style reopen through the UI constructor (no workspace override).
    {
        let mut state = AppState::open(&data_dir, None).expect("reopen persistent state");
        assert_eq!(state.sessions.len(), 2, "both sessions must be restored");
        assert_eq!(state.sessions[0].id, s1);
        assert_eq!(state.sessions[1].id, s2);
        assert_eq!(state.sessions[0].short, "s1");
        assert_eq!(state.sessions[1].short, "s2");
        assert_eq!(state.sessions[0].title, first_prompt);
        assert_eq!(state.sessions[1].title, second_prompt);
        assert_eq!(
            state.active_session_id(),
            Some(s2.clone()),
            "the newest session is selected after reopen"
        );
        assert_eq!(state.tabs.len(), 3);
        assert_eq!(
            state.active_tab().map(|tab| tab.kind.clone()),
            Some(TabKind::Chat {
                session_id: s2.clone()
            })
        );
        assert!(state.tabs.iter().any(|tab| tab.kind == TabKind::Browser));
        assert!(state.tabs.iter().any(|tab| tab.kind == TabKind::Settings));

        // The first session's timeline was rebuilt from its persisted events.
        let first = state.session(&s1).expect("restored first session");
        assert_eq!(first.status, SessionStatus::Completed);
        assert_eq!(first.messages.len(), 2);
        assert_eq!(first.run_counter, 1);
        assert!(first.usage.total_tokens() > 0);
        assert!(first.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::UserMessage { text, .. } if text == first_prompt
        )));
        assert!(first
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::RunStarted { .. })));
        assert!(first.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::AssistantText {
                text,
                streaming: false,
                ..
            } if text.contains("MockProvider")
        )));
        assert!(first.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::RunFinished {
                status: RunStatus::Completed,
                ..
            }
        )));
        // Streaming flags are never restored as still-streaming.
        assert!(first.timeline.iter().all(|item| !matches!(
            item,
            TimelineItem::AssistantText {
                streaming: true,
                ..
            }
        )));

        // The second session restored its tool call with the result attached.
        let second = state.session(&s2).expect("restored second session");
        assert_eq!(second.status, SessionStatus::Completed);
        assert_eq!(second.messages.len(), 4);
        let call = second
            .timeline
            .iter()
            .find_map(|item| match item {
                TimelineItem::ToolCall(call) => Some(call),
                _ => None,
            })
            .expect("restored tool call");
        assert_eq!(call.name, "list_dir");
        let result = call.result.as_ref().expect("restored tool result");
        assert!(!result.is_error, "result: {}", result.content);
        assert!(
            result.content.contains("hello.txt"),
            "result: {}",
            result.content
        );

        // run_counter was restored: the next run in s1 continues at r2 and the
        // new transcript is appended and persisted as usual.
        state.select_session(&s1);
        state.set_draft("After restart");
        state.apply_action(UiAction::SendMessage(s1.clone()));
        assert!(
            wait_for(&mut state, Duration::from_secs(20), |state| {
                state
                    .session(&s1)
                    .map(|session| {
                        session.run_counter == 2
                            && session.messages.len() == 4
                            && !session.status.is_active()
                            && session.active_run.is_none()
                    })
                    .unwrap_or(false)
            }),
            "run after restart did not finish"
        );
        let first = state.session(&s1).expect("first session after new run");
        assert_eq!(first.run_counter, 2);
        assert_eq!(first.messages.len(), 4);
        assert!(first.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::RunStarted { run_id, .. } if run_id.as_str() == "run_s1_r2"
        )));

        // The next new session uses the next short handle.
        state.apply_action(UiAction::NewSession);
        assert_eq!(
            state.sessions.last().expect("new session").short,
            "s3",
            "short handles must not collide with restored sessions"
        );
        assert_eq!(state.sessions.len(), 3);
    }

    // A second restart keeps the third session and the second run.
    {
        let state = AppState::open(&data_dir, None).expect("reopen after second run");
        assert_eq!(state.sessions.len(), 3);
        assert_eq!(state.sessions[2].short, "s3");
        let first = state.session(&s1).expect("s1");
        assert_eq!(first.messages.len(), 4);
        assert_eq!(first.run_counter, 2);
    }
}

// ---------------------------------------------------------------------------
// Settings / workspace / API keys
// ---------------------------------------------------------------------------

#[test]
fn restart_reopen_restores_settings_and_workspace_without_api_keys() {
    let root = TestDir::new("restart-settings");
    let data_dir = root.child("data");
    let ws1 = root.child("workspace-one");
    let ws2 = root.child("workspace-two");
    fs::write(ws2.join("marker.txt"), "two").expect("write marker");

    let anthropic_base = "https://anthropic.persist.test";
    let anthropic_model = "claude-persist-test";
    let secret = "sk-persist-test-secret-123";
    let saved_workspace;
    {
        let mut state =
            AppState::open(&data_dir, Some(ws1.clone())).expect("open persistent state");
        // Provider selection through the action layer saves immediately.
        state.apply_action(UiAction::SelectProvider(ProviderKind::Anthropic));
        state.settings.anthropic.base_url = anthropic_base.to_owned();
        state.settings.anthropic.model = anthropic_model.to_owned();
        state.settings.anthropic.api_key = secret.to_owned();
        state.settings.openai.model = "gpt-persist-test".to_owned();
        state.settings.permission_mode = PermissionMode::ReadOnly;
        // Direct field edits are flushed by the app every frame; emulate that.
        assert!(
            state.save_settings_if_changed(),
            "changed settings should be written"
        );
        assert!(
            !state.save_settings_if_changed(),
            "unchanged settings must not rewrite the file"
        );
        // Workspace changes save too.
        state
            .set_workspace(&ws2.display().to_string())
            .expect("set workspace");
        assert!(
            state.persistence_error.is_none(),
            "persistence error: {:?}",
            state.persistence_error
        );
        saved_workspace = state.workspace.clone();

        let raw = fs::read_to_string(data_dir.join("settings.json")).expect("settings file");
        assert!(
            !raw.contains(secret),
            "API key leaked into settings.json: {raw}"
        );
        assert!(
            !raw.contains("api_key"),
            "settings.json has a key field: {raw}"
        );
        let value: serde_json::Value = serde_json::from_str(&raw).expect("settings JSON");
        assert_eq!(value["version"], 1);
        assert_eq!(value["provider"], "anthropic");
        assert_eq!(value["permission_mode"], "read_only");
        assert_eq!(value["endpoints"]["anthropic"]["base_url"], anthropic_base);
        assert_eq!(value["endpoints"]["anthropic"]["model"], anthropic_model);
        assert_eq!(value["endpoints"]["openai"]["model"], "gpt-persist-test");
        assert_eq!(value["endpoints"]["ollama"]["model"], "llama3.2");
        assert!(value["endpoints"]["anthropic"].get("api_key").is_none());
        assert_eq!(value["workspace"], saved_workspace.display().to_string());
        assert_eq!(saved_workspace, workspace_root(&ws2));
    }

    // Restart: no workspace override -> saved workspace, provider and
    // permission mode come back; API keys are empty because they are never
    // read from disk.
    {
        let state = AppState::open(&data_dir, None).expect("reopen persistent state");
        assert_eq!(state.settings.kind, ProviderKind::Anthropic);
        assert_eq!(state.settings.anthropic.base_url, anthropic_base);
        assert_eq!(state.settings.anthropic.model, anthropic_model);
        assert_eq!(state.settings.openai.model, "gpt-persist-test");
        assert_eq!(state.settings.permission_mode, PermissionMode::ReadOnly);
        assert!(
            state.settings.anthropic.api_key.is_empty(),
            "API keys are memory-only"
        );
        assert!(state.settings.openai.api_key.is_empty());
        assert_eq!(state.workspace, saved_workspace);
        assert_eq!(state.workspace_input, saved_workspace.display().to_string());
        let entries: Vec<&str> = state
            .explorer
            .entries(".")
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(
            entries,
            vec!["marker.txt"],
            "explorer uses the saved workspace"
        );
        // A fresh session in this run must have persisted settings untouched
        // (no API key writes).
        let raw = fs::read_to_string(data_dir.join("settings.json")).unwrap();
        assert!(!raw.contains(secret));
    }

    // A CLI-style workspace override wins over the saved workspace and is
    // saved for the next launch.
    {
        let state =
            AppState::open(&data_dir, Some(ws1.clone())).expect("reopen with workspace override");
        assert_eq!(state.workspace, workspace_root(&ws1));
        assert_eq!(state.settings.kind, ProviderKind::Anthropic);
        assert_eq!(state.settings.anthropic.model, anthropic_model);
        let raw = fs::read_to_string(data_dir.join("settings.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            value["workspace"],
            workspace_root(&ws1).display().to_string()
        );
    }

    // Resetting provider settings through the action layer also persists.
    {
        let mut state = AppState::open(&data_dir, None).expect("reopen for reset");
        assert_eq!(state.workspace, workspace_root(&ws1));
        state.apply_action(UiAction::ResetAllSettings);
        assert_eq!(state.settings.kind, ProviderKind::Mock);
        assert_eq!(state.settings.permission_mode, PermissionMode::ReadOnly);
        let raw = fs::read_to_string(data_dir.join("settings.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["provider"], "mock");
        assert_eq!(
            value["endpoints"]["anthropic"]["model"],
            "claude-sonnet-4-5"
        );
    }
    {
        let state = AppState::open(&data_dir, None).expect("reopen after reset");
        assert_eq!(state.settings.kind, ProviderKind::Mock);
        assert_eq!(state.settings.model(), "mock-model");
        assert_eq!(state.settings.permission_mode, PermissionMode::ReadOnly);
    }
}

// ---------------------------------------------------------------------------
// Session deletion / tabs
// ---------------------------------------------------------------------------

#[test]
fn deleting_a_session_removes_its_stored_history_and_chat_tabs_across_restart() {
    let root = TestDir::new("delete-session");
    let data_dir = root.child("data");
    let ws = root.child("workspace");

    let (keep_id, delete_id);
    {
        let mut state = AppState::open(&data_dir, Some(ws.clone())).expect("open persistent state");
        keep_id = state.active_session_id().expect("first session");
        state.set_draft("keep this session");
        state.apply_action(UiAction::SendMessage(keep_id.clone()));
        assert!(wait_completed_for(
            &mut state,
            &keep_id,
            Duration::from_secs(20)
        ));

        state.apply_action(UiAction::NewSession);
        delete_id = state.active_session_id().expect("second session");
        state.set_draft("delete this session");
        state.apply_action(UiAction::SendMessage(delete_id.clone()));
        assert!(wait_completed_for(
            &mut state,
            &delete_id,
            Duration::from_secs(20)
        ));

        assert_eq!(
            state
                .tabs
                .iter()
                .filter(|tab| matches!(tab.kind, TabKind::Chat { .. }))
                .count(),
            2
        );
        // Delete the active session (second). Its chat tab closes, the browser
        // and settings tabs stay, and the first session becomes active.
        state.apply_action(UiAction::DeleteSession(delete_id.clone()));
        assert_eq!(state.sessions.len(), 1);
        assert_eq!(state.active_session_id(), Some(keep_id.clone()));
        assert!(!state.tabs.iter().any(|tab| matches!(
            &tab.kind,
            TabKind::Chat { session_id } if session_id == &delete_id
        )));
        assert_eq!(
            state
                .tabs
                .iter()
                .filter(|tab| matches!(tab.kind, TabKind::Chat { .. }))
                .count(),
            1
        );
        assert!(state.tabs.iter().any(|tab| tab.kind == TabKind::Browser));
        assert!(state.tabs.iter().any(|tab| tab.kind == TabKind::Settings));

        // Deleting an already-deleted session is a harmless warning.
        state.apply_action(UiAction::DeleteSession(delete_id.clone()));
        assert_eq!(state.sessions.len(), 1);
        assert!(
            state.persistence_error.is_none(),
            "persistence error: {:?}",
            state.persistence_error
        );
    }

    // The store delete cascaded to runs, messages and events.
    {
        let store = RedbStore::open(data_dir.join("realwor.redb")).expect("reopen store");
        assert_eq!(store.list_sessions().unwrap().len(), 1);
        assert_eq!(store.get_session(&delete_id).unwrap(), None);
        assert!(store.list_messages(&delete_id).unwrap().is_empty());
        assert!(store.list_runs(&delete_id).unwrap().is_empty());
        assert!(store.list_runs(&keep_id).unwrap().len() == 1);
        assert!(store.list_messages(&keep_id).unwrap().len() >= 2);
        assert!(
            store
                .list_events(&realwor_agent_core::RunId::from("run_s2_r1"))
                .unwrap()
                .is_empty(),
            "events of the deleted session's run must be removed by the cascade"
        );
    }

    {
        let state = AppState::open(&data_dir, None).expect("reopen after delete");
        assert_eq!(state.sessions.len(), 1);
        assert_eq!(state.sessions[0].id, keep_id);
        assert_eq!(state.active_session_id(), Some(keep_id.clone()));
        assert_eq!(
            state
                .tabs
                .iter()
                .filter(|tab| matches!(tab.kind, TabKind::Chat { .. }))
                .count(),
            1
        );
        let kept = state.session(&keep_id).expect("kept session");
        assert_eq!(kept.messages.len(), 2);
        assert!(kept.timeline.iter().any(|item| matches!(
            item,
            TimelineItem::UserMessage { text, .. } if text == "keep this session"
        )));
    }
}

#[test]
fn deleting_the_last_session_leaves_no_session_and_restart_creates_a_fresh_one() {
    let root = TestDir::new("delete-last");
    let data_dir = root.child("data");
    let ws = root.child("workspace");
    let deleted_id;
    {
        let mut state = AppState::open(&data_dir, Some(ws.clone())).expect("open");
        deleted_id = state.active_session_id().expect("session");
        state.apply_action(UiAction::DeleteSession(deleted_id.clone()));
        assert!(state.sessions.is_empty());
        assert!(state.active_session().is_none());
        assert!(!state
            .tabs
            .iter()
            .any(|tab| matches!(tab.kind, TabKind::Chat { .. })));
        assert!(state.tabs.iter().any(|tab| tab.kind == TabKind::Settings));
    }
    let state = AppState::open(&data_dir, None).expect("reopen");
    assert_eq!(
        state.sessions.len(),
        1,
        "an empty store starts a fresh session"
    );
    assert_ne!(state.sessions[0].id, deleted_id);
    assert_eq!(state.sessions[0].short, "s1");
}

#[test]
fn a_session_with_a_run_in_flight_cannot_be_deleted_until_the_run_is_cancelled() {
    let root = TestDir::new("delete-running");
    let data_dir = root.child("data");
    let ws = root.child("workspace");
    let mut state = AppState::open(&data_dir, Some(ws)).expect("open");
    let id = state.active_session_id().expect("session");
    state.set_draft("/shell echo keep-me");
    state.apply_action(UiAction::SendMessage(id.clone()));
    assert!(
        wait_for(&mut state, Duration::from_secs(20), |state| {
            state.pending_approval.is_some()
        }),
        "approval dialog never appeared"
    );

    let error = state
        .delete_session(&id)
        .expect_err("a running session must not be deleted");
    assert!(error.contains("Cancel the run"), "error: {error}");
    assert_eq!(state.sessions.len(), 1);
    assert!(state.tabs.iter().any(|tab| matches!(
        &tab.kind,
        TabKind::Chat { session_id } if session_id == &id
    )));

    state.apply_action(UiAction::CancelRun(id.clone()));
    assert!(
        wait_completed_for(&mut state, &id, Duration::from_secs(20)),
        "cancelled run did not finish"
    );
    state.apply_action(UiAction::DeleteSession(id.clone()));
    assert!(state.sessions.is_empty());
    assert!(!state
        .tabs
        .iter()
        .any(|tab| matches!(tab.kind, TabKind::Chat { .. })));
}

// ---------------------------------------------------------------------------
// History search
// ---------------------------------------------------------------------------

#[test]
fn history_search_finds_persisted_messages_after_restart_and_in_memory() {
    let root = TestDir::new("search");
    let data_dir = root.child("data");
    let ws = root.child("workspace");
    let needle = "persistence-search-needle";
    let prompt = format!("please find {needle}");
    let session_id;
    {
        let mut state = AppState::open(&data_dir, Some(ws.clone())).expect("open");
        session_id = state.active_session_id().expect("session");
        state.set_draft(&prompt);
        state.apply_action(UiAction::SendMessage(session_id.clone()));
        assert!(wait_completed_for(
            &mut state,
            &session_id,
            Duration::from_secs(20)
        ));

        // In-memory mode search over the loaded transcript.
        state.history_query = needle.to_uppercase();
        state.refresh_history_search();
        assert!(
            state
                .history_hits
                .iter()
                .any(|hit| hit.session_id == session_id && hit.text_content().contains(needle)),
            "hits: {:?}",
            state.history_hits
        );
        state.history_query.clear();
        state.refresh_history_search();
        assert!(state.history_hits.is_empty());
    }
    {
        let mut state = AppState::open(&data_dir, None).expect("reopen");
        // Durable search goes through RedbStore's linear scan across sessions.
        state.history_query = needle.to_uppercase();
        state.refresh_history_search();
        assert!(
            state
                .history_hits
                .iter()
                .any(|hit| hit.session_id == session_id && hit.text_content().contains(needle)),
            "restored hits: {:?}",
            state.history_hits
        );
        assert!(state.persistence_error.is_none());
        state.history_query = "no-such-message-needle-xyz".to_owned();
        state.refresh_history_search();
        assert!(state.history_hits.is_empty());
    }

    // The same search works in the in-memory constructor (session transcripts).
    {
        let mut state = AppState::new(&ws);
        let id = state.active_session_id().expect("session");
        state.set_draft("in-memory-search-token");
        state.apply_action(UiAction::SendMessage(id.clone()));
        assert!(wait_completed_for(&mut state, &id, Duration::from_secs(20)));
        state.history_query = "IN-MEMORY-SEARCH-TOKEN".to_owned();
        state.refresh_history_search();
        assert!(
            state
                .history_hits
                .iter()
                .any(|hit| hit.session_id == id
                    && hit.text_content().contains("in-memory-search-token")),
            "hits: {:?}",
            state.history_hits
        );
    }
}

// ---------------------------------------------------------------------------
// Open errors and corrupt settings
// ---------------------------------------------------------------------------

#[test]
fn open_reports_data_directory_store_and_settings_problems_clearly() {
    let root = TestDir::new("open-errors");

    // A file where the data directory should be.
    let file = root.path().join("not-a-directory");
    fs::write(&file, b"x").expect("write blocker file");
    let error = AppState::open(&file, None)
        .err()
        .expect("a file is not a data directory");
    assert!(error.contains("data directory"), "error: {error}");

    // A corrupt redb database file.
    let corrupt_data = root.child("corrupt-store");
    fs::write(corrupt_data.join("realwor.redb"), b"not a redb database")
        .expect("write corrupt store");
    let error = AppState::open(&corrupt_data, None)
        .err()
        .expect("corrupt store must fail");
    assert!(
        error.contains("session store") && error.contains("realwor.redb"),
        "error: {error}"
    );
    assert!(error.contains("opening store"), "error: {error}");

    // A corrupt settings file is a warning, not a startup failure: defaults are
    // used and the file is left untouched until something changes.
    let bad_settings = root.child("bad-settings");
    fs::write(bad_settings.join("settings.json"), "{ not json").expect("write bad settings");
    let ws = root.child("workspace");
    let state = AppState::open(&bad_settings, Some(ws.clone())).expect("open with bad settings");
    assert!(
        state.status.text.contains("settings"),
        "status should mention the settings file: {}",
        state.status.text
    );
    assert_eq!(state.settings.kind, ProviderKind::Mock);
    assert_eq!(state.workspace, workspace_root(&ws));
    assert!(state.sessions.len() == 1);
    let raw = fs::read_to_string(bad_settings.join("settings.json")).expect("read settings");
    assert_eq!(
        raw, "{ not json",
        "corrupt settings must not be overwritten on open"
    );
    drop(state);

    // Changing a setting repairs (replaces) the corrupt file.
    let mut state = AppState::open(&bad_settings, Some(ws)).expect("reopen with bad settings");
    state.apply_action(UiAction::SelectProvider(ProviderKind::Ollama));
    drop(state);
    let raw = fs::read_to_string(bad_settings.join("settings.json")).expect("read settings");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("repaired settings JSON");
    assert_eq!(value["provider"], "ollama");
}

// ---------------------------------------------------------------------------
// Real app view
// ---------------------------------------------------------------------------

#[test]
fn real_app_renders_restored_session_timeline_after_restart() {
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;
    use realwor_ui::RealworApp;

    let root = TestDir::new("view-restore");
    let data_dir = root.child("data");
    let ws = root.child("workspace");
    let prompt = "restored-view-prompt";
    {
        let mut state = AppState::open(&data_dir, Some(ws)).expect("open");
        let id = state.active_session_id().expect("session");
        state.set_draft(prompt);
        state.apply_action(UiAction::SendMessage(id.clone()));
        assert!(wait_completed_for(&mut state, &id, Duration::from_secs(20)));
    }

    {
        let state = AppState::open(&data_dir, None).expect("reopen");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1440.0, 900.0))
            .with_max_steps(120)
            .allow_missing_glyphs()
            .build_eframe(move |_cc| RealworApp::from_state(state));
        harness.run();
        // Sidebar shows the restored session title and the chat tab is open on
        // the restored session; the user message from the persisted transcript
        // is rendered in the timeline.
        harness.get_by_label("Chat · restored-view-prompt");
        // The assistant card header (timeline) is rendered from the replayed
        // persisted events.
        harness.get_by_label("Assistant");
        let app = harness.state().state();
        assert!(app.is_persistent());
        assert_eq!(app.sessions.len(), 1);
        let session = app.active_session().expect("restored active session");
        assert_eq!(session.status, SessionStatus::Completed);
        assert!(session
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::AssistantText { .. })));
    }
}
