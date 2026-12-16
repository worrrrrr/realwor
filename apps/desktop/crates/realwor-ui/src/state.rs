//! Application state and commands for the Realwor desktop shell.
//!
//! This module has no drawing code. It owns sessions, tabs, the chat timeline,
//! approval state, workspace panel models and the channel to worker threads.
//! The egui panels in [`crate::panels`] read it and record [`UiAction`]s, which
//! [`AppState::apply_action`] turns into real state transitions. Everything
//! here is testable without a window or GPU.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use realwor_agent_core::{
    now_unix_millis, AgentEvent, AskReason, CancellationToken, Content, EventRecord, EventStore,
    Message, MessageId, PermissionDecision, PermissionMode, PermissionPolicy, PermissionRequest,
    PermissionRequestId, PermissionRule, PermissionTarget, Role, Run, RunId, RunStatus, Session,
    SessionId, SessionStore, ToolCallId, Usage, UserPermissionChoice,
};
use realwor_runtime::RunOutcome;
use realwor_terminal::{PtyConfig, TerminalSize};
use realwor_web::{LoadedPage, NavigationRequest, Url};

use crate::agent::{
    allow_rule_for_request, spawn_browser_navigation, spawn_run, spawn_shell, spawn_update_check,
    spawn_update_download, BackendMessage, BrowserFetchTarget, RunRequest,
};
use crate::diff_review::{side_label, DiffScope, DiffSide, DiffState};
use crate::plugins::PluginsState;
use crate::provider::{ProviderKind, ProviderSettings};
use crate::storage::{SettingsFile, Storage};
use crate::terminal::{TerminalEvent, TerminalPhase, TerminalRuntime};
use crate::update::UpdateState;
pub use crate::workspace::TerminalMode;
use crate::workspace::{
    BrowserNavigationKind, BrowserState, EditorBuffer, FileTreeState, PendingBrowserNavigation,
    TerminalState, BROWSER_MAX_AUTO_NAVIGATIONS,
};

/// Application title shown in the top bar and window title.
pub const APP_NAME: &str = "Realwor";

/// Session metadata keys used to persist UI-only session state next to the
/// canonical [`Session`] record (the store keeps `Session.metadata` free-form).
const META_SHORT: &str = "ui.short";
const META_AUTO_TITLE: &str = "ui.auto_title";
const META_RUN_COUNTER: &str = "ui.run_counter";
const META_LAST_RUN_SUMMARY: &str = "ui.last_run_summary";

/// Maximum number of history search hits returned (matches the store's own
/// [`realwor_store::DEFAULT_SEARCH_LIMIT`]).
pub const HISTORY_SEARCH_LIMIT: usize = 50;

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------

/// Unique tab identifier (UI-local).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabKind {
    /// Chat / timeline for one session.
    Chat {
        /// Session shown by the tab.
        session_id: SessionId,
    },
    /// Browser tab backed by the realwor-web engine.
    Browser,
    /// Text editor for one workspace file.
    Editor {
        /// Workspace-relative file path.
        path: String,
    },
    /// Git diff review/apply/revert view.
    Diff,
    /// Terminal panel (interactive PTY by default; one-shot runner as a
    /// secondary mode). One Terminal tab exists at a time.
    Terminal,
    /// Workspace file tree.
    Files,
    /// Provider, model and permission settings.
    Settings,
}

impl TabKind {
    /// Base title used when the tab is created.
    pub fn title(&self, session_title: Option<&str>) -> String {
        match self {
            Self::Chat { .. } => format!("Chat · {}", session_title.unwrap_or("Session")),
            Self::Browser => "Browser".to_owned(),
            Self::Editor { path } => {
                let name = path.rsplit('/').next().unwrap_or(path.as_str());
                format!("Editor · {name}")
            }
            Self::Diff => "Diff".to_owned(),
            Self::Terminal => "Terminal".to_owned(),
            Self::Files => "Files".to_owned(),
            Self::Settings => "Settings".to_owned(),
        }
    }
}

/// One open tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    /// Stable tab id.
    pub id: TabId,
    /// What the tab shows.
    pub kind: TabKind,
    /// Visible tab-strip label.
    pub title: String,
}

// ---------------------------------------------------------------------------
// Sessions and timeline
// ---------------------------------------------------------------------------

/// Coarse UI status of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    /// No run has started yet (or the session was just created).
    Idle,
    /// A run is executing.
    Running,
    /// A run is blocked on the approval dialog.
    WaitingForApproval,
    /// The last run completed.
    Completed,
    /// The last run was cancelled.
    Cancelled,
    /// The last run failed.
    Failed,
}

impl SessionStatus {
    /// Short label used by badges.
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::WaitingForApproval => "Awaiting approval",
            Self::Completed => "Completed",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Failed",
        }
    }

    /// Whether the session has work in flight.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::WaitingForApproval)
    }
}

/// Status of one tool call in the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolCallStatus {
    /// Announced by the model, no result yet.
    Running,
    /// Result arrived without error.
    Ok,
    /// Result arrived with `is_error`.
    Error,
}

/// A tool call shown in the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCallView {
    /// Run that requested the call.
    pub run_id: Option<RunId>,
    /// Call id shared with the tool result.
    pub call_id: ToolCallId,
    /// Tool name.
    pub name: String,
    /// Complete JSON arguments.
    pub arguments: serde_json::Value,
    /// Result content and error flag, once received.
    pub result: Option<ToolResultView>,
}

/// Tool result attached to a [`ToolCallView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResultView {
    /// Text returned by the tool / runtime.
    pub content: String,
    /// Whether the call failed in-band (or was denied / never ran).
    pub is_error: bool,
}

impl ToolCallView {
    /// Current status of the call.
    pub fn status(&self) -> ToolCallStatus {
        match &self.result {
            None => ToolCallStatus::Running,
            Some(result) if result.is_error => ToolCallStatus::Error,
            Some(_) => ToolCallStatus::Ok,
        }
    }
}

/// A permission request shown in the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionView {
    /// Runtime request id shared with the matching resolution event.
    pub request_id: PermissionRequestId,
    /// The permission request.
    pub request: PermissionRequest,
    /// Final decision, once the runtime reported one.
    pub decision: Option<PermissionDecision>,
    /// The user's choice when a user answered.
    pub choice: Option<UserPermissionChoice>,
    /// True while the modal is waiting for the user's answer.
    pub awaiting_user: bool,
}

/// One row of the chat timeline. Rendered from real runtime events; nothing
/// here is fabricated by the UI.
#[derive(Clone, Debug, PartialEq)]
pub enum TimelineItem {
    /// A user message that was sent.
    UserMessage {
        /// Message text.
        text: String,
        /// Timestamp (ms since UNIX epoch).
        at_ms: u64,
    },
    /// An assistant text block (grows as `TextDelta` events arrive).
    AssistantText {
        /// Assistant message id assigned by the runtime.
        message_id: MessageId,
        /// Accumulated text.
        text: String,
        /// True while deltas are still expected for this message.
        streaming: bool,
        /// Timestamp of the first delta.
        at_ms: u64,
    },
    /// A tool call with optional result.
    ToolCall(ToolCallView),
    /// A permission request with optional resolution.
    Permission(PermissionView),
    /// A run started divider.
    RunStarted {
        /// Run id.
        run_id: RunId,
        /// Model id requested for the run.
        model: Option<String>,
        /// Timestamp.
        at_ms: u64,
    },
    /// A run finished divider.
    RunFinished {
        /// Run id.
        run_id: RunId,
        /// Terminal status reported by the runtime.
        status: RunStatus,
        /// Accumulated usage.
        usage: Usage,
        /// Error text, if the run failed.
        error: Option<String>,
        /// Timestamp.
        at_ms: u64,
    },
    /// A runtime error event.
    Error {
        /// Error message.
        message: String,
        /// Whether the runtime marked the error fatal.
        fatal: bool,
        /// Timestamp.
        at_ms: u64,
    },
    /// A UI notice (e.g. an unmatched event).
    Notice {
        /// Notice text.
        text: String,
        /// Timestamp.
        at_ms: u64,
    },
}

/// Handle to the run currently executing in a session.
#[derive(Clone, Debug)]
pub struct ActiveRun {
    /// Run id.
    pub run_id: RunId,
    /// Shared cancellation token passed to the runtime.
    pub cancellation: CancellationToken,
    /// When the run was started.
    pub started_at_ms: u64,
}

/// UI state of one agent session.
#[derive(Clone, Debug)]
pub struct SessionView {
    /// Session id.
    pub id: SessionId,
    /// Short display handle (`s1`, `s2`, ...) used for run ids and small labels.
    pub short: String,
    /// Session title (auto-derived from the first user message).
    pub title: String,
    /// Created timestamp.
    pub created_at_ms: u64,
    /// Canonical transcript handed to the runtime (agent-core [`Message`]s).
    pub messages: Vec<Message>,
    /// Timeline rows for the chat panel.
    pub timeline: Vec<TimelineItem>,
    /// Coarse status for badges and the composer.
    pub status: SessionStatus,
    /// Run currently in flight, if any.
    pub active_run: Option<ActiveRun>,
    /// Runs started in this session (used to derive run ids).
    pub run_counter: u64,
    /// Usage reported by the runtime for the last finished run.
    pub usage: Usage,
    /// Composer text.
    pub draft: String,
    /// Most recent error message.
    pub last_error: Option<String>,
    /// Whether the title should still be derived from the first user message.
    pub auto_title: bool,
    /// Summary of the last run (`N step(s), M tool call(s), T token(s)`).
    pub last_run_summary: Option<String>,
}

impl SessionView {
    fn new(id: SessionId, short: String, now: u64) -> Self {
        Self {
            id,
            short,
            title: "New session".to_owned(),
            created_at_ms: now,
            messages: Vec::new(),
            timeline: Vec::new(),
            status: SessionStatus::Idle,
            active_run: None,
            run_counter: 0,
            usage: Usage::default(),
            draft: String::new(),
            last_error: None,
            auto_title: true,
            last_run_summary: None,
        }
    }

    /// Whether this session has a run in flight.
    pub fn is_running(&self) -> bool {
        self.active_run.is_some()
    }

    fn mark_streaming_done(&mut self) {
        for item in &mut self.timeline {
            if let TimelineItem::AssistantText { streaming, .. } = item {
                *streaming = false;
            }
        }
    }

    /// Apply one live runtime event to the timeline.
    pub fn apply_event(&mut self, event: &AgentEvent, now: u64) {
        match event {
            AgentEvent::RunStarted { run_id, model, .. } => {
                self.status = SessionStatus::Running;
                self.timeline.push(TimelineItem::RunStarted {
                    run_id: run_id.clone(),
                    model: model.clone(),
                    at_ms: now,
                });
            }
            AgentEvent::TextDelta {
                message_id, delta, ..
            } => {
                let target = self.timeline.iter_mut().rev().find_map(|item| match item {
                    TimelineItem::AssistantText {
                        message_id: id,
                        text,
                        streaming,
                        ..
                    } if id == message_id => Some((text, streaming)),
                    _ => None,
                });
                match target {
                    Some((text, streaming)) => {
                        text.push_str(delta);
                        *streaming = true;
                    }
                    None => self.timeline.push(TimelineItem::AssistantText {
                        message_id: message_id.clone(),
                        text: delta.clone(),
                        streaming: true,
                        at_ms: now,
                    }),
                }
            }
            AgentEvent::ToolCall {
                run_id,
                call_id,
                name,
                arguments,
            } => {
                self.mark_streaming_done();
                self.timeline.push(TimelineItem::ToolCall(ToolCallView {
                    run_id: Some(run_id.clone()),
                    call_id: call_id.clone(),
                    name: name.clone(),
                    arguments: arguments.clone(),
                    result: None,
                }));
            }
            AgentEvent::ToolResult {
                call_id,
                content,
                is_error,
                ..
            } => {
                let mut attached = false;
                for item in self.timeline.iter_mut().rev() {
                    if let TimelineItem::ToolCall(call) = item {
                        if &call.call_id == call_id && call.result.is_none() {
                            call.result = Some(ToolResultView {
                                content: content.clone(),
                                is_error: *is_error,
                            });
                            attached = true;
                            break;
                        }
                    }
                }
                if !attached {
                    self.timeline.push(TimelineItem::Notice {
                        text: format!("Unmatched tool result for {call_id}: {content}"),
                        at_ms: now,
                    });
                }
            }
            AgentEvent::PermissionRequested {
                run_id,
                request_id,
                request,
            } => {
                self.timeline.push(TimelineItem::Permission(PermissionView {
                    request_id: request_id.clone(),
                    request: request.clone(),
                    decision: None,
                    choice: None,
                    awaiting_user: false,
                }));
                if self.active_run.as_ref().map(|run| &run.run_id) == Some(run_id) {
                    self.status = SessionStatus::WaitingForApproval;
                }
            }
            AgentEvent::PermissionResolved {
                request_id,
                decision,
                choice,
                ..
            } => {
                let target = self.timeline.iter_mut().rev().find_map(|item| match item {
                    TimelineItem::Permission(view) if &view.request_id == request_id => Some(view),
                    _ => None,
                });
                if let Some(view) = target {
                    view.decision = Some(decision.clone());
                    view.choice = choice.clone();
                    view.awaiting_user = false;
                }
                if self.status == SessionStatus::WaitingForApproval {
                    self.status = SessionStatus::Running;
                }
            }
            AgentEvent::Error { message, fatal, .. } => {
                self.last_error = Some(message.clone());
                self.timeline.push(TimelineItem::Error {
                    message: message.clone(),
                    fatal: *fatal,
                    at_ms: now,
                });
            }
            AgentEvent::RunFinished {
                run_id,
                status,
                usage,
                error,
                ..
            } => {
                self.mark_streaming_done();
                self.usage = *usage;
                self.status = match status {
                    RunStatus::Completed => SessionStatus::Completed,
                    RunStatus::Cancelled => SessionStatus::Cancelled,
                    RunStatus::Failed => SessionStatus::Failed,
                    _ => self.status,
                };
                self.active_run = None;
                if let Some(error) = error {
                    self.last_error = Some(error.clone());
                }
                self.timeline.push(TimelineItem::RunFinished {
                    run_id: run_id.clone(),
                    status: status.clone(),
                    usage: *usage,
                    error: error.clone(),
                    at_ms: now,
                });
            }
        }
    }

    /// Mark the pending permission item matching a run/tool call as waiting
    /// for the user and return its request id.
    fn begin_approval(
        &mut self,
        run_id: &RunId,
        tool_call_id: Option<&ToolCallId>,
        request: &PermissionRequest,
    ) -> Option<PermissionRequestId> {
        let mut found = None;
        for item in self.timeline.iter_mut().rev() {
            if let TimelineItem::Permission(view) = item {
                if view.decision.is_none()
                    && !view.awaiting_user
                    && view.request.run_id.as_ref() == Some(run_id)
                    && view.request.tool_call_id.as_ref() == tool_call_id
                    && view.request.capability == request.capability
                {
                    view.awaiting_user = true;
                    found = Some(view.request_id.clone());
                    break;
                }
            }
        }
        if found.is_some() {
            self.status = SessionStatus::WaitingForApproval;
        }
        found
    }
}

fn title_from_prompt(text: &str) -> String {
    let first_line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let collapsed = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return "New session".to_owned();
    }
    let mut title = String::new();
    for ch in collapsed.chars() {
        if title.chars().count() >= 44 {
            title.push('…');
            break;
        }
        title.push(ch);
    }
    title
}

// ---------------------------------------------------------------------------
// Approval dialog state
// ---------------------------------------------------------------------------

/// The approval currently shown in the modal dialog.
pub struct PendingApproval {
    /// Session containing the run.
    pub session_id: SessionId,
    /// Run waiting for approval.
    pub run_id: RunId,
    /// Matching runtime request id, when the `PermissionRequested` event was
    /// already applied (it is sent before the handler blocks, so this is
    /// normally `Some`).
    pub request_id: Option<PermissionRequestId>,
    /// The request shown to the user.
    pub request: PermissionRequest,
    /// Oneshot channel the run worker is blocked on.
    pub responder: Sender<UserPermissionChoice>,
}

impl std::fmt::Debug for PendingApproval {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PendingApproval")
            .field("session_id", &self.session_id)
            .field("run_id", &self.run_id)
            .field("request_id", &self.request_id)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Status line
// ---------------------------------------------------------------------------

/// Tone of the status-bar message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    /// Neutral information.
    Info,
    /// A successful operation.
    Success,
    /// A warning / cancellation.
    Warn,
    /// An error.
    Error,
}

/// Status-bar message.
#[derive(Clone, Debug)]
pub struct StatusMessage {
    /// Tone.
    pub kind: StatusKind,
    /// Text.
    pub text: String,
    /// Timestamp.
    pub at_ms: u64,
}

impl StatusMessage {
    /// Create an info message.
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            kind: StatusKind::Info,
            text: text.into(),
            at_ms: now_unix_millis(),
        }
    }
}

// ---------------------------------------------------------------------------
// UI actions
// ---------------------------------------------------------------------------

/// Declarative UI action collected by panels and applied after layout.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    /// Create a session and open its chat tab.
    NewSession,
    /// Delete a session, its stored history and its chat tabs.
    DeleteSession(SessionId),
    /// Focus a session in the sidebar and open its chat tab.
    SelectSession(SessionId),
    /// Open (or focus) the chat tab of a session without changing activation
    /// semantics beyond selecting it.
    OpenChat(SessionId),
    /// Activate an open tab.
    ActivateTab(TabId),
    /// Close a tab.
    CloseTab(TabId),
    /// Open (or focus) a tab.
    OpenTab(TabKind),
    /// Open a file in an editor tab.
    OpenEditor(String),
    /// Send the composer draft of a session.
    SendMessage(SessionId),
    /// Cancel the run of a session.
    CancelRun(SessionId),
    /// Answer the pending approval dialog.
    ResolveApproval(UserPermissionChoice),
    /// Apply the workspace path typed into the sidebar field.
    OpenWorkspace,
    /// Expand/collapse a directory in the file tree.
    ToggleDir(String),
    /// Reload the file tree from disk.
    RefreshExplorer,
    /// Collapse all directories.
    CollapseExplorer,
    /// Save an editor buffer.
    EditorSave(TabId),
    /// Reload an editor buffer from disk.
    EditorReload(TabId),
    /// Save an editor tab after the unsaved-changes prompt, then close it.
    EditorSaveAndClose(TabId),
    /// Close an editor tab after the unsaved-changes prompt, discarding edits.
    EditorCloseDiscard(TabId),
    /// Dismiss the unsaved-changes prompt and keep the editor tab open.
    EditorCloseCancel,
    /// Refresh the git diff panel.
    DiffRefresh,
    /// Switch the diff source (working tree or staged index) and refresh.
    DiffSetScope(DiffScope),
    /// Add a review comment anchored to a file / diff side / line
    /// (`line == 0` is a file-level comment).
    DiffAddComment {
        /// Workspace-relative file path.
        path: String,
        /// Diff side the comment is anchored to.
        side: DiffSide,
        /// 1-based line on that side, or 0 for the whole file.
        line: u32,
        /// Comment text.
        text: String,
    },
    /// Replace the text of a review comment.
    DiffEditComment {
        /// Comment id.
        id: u64,
        /// New text.
        text: String,
    },
    /// Delete a review comment.
    DiffDeleteComment(u64),
    /// Mark a review comment resolved.
    DiffResolveComment(u64),
    /// Apply one reviewed file patch (`Some(path)`) or every applicable patch
    /// (`None`) to the workspace after SHA-256 base/result validation.
    DiffApply {
        /// Target path, or `None` for every applicable file.
        path: Option<String>,
    },
    /// Revert one applied file patch (`Some(path)`) or every applied patch
    /// (`None`) in the workspace after SHA-256 result/base validation.
    DiffRevert {
        /// Target path, or `None` for every applied file.
        path: Option<String>,
    },
    /// Forget a retained (previously reverted) patch without touching the
    /// workspace.
    DiffForget(String),
    /// Run the legacy one-shot terminal command on a worker thread.
    TerminalRun,
    /// Start the interactive PTY terminal if it is idle.
    TerminalStart {
        /// Initial rows.
        rows: u16,
        /// Initial columns.
        cols: u16,
    },
    /// Close the current interactive session and start a fresh shell.
    TerminalRestart {
        /// Rows for the new session.
        rows: u16,
        /// Columns for the new session.
        cols: u16,
    },
    /// Ask the interactive terminal child to terminate.
    TerminalKill,
    /// Close the interactive terminal session (its tab stays open).
    TerminalClose,
    /// Switch the Terminal tab between interactive PTY and the one-shot runner.
    TerminalMode(TerminalMode),
    /// Render the HTML editor input with realwor-web.
    BrowserRenderHtml,
    /// Fetch and render the URL input over HTTP or HTTPS (the realwor-web
    /// HTTP client, with TLS for `https://` URLs).
    BrowserFetchUrl,
    /// Go back one entry in the Browser tab's session history.
    BrowserBack,
    /// Go forward one entry in the Browser tab's session history.
    BrowserForward,
    /// Reload the current Browser page (URL fetch or inline HTML).
    BrowserReload,
    /// Go to the built-in home page (the sample page) in the Browser tab.
    BrowserHome,
    /// Dispatch a host `click` on a DOM node in the current page (a link from
    /// the links list or a form control). Navigation requests queued by the
    /// click are followed; otherwise the frame is re-rendered from the DOM.
    BrowserClickNode(usize),
    /// Set a form control's value from the Form controls panel.
    BrowserSetControlValue {
        /// DOM node id of the control.
        node: usize,
        /// New value.
        value: String,
    },
    /// Select the provider kind for the next run.
    SelectProvider(ProviderKind),
    /// Reset the selected provider kind's endpoint to defaults.
    ResetProviderDefaults,
    /// Reset all provider endpoints (permission mode is kept).
    ResetAllSettings,
    /// Reload the installed plugin list from `<data-dir>/plugins`.
    RefreshPlugins,
    /// Install the plugin from the source directory typed in the Plugins
    /// section, using the current allow-unsigned / replace options.
    InstallPlugin,
    /// Persist an installed plugin's enabled flag in `registry.json`.
    SetPluginEnabled {
        /// Registry plugin id.
        plugin_id: String,
        /// New enabled state.
        enabled: bool,
    },
    /// Uninstall a plugin from the registry.
    RemovePlugin(String),
    /// Validate and add the trusted Ed25519 signing key typed into the Plugins
    /// trusted-key fields. Persisted in `settings.json`.
    AddTrustedPluginKey,
    /// Remove a configured trusted signing key (persisted in `settings.json`).
    RemoveTrustedPluginKey(String),
    /// Execute the selected enabled plugin with the JSON input on a worker
    /// thread. Installing or enabling a plugin never triggers this.
    RunPlugin,
    /// Check the persisted update manifest URL for a newer version.
    CheckForUpdates,
    /// Download and SHA-256-verify the available update asset.
    DownloadUpdate,
    /// Stage the verified download under the data directory. The running
    /// executable is never replaced by this action.
    StageUpdate,
    /// Discard a staged update from the data directory.
    DiscardStagedUpdate,
}

// ---------------------------------------------------------------------------
// App state
// ---------------------------------------------------------------------------

/// Root application state.
pub struct AppState {
    /// Canonical workspace root (or the raw path when invalid).
    pub workspace: PathBuf,
    /// Sidebar text field holding the workspace path.
    pub workspace_input: String,
    /// Sessions, in sidebar order.
    pub sessions: Vec<SessionView>,
    /// Index of the selected session in [`Self::sessions`].
    pub active_session: usize,
    /// Open tabs, in strip order.
    pub tabs: Vec<Tab>,
    /// Active tab.
    pub active_tab: Option<TabId>,
    next_tab_id: u64,
    next_session_seq: u64,
    /// Provider / model / permission settings.
    pub settings: ProviderSettings,
    /// Plugin manager backed by `<data-dir>/plugins` (unavailable in memory).
    pub plugins: PluginsState,
    /// Update check / download / stage state (Settings → Updates).
    pub update: UpdateState,
    /// Workspace explorer state.
    pub explorer: FileTreeState,
    /// Browser tab state.
    pub browser: BrowserState,
    /// Editor buffers keyed by editor tab id.
    pub editors: BTreeMap<TabId, EditorBuffer>,
    /// Editor tab waiting in the "unsaved changes" close prompt, if any.
    pub pending_editor_close: Option<TabId>,
    /// Diff panel state.
    pub diff: DiffState,
    /// Terminal panel state (mode selection and the legacy one-shot runner).
    pub terminal: TerminalState,
    /// Interactive PTY runtime for the Terminal tab. At most one PTY session is
    /// live; it is closed when the Terminal tab closes or the app is dropped.
    pub terminal_runtime: TerminalRuntime,
    /// Approval dialog state.
    pub pending_approval: Option<PendingApproval>,
    /// Approval requests from other runs waiting for their turn behind the
    /// open dialog (FIFO). Parallel sessions can therefore each pause on
    /// approval without any request being auto-denied.
    pub approval_queue: VecDeque<PendingApproval>,
    /// Latest status-bar message.
    pub status: StatusMessage,
    /// "Allow always" rules remembered for later runs in this app session.
    pub allow_rules: Vec<PermissionRule>,
    tx: Sender<BackendMessage>,
    rx: Receiver<BackendMessage>,
    /// Durable storage when the app was opened with a data directory.
    persistence: Option<Storage>,
    /// JSON last written to `settings.json`, used to save only on change.
    last_saved_settings: Option<String>,
    /// Most recent persistence failure, if any (shown in Settings and the
    /// status bar).
    pub persistence_error: Option<String>,
    /// Counter incremented on every persistence failure so command handlers can
    /// tell that the status bar must keep showing the error after their own
    /// status message.
    persistence_failures: u64,
    /// Sidebar history-search input.
    pub history_query: String,
    /// Hits for [`Self::history_query`], recomputed by
    /// [`Self::refresh_history_search`].
    pub history_hits: Vec<Message>,
    last_search_query: String,
}

impl AppState {
    /// Create the state for a workspace, load the explorer, render the sample
    /// browser page and open the initial Chat, Browser and Settings tabs.
    ///
    /// This is the **in-memory** constructor: nothing is read from or written
    /// to disk (used by tests and embedding). The desktop binary uses
    /// [`AppState::open`] with a per-user data directory.
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        let requested = workspace.into();
        let (workspace_path, workspace_error) = resolve_workspace(&requested);
        let mut state = Self::base_state(
            workspace_path,
            requested.display().to_string(),
            ProviderSettings::default(),
            None,
        );
        state.finish_startup();
        state.new_session();
        state.open_tab(TabKind::Browser);
        state.open_tab(TabKind::Settings);
        state.focus_chat_tab();
        state.set_status(
            StatusKind::Info,
            "Ready. Sessions are in memory; pick a provider in Settings.",
        );
        if let Some(error) = workspace_error {
            state.set_status(StatusKind::Error, error);
        }
        state
    }

    /// Open (or create) durable state in `data_dir`.
    ///
    /// * `<data_dir>/realwor.redb` is opened with `realwor-store`; existing
    ///   sessions, transcript messages, runs and per-run event streams are
    ///   loaded and their timelines are rebuilt from the stored events (with a
    ///   transcript fallback when a run has no events).
    /// * `<data_dir>/settings.json` restores provider kind, endpoints, model,
    ///   permission mode, workspace and the update manifest URL. API keys are
    ///   never read from or written to disk.
    /// * `<data_dir>/plugins` is opened as the managed plugin registry and
    ///   `<data_dir>/updates` is checked for a previously staged update; neither
    ///   runs plugin code or replaces the executable.
    /// * `workspace_override` (the `--workspace` flag) wins over the saved
    ///   workspace; without it the saved workspace is used, else the current
    ///   directory.
    ///
    /// Errors opening/reading the data directory, store or history are
    /// returned with the path and must be surfaced by the caller (the desktop
    /// binary prints them and exits non-zero).
    pub fn open(
        data_dir: impl AsRef<Path>,
        workspace_override: Option<PathBuf>,
    ) -> Result<Self, String> {
        let storage = Storage::open(data_dir)?;
        let (settings, mut settings_warning, saved_workspace, saved_update_url, saved_trusted_keys) =
            match storage.load_settings() {
                Ok(Some(file)) => {
                    let mut settings = ProviderSettings::default();
                    file.apply_to(&mut settings);
                    let saved_workspace = file.workspace_path();
                    let saved_update_url = file.update_manifest_url().map(str::to_owned);
                    let saved_trusted_keys = file.plugin_trusted_keys.clone();
                    (
                        settings,
                        None,
                        saved_workspace,
                        saved_update_url,
                        saved_trusted_keys,
                    )
                }
                Ok(None) => (
                    ProviderSettings::default(),
                    None,
                    None,
                    None,
                    BTreeMap::new(),
                ),
                Err(error) => (
                    ProviderSettings::default(),
                    Some(error),
                    None,
                    None,
                    BTreeMap::new(),
                ),
            };
        let requested = match workspace_override {
            Some(workspace) => workspace,
            None => saved_workspace.unwrap_or_else(current_dir_or_dot),
        };
        let (workspace_path, workspace_error) = resolve_workspace(&requested);
        let workspace_input = requested.display().to_string();
        let mut state = Self::base_state(
            workspace_path,
            workspace_input,
            settings,
            Some(storage.clone()),
        );
        // Restore the persisted update manifest URL before settings.json is
        // (re)written below. It is not a secret and is the only updater setting.
        state.update.manifest_url = saved_update_url.unwrap_or_default();
        // True when settings.json itself was unreadable/corrupt (as opposed to
        // only containing invalid trusted-key entries).
        let settings_corrupt = settings_warning.is_some();
        // Restore trusted plugin signing public keys. Invalid entries are
        // ignored (fail-closed: they never enter the trust store) and reported
        // as a warning instead of failing the whole open.
        let rejected_keys = state.plugins.load_trusted_keys(&saved_trusted_keys);
        if !rejected_keys.is_empty() {
            let message = format!(
                "settings.json has invalid trusted plugin signing key entries ({}); they are ignored until the file is rewritten.",
                rejected_keys.join("; ")
            );
            settings_warning = Some(match settings_warning {
                Some(previous) => format!("{previous} {message}"),
                None => message,
            });
        }
        state.finish_startup();
        let restored = state.load_durable_history(&storage)?;
        if restored == 0 {
            let failures_before = state.persistence_failures;
            state.new_session();
            if state.persistence_failures != failures_before {
                return Err(state.persistence_error.clone().unwrap_or_else(|| {
                    "could not persist the first session in the store".to_owned()
                }));
            }
        } else {
            state.active_session = state.sessions.len() - 1;
            let active_id = state.sessions[state.active_session].id.clone();
            state.open_tab(TabKind::Chat {
                session_id: active_id,
            });
        }
        state.open_tab(TabKind::Browser);
        state.open_tab(TabKind::Settings);
        state.focus_chat_tab();

        // Write settings.json so it exists and reflects the workspace in use
        // (including a CLI override). A corrupt file is not overwritten until
        // the user actually changes a setting.
        let json = SettingsFile::from_settings_with_plugins(
            &state.settings,
            &state.workspace,
            Some(&state.update.manifest_url),
            state.plugins.trusted_keys(),
        )
        .to_json()?;
        if settings_warning.is_none() {
            storage.save_settings(&json).map_err(|error| {
                format!(
                    "could not write settings file in {}: {error}",
                    storage.data_dir().display()
                )
            })?;
        }
        state.last_saved_settings = Some(json);

        let ready = if restored == 0 {
            format!(
                "Ready. New session. Data directory: {}",
                storage.data_dir().display()
            )
        } else {
            format!(
                "Ready. Restored {restored} session(s) from {}.",
                storage.data_dir().display()
            )
        };
        state.set_status(StatusKind::Info, ready);
        if let Some(warning) = settings_warning.take() {
            let suffix = if settings_corrupt {
                " Using defaults; the file is left on disk untouched until a setting changes."
            } else {
                " The file is left on disk untouched until a setting changes."
            };
            state.set_status(StatusKind::Warn, format!("{warning}{suffix}"));
        }
        if let Some(error) = workspace_error {
            state.set_status(StatusKind::Error, error);
        }
        Ok(state)
    }

    fn base_state(
        workspace: PathBuf,
        workspace_input: String,
        settings: ProviderSettings,
        persistence: Option<Storage>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let data_dir = persistence
            .as_ref()
            .map(|storage| storage.data_dir().to_path_buf());
        let mut plugins = match &data_dir {
            Some(dir) => PluginsState::open(dir),
            None => PluginsState::in_memory(),
        };
        plugins.set_workspace_root(workspace.clone());
        let update = match &data_dir {
            Some(dir) => UpdateState::open(dir),
            None => UpdateState::default(),
        };
        Self {
            workspace,
            workspace_input,
            sessions: Vec::new(),
            active_session: 0,
            tabs: Vec::new(),
            active_tab: None,
            next_tab_id: 1,
            next_session_seq: 1,
            settings,
            plugins,
            update,
            explorer: FileTreeState::default(),
            browser: BrowserState::default(),
            editors: BTreeMap::new(),
            pending_editor_close: None,
            diff: DiffState::default(),
            terminal: TerminalState::default(),
            terminal_runtime: TerminalRuntime::new(),
            pending_approval: None,
            approval_queue: VecDeque::new(),
            status: StatusMessage::info("Ready."),
            allow_rules: Vec::new(),
            tx,
            rx,
            persistence,
            last_saved_settings: None,
            persistence_error: None,
            persistence_failures: 0,
            history_query: String::new(),
            history_hits: Vec::new(),
            last_search_query: String::new(),
        }
    }

    fn finish_startup(&mut self) {
        self.explorer.reload(&self.workspace);
        let _ = self.browser.render_sample();
    }

    /// Land on the conversation tab of the selected session.
    fn focus_chat_tab(&mut self) {
        let active_id = self.active_session_id();
        let target = self
            .tabs
            .iter()
            .find(|tab| match &tab.kind {
                TabKind::Chat { session_id } => Some(session_id) == active_id.as_ref(),
                _ => false,
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|tab| matches!(tab.kind, TabKind::Chat { .. }))
            })
            .map(|tab| tab.id);
        if target.is_some() {
            self.active_tab = target;
        }
    }

    fn load_durable_history(&mut self, storage: &Storage) -> Result<usize, String> {
        let sessions = storage.store.list_sessions().map_err(|error| {
            format!(
                "could not read sessions from {}: {error}",
                storage.store_path().display()
            )
        })?;
        if sessions.is_empty() {
            return Ok(0);
        }
        let mut views = Vec::with_capacity(sessions.len());
        let mut used_shorts: BTreeSet<String> = BTreeSet::new();
        let mut next_short = 1u64;
        for session in sessions {
            let messages = storage.store.list_messages(&session.id).map_err(|error| {
                format!(
                    "could not read messages for session {}: {error}",
                    session.id.as_str()
                )
            })?;
            let runs = storage.store.list_runs(&session.id).map_err(|error| {
                format!(
                    "could not read runs for session {}: {error}",
                    session.id.as_str()
                )
            })?;
            let mut events = Vec::with_capacity(runs.len());
            for run in &runs {
                events.push(storage.store.list_events(&run.id).map_err(|error| {
                    format!("could not read events for run {}: {error}", run.id.as_str())
                })?);
            }
            views.push(restore_session_view(
                session,
                messages,
                runs,
                events,
                &mut next_short,
                &mut used_shorts,
            ));
        }
        self.sessions = views;
        self.next_session_seq = next_short;
        Ok(self.sessions.len())
    }

    /// The data directory this state is persisted to, if any.
    pub fn data_dir(&self) -> Option<&Path> {
        self.persistence.as_ref().map(|storage| storage.data_dir())
    }

    /// Path of the redb store, if this state is persistent.
    pub fn store_path(&self) -> Option<&Path> {
        self.persistence
            .as_ref()
            .map(|storage| storage.store_path())
    }

    /// Path of the JSON settings file, if this state is persistent.
    pub fn settings_path(&self) -> Option<&Path> {
        self.persistence
            .as_ref()
            .map(|storage| storage.settings_path())
    }

    /// Whether durable storage is enabled (opened with a data directory).
    pub fn is_persistent(&self) -> bool {
        self.persistence.is_some()
    }

    /// Short label for the status bar: `persistent` or `in-memory`.
    pub fn persistence_label(&self) -> &'static str {
        if self.is_persistent() {
            "persistent"
        } else {
            "in-memory"
        }
    }

    /// Replace the status-bar message.
    pub fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status = StatusMessage {
            kind,
            text: text.into(),
            at_ms: now_unix_millis(),
        };
    }

    // -- persistence ------------------------------------------------------

    fn record_persistence_error(&mut self, context: &str, error: impl std::fmt::Display) -> String {
        let message = format!("Could not save {context}: {error}");
        self.persistence_error = Some(message.clone());
        self.persistence_failures = self.persistence_failures.wrapping_add(1);
        self.set_status(StatusKind::Error, message.clone());
        message
    }

    /// Keep a persistence error visible even when the command that hit it also
    /// set an informational status message.
    fn report_persistence_status(&mut self, failures_before: u64) {
        if self.persistence_failures != failures_before {
            if let Some(message) = self.persistence_error.clone() {
                self.set_status(StatusKind::Error, message);
            }
        }
    }

    /// Upsert one UI session as a store [`Session`] record.
    fn persist_session(&self, index: usize) -> Result<(), String> {
        let Some(mut storage) = self.persistence.clone() else {
            return Ok(());
        };
        let Some(view) = self.sessions.get(index) else {
            return Ok(());
        };
        let record = session_record(view, &self.workspace);
        storage
            .store
            .upsert_session(record)
            .map_err(|error| error.to_string())
    }

    /// Persist provider settings and the workspace to `settings.json` only
    /// when the serialized document changed. Returns `true` when written.
    ///
    /// Called after every [`UiAction`], from the settings panel after edits and
    /// from `RealworApp::logic` each frame, so direct text-field edits are
    /// saved without a separate "Apply" step.
    pub fn save_settings_if_changed(&mut self) -> bool {
        let Some(storage) = self.persistence.clone() else {
            return false;
        };
        let json = match SettingsFile::from_settings_with_plugins(
            &self.settings,
            &self.workspace,
            Some(&self.update.manifest_url),
            self.plugins.trusted_keys(),
        )
        .to_json()
        {
            Ok(json) => json,
            Err(error) => {
                self.record_persistence_error("settings", error);
                return false;
            }
        };
        if self.last_saved_settings.as_deref() == Some(json.as_str()) {
            return false;
        }
        match storage.save_settings(&json) {
            Ok(()) => {
                self.last_saved_settings = Some(json);
                true
            }
            Err(error) => {
                self.record_persistence_error("settings", error);
                false
            }
        }
    }

    /// Mark a run failed in the store when no runtime outcome exists (thread
    /// spawn failure, provider/policy setup error, or worker panic).
    fn persist_failed_run(&mut self, session_id: &SessionId, run_id: &RunId, error: Option<&str>) {
        let Some(mut storage) = self.persistence.clone() else {
            return;
        };
        let now = now_unix_millis();
        let existing = match storage.store.get_run(run_id) {
            Ok(run) => run,
            Err(error) => {
                self.record_persistence_error("run", error);
                return;
            }
        };
        let mut run = existing.unwrap_or_else(|| {
            let started = self
                .session(session_id)
                .and_then(|session| session.active_run.as_ref())
                .map(|active| active.started_at_ms)
                .unwrap_or(now);
            Run {
                id: run_id.clone(),
                session_id: session_id.clone(),
                status: RunStatus::Queued,
                model: None,
                created_at_ms: started,
                started_at_ms: Some(started),
                finished_at_ms: None,
                usage: Usage::default(),
                error: None,
            }
        });
        run.status = RunStatus::Failed;
        if run.started_at_ms.is_none() {
            run.started_at_ms = Some(now);
        }
        run.finished_at_ms = Some(now);
        run.error = Some(error.unwrap_or("run ended without an outcome").to_owned());
        if let Err(error) = storage.store.upsert_run(run) {
            self.record_persistence_error("run", error);
        }
    }

    /// Persist the terminal run record when a worker reports completion.
    fn persist_run_completion(
        &mut self,
        session_id: &SessionId,
        run_id: &RunId,
        outcome: &Option<RunOutcome>,
        error: Option<&str>,
    ) {
        match outcome {
            Some(outcome) => {
                let Some(mut storage) = self.persistence.clone() else {
                    return;
                };
                if let Err(error) = storage.store.upsert_run(outcome.run.clone()) {
                    self.record_persistence_error("run", error);
                }
            }
            None => self.persist_failed_run(session_id, run_id, error),
        }
    }

    // -- sessions ---------------------------------------------------------

    /// Currently selected session, if any.
    pub fn active_session(&self) -> Option<&SessionView> {
        self.sessions.get(self.active_session)
    }

    /// Mutable access to the selected session.
    pub fn active_session_mut(&mut self) -> Option<&mut SessionView> {
        self.sessions.get_mut(self.active_session)
    }

    /// Selected session id.
    pub fn active_session_id(&self) -> Option<SessionId> {
        self.active_session().map(|session| session.id.clone())
    }

    /// Index of a session by id.
    pub fn session_index(&self, id: &SessionId) -> Option<usize> {
        self.sessions.iter().position(|session| &session.id == id)
    }

    /// Session by id.
    pub fn session(&self, id: &SessionId) -> Option<&SessionView> {
        self.sessions.iter().find(|session| &session.id == id)
    }

    /// Set the composer draft of the active session (test / keyboard helper).
    pub fn set_draft(&mut self, text: impl Into<String>) -> bool {
        match self.active_session_mut() {
            Some(session) => {
                session.draft = text.into();
                true
            }
            None => false,
        }
    }

    /// Create a session, select it and open its chat tab.
    pub fn new_session(&mut self) -> SessionId {
        let id = SessionId::new();
        let short = format!("s{}", self.next_session_seq);
        self.next_session_seq += 1;
        let now = now_unix_millis();
        self.sessions.push(SessionView::new(id.clone(), short, now));
        self.active_session = self.sessions.len() - 1;
        let index = self.active_session;
        if let Err(error) = self.persist_session(index) {
            self.record_persistence_error("session", error);
        }
        self.open_tab(TabKind::Chat {
            session_id: id.clone(),
        });
        id
    }

    /// Delete a session, its stored history and its chat tabs.
    ///
    /// The store delete is a single cascading commit (session, runs, messages
    /// and their event streams). It runs first, so a store failure leaves the
    /// session in the UI. Sessions with a run in flight are refused until the
    /// run is cancelled, which keeps a worker from writing late events for a
    /// session that no longer exists.
    pub fn delete_session(&mut self, id: &SessionId) -> Result<(), String> {
        let Some(index) = self.session_index(id) else {
            return Err("The session no longer exists.".to_owned());
        };
        if self.sessions[index].active_run.is_some() {
            return Err(
                "Cancel the run before deleting this session (a running worker could still write to it)."
                    .to_owned(),
            );
        }
        if let Some(mut storage) = self.persistence.clone() {
            storage
                .store
                .delete_session(id)
                .map_err(|error| format!("could not delete session from the store: {error}"))?;
        }
        // Close the session's chat tabs (close_tab picks a neighbour when the
        // active tab is removed and keeps any other tabs intact).
        let chat_tabs: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|tab| matches!(&tab.kind, TabKind::Chat { session_id } if session_id == id))
            .map(|tab| tab.id)
            .collect();
        for tab_id in chat_tabs {
            self.close_tab(tab_id);
        }
        self.sessions.remove(index);
        if self.sessions.is_empty() {
            self.active_session = 0;
        } else if self.active_session > index {
            self.active_session -= 1;
        } else if self.active_session >= self.sessions.len() {
            self.active_session = self.sessions.len() - 1;
        }
        Ok(())
    }

    /// Search stored messages for a case-insensitive substring.
    ///
    /// With durable storage this calls the store's linear scan
    /// (`RedbStore::search_messages[_bounded]`, newest first). In in-memory
    /// mode the loaded transcript messages of all sessions are scanned. An
    /// empty query returns no hits.
    pub fn search_messages(&self, query: &str) -> Result<Vec<Message>, String> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        if let Some(storage) = &self.persistence {
            return storage
                .store
                .search_messages(query, HISTORY_SEARCH_LIMIT)
                .map_err(|error| error.to_string());
        }
        let needle = query.to_lowercase();
        let mut hits: Vec<Message> = self
            .sessions
            .iter()
            .flat_map(|session| session.messages.iter())
            .filter(|message| message_matches_query(message, &needle))
            .cloned()
            .collect();
        hits.sort_by(|left, right| {
            (right.created_at_ms, &right.id).cmp(&(left.created_at_ms, &left.id))
        });
        hits.truncate(HISTORY_SEARCH_LIMIT);
        Ok(hits)
    }

    /// Recompute [`Self::history_hits`] when [`Self::history_query`] changed.
    /// Called by `RealworApp` and available to tests after editing the query.
    pub fn refresh_history_search(&mut self) {
        if self.last_search_query == self.history_query {
            return;
        }
        self.last_search_query = self.history_query.clone();
        if self.history_query.trim().is_empty() {
            self.history_hits.clear();
            return;
        }
        match self.search_messages(&self.history_query) {
            Ok(hits) => self.history_hits = hits,
            Err(error) => {
                self.history_hits.clear();
                let message = format!("History search failed: {error}");
                self.persistence_error = Some(message.clone());
                self.persistence_failures = self.persistence_failures.wrapping_add(1);
                self.set_status(StatusKind::Error, message);
            }
        }
    }

    /// Select a session and focus its chat tab.
    pub fn select_session(&mut self, id: &SessionId) {
        if let Some(index) = self.session_index(id) {
            self.active_session = index;
            self.open_tab(TabKind::Chat {
                session_id: id.clone(),
            });
            let title = self.sessions[index].title.clone();
            self.set_status(StatusKind::Info, format!("Session selected: {title}"));
        }
    }

    // -- tabs -------------------------------------------------------------

    /// The active tab.
    pub fn active_tab(&self) -> Option<&Tab> {
        let id = self.active_tab?;
        self.tabs.iter().find(|tab| tab.id == id)
    }

    /// Open a tab, focusing the matching existing tab when it is a
    /// single-instance kind (Browser, Diff, Terminal, Files, Settings), a chat
    /// for the session, or an editor for the same path.
    pub fn open_tab(&mut self, kind: TabKind) -> TabId {
        if matches!(kind, TabKind::Terminal) {
            // Opening the Terminal tab (or selecting it from the "+" menu)
            // allows the panel to start a shell at the computed size.
            self.terminal_runtime.allow_auto_start();
        }
        let existing = self
            .tabs
            .iter()
            .find(|tab| tab.kind == kind)
            .map(|tab| tab.id);
        if let Some(id) = existing {
            self.active_tab = Some(id);
            return id;
        }
        let id = TabId(self.next_tab_id);
        self.next_tab_id += 1;
        let title = match &kind {
            TabKind::Chat { session_id } => {
                let session_title = self
                    .session(session_id)
                    .map(|session| session.title.clone());
                kind.title(session_title.as_deref())
            }
            _ => kind.title(None),
        };
        self.tabs.push(Tab { id, kind, title });
        self.active_tab = Some(id);
        id
    }

    /// Close a tab. Closing a chat tab keeps the session in the sidebar.
    pub fn close_tab(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        self.editors.remove(&tab.id);
        if self.pending_editor_close == Some(id) {
            self.pending_editor_close = None;
        }
        if matches!(tab.kind, TabKind::Terminal) {
            // The interactive terminal is owned by its tab: closing the tab
            // terminates the child and tears the PTY down.
            self.close_terminal();
        }
        if self.active_tab == Some(id) {
            self.active_tab = self
                .tabs
                .get(index)
                .or_else(|| self.tabs.get(index.saturating_sub(1)))
                .map(|tab| tab.id);
        }
    }

    /// Close a tab, or ask first when it is an editor tab with unsaved changes.
    ///
    /// Clean tabs (and every non-editor tab) close immediately. A dirty editor
    /// tab is left open and recorded in [`Self::pending_editor_close`] until the
    /// user answers the prompt with [`UiAction::EditorSaveAndClose`],
    /// [`UiAction::EditorCloseDiscard`] or [`UiAction::EditorCloseCancel`].
    pub fn request_close_tab(&mut self, id: TabId) {
        if self.editors.get(&id).is_some_and(EditorBuffer::is_dirty) {
            let path = self
                .editors
                .get(&id)
                .map(|buffer| buffer.path.clone())
                .unwrap_or_default();
            self.pending_editor_close = Some(id);
            self.set_status(
                StatusKind::Warn,
                format!("{path} has unsaved changes; choose Save, Discard or Cancel."),
            );
            return;
        }
        self.close_tab(id);
    }

    /// Open (or focus) an editor tab for a workspace-relative path and load it.
    pub fn open_editor(&mut self, path: &str) -> TabId {
        let normalized = path.trim().replace('\\', "/");
        let id = self.open_tab(TabKind::Editor {
            path: normalized.clone(),
        });
        self.editors
            .entry(id)
            .or_insert_with(|| EditorBuffer::load(&self.workspace, &normalized));
        id
    }

    /// Editor buffer of an editor tab.
    pub fn editor(&self, tab_id: TabId) -> Option<&EditorBuffer> {
        self.editors.get(&tab_id)
    }

    /// Mutable editor buffer of an editor tab (typing in the editor panel).
    pub fn editor_mut(&mut self, tab_id: TabId) -> Option<&mut EditorBuffer> {
        self.editors.get_mut(&tab_id)
    }

    /// Refresh the tab titles of chat tabs after a session rename.
    fn refresh_chat_tab_title(&mut self, session_id: &SessionId) {
        let Some(title) = self
            .session(session_id)
            .map(|session| format!("Chat · {}", session.title))
        else {
            return;
        };
        for tab in &mut self.tabs {
            if let TabKind::Chat {
                session_id: tab_session,
            } = &tab.kind
            {
                if tab_session == session_id {
                    tab.title = title.clone();
                }
            }
        }
    }

    // -- runs -------------------------------------------------------------

    /// Whether any run, approval, terminal command or page fetch is in flight.
    pub fn is_busy(&self) -> bool {
        self.pending_approval.is_some()
            || !self.approval_queue.is_empty()
            || self.terminal.running
            || self.browser.fetching
            || self.update.checking
            || self.update.downloading
            || self.plugins.is_executing()
            || self
                .sessions
                .iter()
                .any(|session| session.active_run.is_some())
    }

    /// Number of sessions with a run in flight.
    pub fn running_session_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.active_run.is_some())
            .count()
    }

    /// Number of approval requests waiting for a user answer (the open dialog
    /// plus queued ones).
    pub fn approval_count(&self) -> usize {
        usize::from(self.pending_approval.is_some()) + self.approval_queue.len()
    }

    /// Show the next queued approval, if the dialog is free.
    fn promote_next_approval(&mut self) {
        if self.pending_approval.is_some() {
            return;
        }
        if let Some(next) = self.approval_queue.pop_front() {
            self.set_status(
                StatusKind::Warn,
                format!("Approval required: {}", request_summary(&next.request)),
            );
            self.pending_approval = Some(next);
        }
    }

    /// Send a user prompt in a session, starting a real agent run on a worker
    /// thread.
    ///
    /// Validates the draft, provider settings and workspace before mutating
    /// anything that starts a run; errors are returned and shown in the status
    /// bar.
    pub fn submit_prompt(&mut self, session_id: &SessionId, text: &str) -> Result<(), String> {
        let Some(index) = self.session_index(session_id) else {
            return Err("The session no longer exists.".to_owned());
        };
        let text = text.trim().to_owned();
        if text.is_empty() {
            let message = "Cannot send an empty message.".to_owned();
            self.set_status(StatusKind::Warn, message.clone());
            return Err(message);
        }
        if self.sessions[index].active_run.is_some() {
            let message =
                "This session already has a run in progress. Cancel it or wait for it to finish."
                    .to_owned();
            self.set_status(StatusKind::Warn, message.clone());
            return Err(message);
        }
        if let Err(message) = self.settings.validate() {
            self.sessions[index].last_error = Some(message.clone());
            self.set_status(StatusKind::Error, format!("Provider settings: {message}"));
            return Err(message);
        }
        let workspace = match PermissionPolicy::new(self.settings.permission_mode, &self.workspace)
        {
            Ok(policy) => policy.workspace_root().to_path_buf(),
            Err(error) => {
                let message = format!("Workspace is not usable: {error}");
                self.sessions[index].last_error = Some(message.clone());
                self.set_status(StatusKind::Error, message.clone());
                return Err(message);
            }
        };
        let model = self.settings.model().trim().to_owned();
        let now = now_unix_millis();
        let run_seq = {
            let session = &mut self.sessions[index];
            session.run_counter += 1;
            session.run_counter
        };
        let short = self.sessions[index].short.clone();
        let run_id = RunId::from(format!("run_{short}_r{run_seq}"));
        let cancellation = CancellationToken::new();
        let failures_before = self.persistence_failures;

        // Persist the user turn and the run record before starting the worker,
        // so a crash mid-run still leaves the prompt and the run on disk. The
        // runtime persists produced messages and events through the same store.
        let user_message = Message::user(session_id.clone(), text.clone()).with_run(run_id.clone());
        let run_record = Run {
            id: run_id.clone(),
            session_id: session_id.clone(),
            status: RunStatus::Running,
            model: Some(model.clone()),
            created_at_ms: now,
            started_at_ms: Some(now),
            finished_at_ms: None,
            usage: Usage::default(),
            error: None,
        };
        if let Some(mut storage) = self.persistence.clone() {
            if let Err(error) = storage.store.upsert_message(user_message.clone()) {
                let message = self.record_persistence_error("message", error);
                self.sessions[index].last_error = Some(message.clone());
                return Err(message);
            }
            if let Err(error) = storage.store.upsert_run(run_record) {
                let message = self.record_persistence_error("run", error);
                self.sessions[index].last_error = Some(message.clone());
                return Err(message);
            }
        }
        {
            let session = &mut self.sessions[index];
            if session.auto_title || session.title == "New session" {
                session.title = title_from_prompt(&text);
                session.auto_title = false;
            }
            session.messages.push(user_message);
            session.timeline.push(TimelineItem::UserMessage {
                text: text.clone(),
                at_ms: now,
            });
            session.draft.clear();
            session.last_error = None;
            session.status = SessionStatus::Running;
            session.active_run = Some(ActiveRun {
                run_id: run_id.clone(),
                cancellation: cancellation.clone(),
                started_at_ms: now,
            });
        }
        self.refresh_chat_tab_title(session_id);
        if let Err(error) = self.persist_session(index) {
            self.record_persistence_error("session", error);
        }
        let request = RunRequest {
            session_id: session_id.clone(),
            run_id: run_id.clone(),
            model: model.clone(),
            messages: self.sessions[index].messages.clone(),
            prompt: text.clone(),
            settings: self.settings.clone(),
            workspace,
            allow_rules: self.allow_rules.clone(),
            cancellation: cancellation.clone(),
            tx: self.tx.clone(),
            store: self
                .persistence
                .as_ref()
                .map(|storage| storage.store.clone()),
        };
        self.set_status(
            StatusKind::Info,
            format!(
                "Run {run_id} started · provider {} · model {model}",
                self.settings.kind.short_label()
            ),
        );
        match spawn_run(request) {
            Ok(()) => {
                self.report_persistence_status(failures_before);
                Ok(())
            }
            Err(message) => {
                {
                    let session = &mut self.sessions[index];
                    session.active_run = None;
                    session.status = SessionStatus::Failed;
                    session.last_error = Some(message.clone());
                }
                self.persist_failed_run(session_id, &run_id, Some(&message));
                if let Err(error) = self.persist_session(index) {
                    self.record_persistence_error("session", error);
                }
                self.set_status(StatusKind::Error, message.clone());
                Err(message)
            }
        }
    }

    /// Send the composer draft of a session.
    pub fn submit_draft(&mut self, session_id: &SessionId) -> Result<(), String> {
        let draft = self
            .session(session_id)
            .map(|session| session.draft.clone())
            .unwrap_or_default();
        self.submit_prompt(session_id, &draft)
    }

    /// Request cancellation of a session's run and unblock any pending
    /// approval for it (the run ends as cancelled).
    pub fn cancel_run(&mut self, session_id: &SessionId) -> bool {
        let Some(index) = self.session_index(session_id) else {
            return false;
        };
        let Some(active) = &self.sessions[index].active_run else {
            return false;
        };
        active.cancellation.cancel();
        // Unblock a pending or queued approval belonging to this session so its
        // worker can end as cancelled. Other sessions' approvals stay intact.
        if self
            .pending_approval
            .as_ref()
            .map(|pending| &pending.session_id == session_id)
            .unwrap_or(false)
        {
            if let Some(pending) = self.pending_approval.take() {
                let _ = pending.responder.send(UserPermissionChoice::Deny);
            }
            self.promote_next_approval();
        }
        if self
            .approval_queue
            .iter()
            .any(|pending| &pending.session_id == session_id)
        {
            let mut removed = Vec::new();
            let mut remaining = VecDeque::new();
            while let Some(pending) = self.approval_queue.pop_front() {
                if &pending.session_id == session_id {
                    removed.push(pending);
                } else {
                    remaining.push_back(pending);
                }
            }
            self.approval_queue = remaining;
            for pending in removed {
                let _ = pending.responder.send(UserPermissionChoice::Deny);
            }
        }
        self.set_status(StatusKind::Warn, "Cancellation requested.");
        true
    }

    /// Answer the pending approval dialog. Returns `false` when there is
    /// nothing to answer.
    pub fn resolve_approval(&mut self, choice: UserPermissionChoice) -> bool {
        let Some(pending) = self.pending_approval.take() else {
            return false;
        };
        if matches!(choice, UserPermissionChoice::AllowAlways) {
            if let Some(rule) = allow_rule_for_request(&pending.request) {
                self.allow_rules.push(rule);
            }
        }
        if let Some(index) = self.session_index(&pending.session_id) {
            let session = &mut self.sessions[index];
            if session.status == SessionStatus::WaitingForApproval && session.active_run.is_some() {
                session.status = SessionStatus::Running;
            }
            if let Some(request_id) = &pending.request_id {
                for item in session.timeline.iter_mut().rev() {
                    if let TimelineItem::Permission(view) = item {
                        if &view.request_id == request_id {
                            view.awaiting_user = false;
                            break;
                        }
                    }
                }
            }
        }
        let label = match choice {
            UserPermissionChoice::AllowOnce => "allowed once",
            UserPermissionChoice::AllowAlways => {
                "allowed always (remembered for later runs in this app session)"
            }
            UserPermissionChoice::Deny => "denied",
        };
        let _ = pending.responder.send(choice);
        self.set_status(
            if matches!(choice, UserPermissionChoice::Deny) {
                StatusKind::Warn
            } else {
                StatusKind::Info
            },
            format!(
                "Permission request {}: {label}. {}",
                pending
                    .request_id
                    .as_ref()
                    .map(|id| id.as_str())
                    .unwrap_or("(pending)"),
                request_summary(&pending.request)
            ),
        );
        // Bring the next queued parallel approval to the front.
        self.promote_next_approval();
        true
    }

    // -- backend pump -----------------------------------------------------

    /// Apply all queued worker messages. Returns how many were processed.
    pub fn pump_backend(&mut self) -> usize {
        let mut processed = self.poll_terminal() + usize::from(self.plugins.poll_execution());
        loop {
            match self.rx.try_recv() {
                Ok(message) => {
                    let failures_before = self.persistence_failures;
                    self.apply_backend_message(message);
                    self.report_persistence_status(failures_before);
                    processed += 1;
                    if processed >= 1024 {
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) | Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        // Host code (tests, embedding) can dispatch a DOM event directly on
        // `BrowserState::runtime`; follow any navigation request it queued
        // even when it did not go through `click_browser_node` or
        // `set_browser_control_value`. Those helpers already drain the queue
        // themselves, so this only catches direct dispatches.
        if !self.browser.fetching {
            let requests = self.browser.take_navigation_requests();
            if !requests.is_empty() {
                self.handle_browser_navigation_requests(requests, false);
            }
        }
        processed
    }

    fn apply_backend_message(&mut self, message: BackendMessage) {
        match message {
            BackendMessage::Agent { session_id, event } => {
                let now = now_unix_millis();
                if let Some(index) = self.session_index(&session_id) {
                    self.sessions[index].apply_event(&event, now);
                }
            }
            BackendMessage::ApprovalRequest {
                session_id,
                run_id,
                request,
                responder,
            } => {
                let request_id = self.session_index(&session_id).and_then(|index| {
                    self.sessions[index].begin_approval(
                        &run_id,
                        request.tool_call_id.as_ref(),
                        &request,
                    )
                });
                let pending = PendingApproval {
                    session_id,
                    run_id,
                    request_id,
                    request,
                    responder,
                };
                // One modal is shown at a time; requests from other parallel
                // runs wait in FIFO order instead of being auto-denied.
                if self.pending_approval.is_none() {
                    self.set_status(
                        StatusKind::Warn,
                        format!("Approval required: {}", request_summary(&pending.request)),
                    );
                    self.pending_approval = Some(pending);
                } else {
                    self.approval_queue.push_back(pending);
                    let queued = self.approval_queue.len();
                    self.set_status(
                        StatusKind::Warn,
                        format!(
                            "Another run is also waiting for approval; {queued} request(s) queued behind the open dialog."
                        ),
                    );
                }
            }
            BackendMessage::RunCompleted {
                session_id,
                run_id,
                outcome,
                error,
            } => {
                let Some(index) = self.session_index(&session_id) else {
                    return;
                };
                if self
                    .pending_approval
                    .as_ref()
                    .map(|pending| pending.session_id == session_id && pending.run_id == run_id)
                    .unwrap_or(false)
                {
                    self.pending_approval = None;
                    self.promote_next_approval();
                }
                // A run that completed cannot still need approval; drop any
                // queued request for it (its handler sees a closed channel and
                // fails closed).
                self.approval_queue.retain(|pending| {
                    !(pending.session_id == session_id && pending.run_id == run_id)
                });
                let failures_before = self.persistence_failures;
                // The runtime persists the final run through the shared store;
                // upsert the outcome's final record and cover infrastructure
                // failures where no outcome exists.
                self.persist_run_completion(&session_id, &run_id, &outcome, error.as_deref());
                // `RunFinished` clears `active_run` when the last live event
                // arrives, a moment before the worker's terminal outcome is
                // applied. If the user already started a newer run in that
                // window, this stale outcome must not overwrite the newer
                // transcript or clear its active run.
                let stale = self.sessions[index]
                    .active_run
                    .as_ref()
                    .map(|active| active.run_id != run_id)
                    .unwrap_or(false);
                if stale {
                    self.report_persistence_status(failures_before);
                    return;
                }
                let (kind, status_text) = {
                    let session = &mut self.sessions[index];
                    session.active_run = None;
                    session.mark_streaming_done();
                    match outcome {
                        Some(outcome) => {
                            let label = run_status_label(&outcome.status).to_owned();
                            let summary = format!(
                                "{} step(s), {} tool call(s), {} token(s)",
                                outcome.steps,
                                outcome.tool_calls_executed,
                                outcome.usage.total_tokens()
                            );
                            let failure = outcome.error.clone().or(error);
                            apply_outcome(session, outcome, failure.clone(), summary.clone());
                            let status = session.status;
                            let text = match failure {
                                Some(failure) => {
                                    format!("Run finished: {label} · {summary} · {failure}")
                                }
                                None => format!("Run finished: {label} · {summary}"),
                            };
                            let kind = match status {
                                SessionStatus::Completed => StatusKind::Success,
                                SessionStatus::Cancelled => StatusKind::Warn,
                                _ => StatusKind::Error,
                            };
                            (kind, text)
                        }
                        None => {
                            let message =
                                error.unwrap_or_else(|| "run ended without an outcome".to_owned());
                            session.status = SessionStatus::Failed;
                            session.last_error = Some(message.clone());
                            let now = now_unix_millis();
                            session.timeline.push(TimelineItem::Error {
                                message: message.clone(),
                                fatal: true,
                                at_ms: now,
                            });
                            (StatusKind::Error, format!("Run failed: {message}"))
                        }
                    }
                };
                if let Err(error) = self.persist_session(index) {
                    self.record_persistence_error("session", error);
                }
                self.set_status(kind, status_text);
                self.report_persistence_status(failures_before);
            }
            BackendMessage::ShellFinished { seq, result } => {
                if seq != self.terminal.seq || !self.terminal.running {
                    return;
                }
                self.terminal.running = false;
                match result {
                    Ok(tool_result) => {
                        self.terminal.output = Some(tool_result.content);
                        self.terminal.is_error = tool_result.is_error;
                        self.set_status(
                            if tool_result.is_error {
                                StatusKind::Warn
                            } else {
                                StatusKind::Success
                            },
                            "Terminal command finished (one-shot shell tool).",
                        );
                    }
                    Err(error) => {
                        self.terminal.output = Some(error.clone());
                        self.terminal.is_error = true;
                        self.set_status(StatusKind::Error, format!("Terminal: {error}"));
                    }
                }
            }
            BackendMessage::BrowserFetched { seq, url, result } => {
                if seq != self.browser.fetch_seq {
                    return;
                }
                match result {
                    Ok(page) => {
                        // The resolved target recorded when the load started is
                        // more precise than the worker's raw href label.
                        let requested = self
                            .browser
                            .pending_nav
                            .as_ref()
                            .map(|pending| pending.requested_url.clone())
                            .unwrap_or_else(|| url.clone());
                        self.finish_browser_navigation(page, &requested);
                    }
                    Err(error) => {
                        let requested = self
                            .browser
                            .pending_nav
                            .take()
                            .map(|pending| pending.requested_url)
                            .unwrap_or_else(|| url.clone());
                        let message = format!("Fetch failed for {requested}: {error}");
                        self.browser.set_fetch_error(message.clone());
                        self.browser.clear_auto_navigation();
                        self.set_status(StatusKind::Error, message);
                    }
                }
            }
            BackendMessage::UpdateChecked { seq, url, result } => {
                if seq != self.update.check_seq {
                    return;
                }
                self.update.checking = false;
                self.update.checked_url = Some(url.clone());
                match result {
                    Ok(Some(available)) => {
                        let version = available.version.clone();
                        self.update.available = Some(available);
                        self.update.up_to_date = false;
                        self.update.last_error = None;
                        self.update.last_message =
                            Some(format!("Update {version} is available (from {url})."));
                        self.set_status(
                            StatusKind::Info,
                            format!("Update {version} is available."),
                        );
                    }
                    Ok(None) => {
                        self.update.available = None;
                        self.update.up_to_date = true;
                        self.update.last_error = None;
                        self.update.last_message = Some(format!(
                            "You are running the latest version ({}).",
                            crate::update::current_version()
                        ));
                        self.set_status(StatusKind::Info, "No newer version is available.");
                    }
                    Err(error) => {
                        self.update.available = None;
                        self.update.up_to_date = false;
                        self.update.last_error = Some(error.clone());
                        self.update.last_message = None;
                        self.set_status(StatusKind::Error, format!("Update check failed: {error}"));
                    }
                }
            }
            BackendMessage::UpdateDownloaded { seq, result } => {
                if seq != self.update.download_seq {
                    return;
                }
                self.update.downloading = false;
                match result {
                    Ok(downloaded) => {
                        let version = downloaded.version.clone();
                        let bytes = downloaded.bytes.len();
                        let sha256 = downloaded.asset.sha256.clone();
                        self.update.downloaded = Some(downloaded);
                        self.update.last_error = None;
                        self.update.last_message = Some(format!(
                            "Downloaded update {version} ({bytes} bytes); SHA-256 verified ({sha256})."
                        ));
                        self.set_status(
                            StatusKind::Success,
                            format!("Downloaded update {version}; SHA-256 verified."),
                        );
                    }
                    Err(error) => {
                        self.update.downloaded = None;
                        self.update.last_error = Some(error.clone());
                        self.update.last_message = None;
                        self.set_status(
                            StatusKind::Error,
                            format!("Update download failed: {error}"),
                        );
                    }
                }
            }
        }
    }

    // -- workspace / panels -----------------------------------------------

    /// Change the workspace root after validating that it is an existing
    /// directory. The explorer is reloaded and remembered allow rules (which
    /// were resolved against the old root) are cleared.
    pub fn set_workspace(&mut self, input: &str) -> Result<(), String> {
        let trimmed = input.trim().trim_matches('"');
        if trimmed.is_empty() {
            return Err("Workspace path is empty.".to_owned());
        }
        let policy = PermissionPolicy::new(PermissionMode::ReadOnly, trimmed)
            .map_err(|error| format!("Invalid workspace: {error}"))?;
        let canonical = policy.workspace_root().to_path_buf();
        self.workspace_input = canonical.display().to_string();
        if canonical == self.workspace {
            return Ok(());
        }
        self.workspace = canonical.clone();
        self.explorer = FileTreeState::default();
        self.explorer.reload(&self.workspace);
        self.diff = DiffState::default();
        self.allow_rules.clear();
        self.set_status(
            StatusKind::Info,
            format!(
                "Workspace set to {}. Existing sessions keep their transcripts; new tool calls use the new root.",
                canonical.display()
            ),
        );
        // Persist the workspace for the next launch.
        self.save_settings_if_changed();
        Ok(())
    }

    /// Start the terminal command on a worker thread.
    pub fn start_terminal_command(&mut self) -> Result<(), String> {
        if self.terminal.running {
            return Err("A terminal command is already running.".to_owned());
        }
        let command = self.terminal.command.trim().to_owned();
        if command.is_empty() {
            return Err("Type a command to run.".to_owned());
        }
        self.terminal.timeout_secs = self.terminal.timeout_secs.clamp(1, 600);
        let cwd = if self.terminal.cwd.trim().is_empty() {
            ".".to_owned()
        } else {
            self.terminal.cwd.trim().to_owned()
        };
        self.terminal.seq += 1;
        let seq = self.terminal.seq;
        self.terminal.running = true;
        self.terminal.last_command = Some(command.clone());
        self.terminal.output = None;
        self.terminal.is_error = false;
        spawn_shell(
            self.workspace.clone(),
            seq,
            command,
            cwd,
            self.terminal.timeout_secs,
            self.tx.clone(),
        );
        self.set_status(
            StatusKind::Info,
            "Terminal command started on a worker thread (shell tool).",
        );
        Ok(())
    }

    // -- interactive terminal ---------------------------------------------

    /// PTY configuration for the interactive terminal: the platform default
    /// shell started in the current workspace with color-capable environment
    /// hints. The size is validated/clamped by [`TerminalRuntime`].
    fn terminal_config(&self, size: TerminalSize) -> PtyConfig {
        PtyConfig::shell()
            .with_size(size)
            .with_cwd(self.workspace.clone())
            .with_env("TERM", "xterm-256color")
            .with_env("COLORTERM", "truecolor")
            .with_env("REALWOR_WORKSPACE", self.workspace.display().to_string())
    }

    /// Start the interactive PTY terminal if it is idle (or retry after a
    /// failure). Running or exited sessions are left untouched; use
    /// [`AppState::restart_terminal`] for those.
    pub fn start_terminal(&mut self, rows: u16, cols: u16) {
        if !matches!(
            self.terminal_runtime.phase(),
            TerminalPhase::Idle | TerminalPhase::Failed(_)
        ) {
            return;
        }
        let size = TerminalSize::new(rows, cols);
        let config = self.terminal_config(size);
        match self.terminal_runtime.start(config, size) {
            Ok(()) => self.set_status(
                StatusKind::Info,
                format!(
                    "Starting interactive terminal in {} (real PTY, platform shell).",
                    self.workspace.display()
                ),
            ),
            Err(error) => self.set_status(StatusKind::Error, format!("Terminal: {error}")),
        }
    }

    /// Close any existing interactive terminal and start a fresh shell.
    pub fn restart_terminal(&mut self, rows: u16, cols: u16) {
        let size = TerminalSize::new(rows, cols);
        let config = self.terminal_config(size);
        match self.terminal_runtime.start(config, size) {
            Ok(()) => self.set_status(
                StatusKind::Info,
                "Restarting interactive terminal (new PTY).",
            ),
            Err(error) => self.set_status(StatusKind::Error, format!("Terminal: {error}")),
        }
    }

    /// Ask the interactive terminal child to terminate. The exit is observed on
    /// a later poll and the final screen stays readable until restart/close.
    pub fn kill_terminal(&mut self) {
        match self.terminal_runtime.kill() {
            Ok(()) => self.set_status(
                StatusKind::Warn,
                "Termination requested for the terminal child.",
            ),
            Err(error) => {
                self.set_status(StatusKind::Error, format!("Terminal kill failed: {error}"))
            }
        }
    }

    /// Close the interactive terminal session. The Terminal tab stays open; its
    /// panel shows the idle state and starts a new shell on request.
    pub fn close_terminal(&mut self) {
        let was_used = self.terminal_runtime.is_active()
            || self.terminal_runtime.snapshot().is_some()
            || self.terminal_runtime.pid().is_some();
        self.terminal_runtime.close();
        if was_used {
            self.set_status(StatusKind::Info, "Interactive terminal closed.");
        }
    }

    /// Write bytes to the interactive PTY. Returns an error when no session is
    /// running; the panel ignores the result while the terminal is idle/exited.
    pub fn terminal_input(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.terminal_runtime
            .input(bytes)
            .map_err(|error| error.to_string())
    }

    /// Poll the interactive PTY for spawn completion, new output and process
    /// exit, updating the status bar. Returns the number of lifecycle events
    /// processed. Called by [`AppState::pump_backend`] and `RealworApp`.
    pub fn poll_terminal(&mut self) -> usize {
        let events = self.terminal_runtime.poll();
        let count = events.len();
        for event in events {
            match event {
                TerminalEvent::Started { pid } => {
                    let pid = pid.map(|pid| format!(" (pid {pid})")).unwrap_or_default();
                    self.set_status(
                        StatusKind::Info,
                        format!("Interactive terminal started{pid}."),
                    );
                }
                TerminalEvent::Exited(status) => {
                    let kind = if status.success {
                        StatusKind::Success
                    } else {
                        StatusKind::Warn
                    };
                    self.set_status(kind, format!("Terminal process exited: {status}."));
                }
                TerminalEvent::StartFailed(message) | TerminalEvent::WaitFailed(message) => {
                    self.set_status(StatusKind::Error, message);
                }
            }
        }
        count
    }

    /// Start fetching the URL typed in the browser address bar on a worker
    /// thread. A successful load becomes a new history entry; a failed load
    /// keeps the previous snapshot and history position.
    pub fn start_browser_fetch(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let url = self.browser.url_input.trim().to_owned();
        if url.is_empty() {
            return Err("Enter a URL to fetch.".to_owned());
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("URL must start with http:// or https://.".to_owned());
        }
        self.browser.clear_auto_navigation();
        self.begin_browser_url_load(
            url,
            BrowserNavigationKind::New,
            None,
            false,
            "Fetching over HTTP/HTTPS (realwor-web HTTP client with TLS for https://)..."
                .to_owned(),
        )
    }

    /// Start an HTTP(S) URL load on a worker thread.
    fn begin_browser_url_load(
        &mut self,
        url: String,
        kind: BrowserNavigationKind,
        target_index: Option<usize>,
        automatic: bool,
        status: String,
    ) -> Result<(), String> {
        self.begin_browser_worker(
            BrowserFetchTarget::Url(url.clone()),
            url,
            kind,
            target_index,
            automatic,
            status,
        )
    }

    /// Spawn a worker-thread load and record the pending navigation. The
    /// cookie jar is shared with the worker, so pages and subresources set
    /// cookies that later loads and page scripts observe.
    fn begin_browser_worker(
        &mut self,
        target: BrowserFetchTarget,
        requested_url: String,
        kind: BrowserNavigationKind,
        target_index: Option<usize>,
        automatic: bool,
        status: String,
    ) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        self.browser.fetch_seq += 1;
        self.browser.fetching = true;
        self.browser.fetching_url = Some(requested_url.clone());
        self.browser.pending_nav = Some(PendingBrowserNavigation {
            kind,
            requested_url,
            target_index,
            automatic,
        });
        self.browser.is_error = false;
        self.browser.status = Some(status);
        spawn_browser_navigation(
            target,
            self.browser.cookies.clone(),
            self.browser.fetch_seq,
            self.tx.clone(),
        );
        Ok(())
    }

    /// Apply a completed worker-thread page load: render it, update history
    /// according to the pending navigation, then follow any navigation
    /// requests the page's scripts queued.
    fn finish_browser_navigation(&mut self, page: LoadedPage, requested_url: &str) {
        let pending = self.browser.pending_nav.take();
        self.browser.fetching = false;
        self.browser.fetching_url = None;
        // Renders the page, runs its scripts and records the final URL
        // (`LoadedPage::base_url` after redirects) as the current URL.
        self.browser.render_loaded(page, requested_url);
        // Keep the pre-redirect URL for display; `render_loaded` resets it to
        // the final URL as a default for direct callers.
        self.browser.requested_url = Some(requested_url.to_owned());
        let entry = self.browser.history_entry(None, requested_url.to_owned());
        if let Some(pending) = pending {
            match pending.kind {
                BrowserNavigationKind::New => self.browser.push_history(entry),
                BrowserNavigationKind::Traverse => {
                    let index = pending.target_index.unwrap_or(self.browser.history_index);
                    if let Some(slot) = self.browser.history.get_mut(index) {
                        *slot = entry;
                        self.browser.history_index = index;
                    } else {
                        self.browser.push_history(entry);
                    }
                }
                BrowserNavigationKind::Reload => {
                    let index = self.browser.history_index;
                    if let Some(slot) = self.browser.history.get_mut(index) {
                        *slot = entry;
                    } else {
                        self.browser.push_history(entry);
                    }
                }
            }
        }
        self.set_status(
            StatusKind::Info,
            format!("Fetched {requested_url} with the in-house HTTP client."),
        );
        self.after_browser_document_loaded();
    }

    /// Follow navigation requests queued by a page after its scripts ran.
    /// When none are queued the automatic navigation chain is complete.
    fn after_browser_document_loaded(&mut self) {
        let requests = self.browser.take_navigation_requests();
        if requests.is_empty() {
            self.browser.clear_auto_navigation();
            return;
        }
        self.handle_browser_navigation_requests(requests, true);
    }

    /// Turn drained navigation requests into a page load. The last navigable
    /// request wins (as when a script assigns `location.href` twice); requests
    /// for unsupported schemes are reported and never fetched. Automatic
    /// navigations are checked against the current URL, the automatic chain
    /// and [`BROWSER_MAX_AUTO_NAVIGATIONS`] so a script cannot loop forever.
    fn handle_browser_navigation_requests(
        &mut self,
        requests: Vec<NavigationRequest>,
        automatic: bool,
    ) -> bool {
        let mut target: Option<(String, String)> = None;
        let mut resolution_error: Option<String> = None;
        for request in requests {
            match &request.resolved {
                Ok(url) => target = Some((request.href.clone(), url.clone())),
                Err(error) => {
                    resolution_error =
                        Some(format!("Navigation to '{}' failed: {error}", request.href));
                }
            }
        }
        if let Some((href, url)) = target {
            if automatic {
                let already_current = self.browser.current_url.as_deref() == Some(url.as_str());
                let already_visited = self
                    .browser
                    .auto_nav_chain
                    .iter()
                    .any(|visited| visited == &url);
                let too_many = self.browser.auto_nav_count >= BROWSER_MAX_AUTO_NAVIGATIONS;
                if already_current || already_visited || too_many {
                    let message = if already_current || already_visited {
                        format!(
                            "Navigation loop blocked: {url} is already the current page or was visited in this automatic navigation chain."
                        )
                    } else {
                        format!(
                            "Navigation loop blocked after {BROWSER_MAX_AUTO_NAVIGATIONS} automatic navigations."
                        )
                    };
                    self.browser.status = Some(message.clone());
                    self.browser.is_error = true;
                    self.browser.clear_auto_navigation();
                    self.set_status(StatusKind::Warn, message);
                    return false;
                }
                if self.browser.auto_nav_chain.is_empty() {
                    if let Some(current) = self.browser.current_url.clone() {
                        self.browser.auto_nav_chain.push(current);
                    }
                }
                self.browser.auto_nav_chain.push(url.clone());
                self.browser.auto_nav_count += 1;
            } else {
                self.browser.clear_auto_navigation();
            }
            let base_url = self.browser.base_url.clone();
            match self.begin_browser_worker(
                BrowserFetchTarget::Link { base_url, href },
                url.clone(),
                BrowserNavigationKind::New,
                None,
                automatic,
                format!("Navigating to {url}..."),
            ) {
                Ok(()) => return true,
                Err(error) => {
                    self.browser.clear_auto_navigation();
                    self.report_browser_error(error);
                    return false;
                }
            }
        }
        let message =
            resolution_error.unwrap_or_else(|| "Navigation request had no target.".to_owned());
        self.browser.clear_auto_navigation();
        self.report_browser_error(message);
        false
    }

    /// Go back one entry in the Browser tab's session history.
    pub fn browser_back(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let target = self
            .browser
            .history_index
            .checked_sub(1)
            .filter(|index| *index < self.browser.history.len())
            .ok_or_else(|| "No previous page in history.".to_owned())?;
        self.browser_navigate_history(target, "Going back to")
    }

    /// Go forward one entry in the Browser tab's session history.
    pub fn browser_forward(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let target = self.browser.history_index + 1;
        if target >= self.browser.history.len() {
            return Err("No forward page in history.".to_owned());
        }
        self.browser_navigate_history(target, "Going forward to")
    }

    /// Navigate to an existing history entry (inline entries render
    /// synchronously; URL entries are fetched on a worker thread).
    fn browser_navigate_history(&mut self, target: usize, label: &str) -> Result<(), String> {
        let Some(entry) = self.browser.history.get(target).cloned() else {
            return Err("That history entry does not exist.".to_owned());
        };
        self.browser.clear_auto_navigation();
        if let Some(url) = entry.url.clone() {
            return self.begin_browser_url_load(
                url.clone(),
                BrowserNavigationKind::Traverse,
                Some(target),
                false,
                format!("{label} {url}..."),
            );
        }
        if let Some(html) = entry.html.clone() {
            return self.load_browser_inline_history(
                &html,
                entry.base_url.as_deref(),
                &entry.source,
                Some(target),
            );
        }
        Err("That history entry has no page source.".to_owned())
    }

    /// Reload the current page: re-fetch a URL entry, or re-render an inline
    /// entry from its stored HTML. The history entry is replaced in place.
    pub fn browser_reload(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let index = self.browser.history_index;
        let entry = self.browser.history.get(index).cloned();
        self.browser.clear_auto_navigation();
        if let Some(entry) = entry {
            if let Some(url) = entry.url {
                return self.begin_browser_url_load(
                    url.clone(),
                    BrowserNavigationKind::Reload,
                    Some(index),
                    false,
                    format!("Reloading {url}..."),
                );
            }
            if let Some(html) = entry.html {
                return self.load_browser_inline_history(
                    &html,
                    entry.base_url.as_deref(),
                    &entry.source,
                    Some(index),
                );
            }
        }
        // A page rendered through `render_loaded` directly may not be in the
        // history; reload it by its current URL when it has one.
        let Some(url) = self.browser.current_url.clone() else {
            return Err("Nothing to reload.".to_owned());
        };
        self.begin_browser_url_load(
            url.clone(),
            BrowserNavigationKind::Reload,
            None,
            false,
            format!("Reloading {url}..."),
        )
    }

    /// Navigate the Browser tab to its built-in Home page (the sample page),
    /// pushing a new history entry.
    pub fn browser_home(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        self.browser.clear_auto_navigation();
        if let Err(error) = self.browser.render_sample() {
            self.report_browser_error(error.clone());
            return Err(error);
        }
        self.set_status(StatusKind::Info, "Loaded the built-in home page.");
        self.after_browser_document_loaded();
        Ok(())
    }

    /// Render an inline history entry (Back/Forward/Reload) and update the
    /// history slot at `target_index` (or the current slot when `None`).
    fn load_browser_inline_history(
        &mut self,
        html: &str,
        base_url: Option<&str>,
        source: &str,
        target_index: Option<usize>,
    ) -> Result<(), String> {
        let parsed_base = match base_url {
            Some(base) => Some(
                Url::parse(base)
                    .map_err(|error| format!("Invalid history base URL {base}: {error}"))?,
            ),
            None => None,
        };
        if let Err(error) = self
            .browser
            .render_inline(html, parsed_base.as_ref(), source)
        {
            self.report_browser_error(error.clone());
            return Err(error);
        }
        let entry = self
            .browser
            .history_entry(Some(html.to_owned()), source.to_owned());
        let index = target_index.unwrap_or(self.browser.history_index);
        if let Some(slot) = self.browser.history.get_mut(index) {
            *slot = entry;
            self.browser.history_index = index;
        } else {
            self.browser.push_history(entry);
        }
        self.set_status(StatusKind::Info, format!("Loaded {source}."));
        self.after_browser_document_loaded();
        Ok(())
    }

    /// Render the browser HTML input with the realwor-web engine. A successful
    /// render becomes a new history entry; scripts that queue navigation are
    /// followed automatically.
    pub fn render_browser_html(&mut self) -> Result<(), String> {
        if self.browser.fetching {
            let message = "A page fetch is already in progress.".to_owned();
            self.report_browser_error(message.clone());
            return Err(message);
        }
        let html = self.browser.html_input.clone();
        self.browser.clear_auto_navigation();
        if let Err(error) = self.browser.render_html(&html, None, "HTML editor input") {
            self.report_browser_error(error.clone());
            return Err(error);
        }
        self.set_status(
            StatusKind::Info,
            "Rendered the HTML input with the realwor-web engine.",
        );
        self.after_browser_document_loaded();
        Ok(())
    }

    /// Dispatch a host `click` event on a DOM node in the current page (a
    /// link, form control or button). Navigation requests queued by listeners
    /// or by an anchor's default activation are followed immediately.
    pub fn click_browser_node(&mut self, node: usize) -> Result<(), String> {
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let (dispatch_result, requests) = {
            let Some(runtime) = self.browser.runtime.as_mut() else {
                return Err("No page is loaded in the browser.".to_owned());
            };
            let result = runtime.dispatch_event(node, "click");
            let mut requests = Vec::new();
            while let Some(request) = runtime.take_navigation_request() {
                requests.push(request);
            }
            (result, requests)
        };
        let event_error = dispatch_result
            .err()
            .map(|error| format!("Page script error while handling click: {error}"));
        self.browser.clear_auto_navigation();
        if !requests.is_empty() {
            self.handle_browser_navigation_requests(requests, false);
            return Ok(());
        }
        // No navigation: the click may have changed the DOM (toggle, text
        // update, ...). Re-layout and rasterize from the live DOM.
        self.browser.rerender_current();
        if let Some(error) = event_error {
            self.report_browser_error(error);
        }
        Ok(())
    }

    /// Dispatch a host click on the link at `index` in
    /// [`BrowserState::links`].
    pub fn click_browser_link(&mut self, index: usize) -> Result<(), String> {
        let node = self
            .browser
            .links
            .get(index)
            .map(|link| link.node)
            .ok_or_else(|| "No such link on the current page.".to_owned())?;
        self.click_browser_node(node)
    }

    /// Set a form control's value from the Form controls panel, then dispatch
    /// `input` and `change` listeners. Scripts may queue navigation from those
    /// listeners, which is followed like any other host-dispatched event.
    pub fn set_browser_control_value(
        &mut self,
        node: usize,
        value: impl Into<String>,
    ) -> Result<(), String> {
        let value = value.into();
        if self.browser.fetching {
            return Err("A page fetch is already in progress.".to_owned());
        }
        let (requests, event_error) = {
            let Some(runtime) = self.browser.runtime.as_mut() else {
                return Err("No page is loaded in the browser.".to_owned());
            };
            {
                let document = runtime.document.borrow();
                if !document.is_form_control(node) {
                    return Err("The selected node is not a form control.".to_owned());
                }
            }
            {
                runtime
                    .document
                    .borrow_mut()
                    .set_control_value(node, &value);
            }
            let mut event_error = None;
            for event in ["input", "change"] {
                if let Err(error) = runtime.dispatch_event(node, event) {
                    event_error = Some(format!(
                        "Page script error while updating the form control: {error}"
                    ));
                }
            }
            let mut requests = Vec::new();
            while let Some(request) = runtime.take_navigation_request() {
                requests.push(request);
            }
            (requests, event_error)
        };
        self.browser.clear_auto_navigation();
        if !requests.is_empty() {
            self.handle_browser_navigation_requests(requests, false);
            return Ok(());
        }
        self.browser.rerender_current();
        if let Some(error) = event_error {
            self.report_browser_error(error);
        }
        Ok(())
    }

    /// Record a browser error on the Browser tab and the status bar without
    /// discarding the current snapshot or history.
    fn report_browser_error(&mut self, message: String) {
        self.browser.status = Some(message.clone());
        self.browser.is_error = true;
        self.set_status(StatusKind::Error, message);
    }

    /// Save an editor buffer and refresh the explorer / diff.
    pub fn save_editor(&mut self, tab_id: TabId) -> Result<(), String> {
        let outcome = match self.editors.get_mut(&tab_id) {
            Some(buffer) => buffer.save(&self.workspace).map(|()| buffer.path.clone()),
            None => return Err("No editor buffer for this tab.".to_owned()),
        };
        match outcome {
            Ok(path) => {
                let workspace = self.workspace.clone();
                self.explorer.reload(&workspace);
                self.diff.loaded = false;
                self.set_status(StatusKind::Success, format!("Saved {path} via write_file."));
                Ok(())
            }
            Err(error) => {
                self.set_status(StatusKind::Error, format!("Save failed: {error}"));
                Err(error)
            }
        }
    }

    /// Reload an editor buffer from disk.
    pub fn reload_editor(&mut self, tab_id: TabId) {
        if let Some(buffer) = self.editors.get_mut(&tab_id) {
            buffer.reload(&self.workspace);
            let status = buffer
                .status
                .clone()
                .unwrap_or_else(|| "Reloaded".to_owned());
            self.set_status(StatusKind::Info, format!("Editor reload: {status}"));
        }
    }

    /// Refresh the diff panel via the read-only git tool.
    pub fn refresh_diff(&mut self) {
        let workspace = self.workspace.clone();
        self.diff.refresh(&workspace);
        let kind = if self.diff.is_error {
            StatusKind::Error
        } else {
            StatusKind::Info
        };
        let message = self
            .diff
            .status
            .clone()
            .unwrap_or_else(|| "Diff refreshed.".to_owned());
        self.set_status(kind, message);
    }

    // -- updater ----------------------------------------------------------

    /// Validate and start an update-manifest check on a worker thread. The URL
    /// is persisted to `settings.json` before the request starts. The result is
    /// applied by [`Self::pump_backend`].
    pub fn check_for_updates(&mut self) -> Result<(), String> {
        if self.update.checking {
            let message = "An update check is already running.".to_owned();
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        }
        if self.update.downloading {
            let message = "A download is in progress; wait for it to finish before checking again."
                .to_owned();
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        }
        let url = self.update.manifest_url.trim().to_owned();
        let invalid = if url.is_empty() {
            Some("Enter an update manifest URL first (for example https://example.com/update-manifest.json).")
        } else if !(url.starts_with("http://") || url.starts_with("https://")) {
            Some("The update manifest URL must start with http:// or https://.")
        } else {
            None
        };
        if let Some(message) = invalid {
            let message = message.to_owned();
            self.update.last_error = Some(message.clone());
            self.update.last_message = None;
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        }
        self.save_settings_if_changed();
        self.update.check_seq = self.update.check_seq.wrapping_add(1);
        let seq = self.update.check_seq;
        self.update.checking = true;
        self.update.available = None;
        self.update.up_to_date = false;
        self.update.downloaded = None;
        self.update.checked_url = Some(url.clone());
        self.update.last_error = None;
        self.update.last_message = Some(format!("Checking {url} …"));
        spawn_update_check(url, seq, self.tx.clone());
        self.set_status(StatusKind::Info, "Checking for updates…");
        Ok(())
    }

    /// Start downloading and SHA-256-verifying the update selected by the last
    /// successful check.
    pub fn download_update(&mut self) -> Result<(), String> {
        if self.update.downloading {
            let message = "An update download is already running.".to_owned();
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        }
        let Some(available) = self.update.available.clone() else {
            let message =
                "Check for updates first; there is no available update to download.".to_owned();
            self.update.last_error = Some(message.clone());
            self.update.last_message = None;
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        };
        self.update.download_seq = self.update.download_seq.wrapping_add(1);
        let seq = self.update.download_seq;
        self.update.downloading = true;
        self.update.downloaded = None;
        self.update.last_error = None;
        self.update.last_message = Some(format!(
            "Downloading update {} and verifying its SHA-256…",
            available.version
        ));
        spawn_update_download(available, seq, self.tx.clone());
        self.set_status(StatusKind::Info, "Downloading update…");
        Ok(())
    }

    /// Stage the verified download under `<data-dir>/updates/`. This never
    /// replaces the running executable; it only writes staged bytes and a
    /// metadata record that a restart / installer can use.
    pub fn stage_update(&mut self) -> Result<(), String> {
        let Some(downloaded) = self.update.downloaded.clone() else {
            let message = "Download and verify an update before staging it.".to_owned();
            self.update.last_error = Some(message.clone());
            self.update.last_message = None;
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        };
        let Some(data_dir) = self.data_dir().map(Path::to_path_buf) else {
            let message =
                "Staging needs a data directory, but this app is running in memory.".to_owned();
            self.update.last_error = Some(message.clone());
            self.update.last_message = None;
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        };
        match crate::update::stage_downloaded(&data_dir, &downloaded) {
            Ok(staged) => {
                self.update.staged = Some(staged.clone());
                self.update.last_error = None;
                self.update.last_message = Some(format!(
                    "Staged update {} at {}. The running executable was not modified; installing it on the next start is still a manual/installer step in this build.",
                    staged.version,
                    staged.path.display()
                ));
                self.set_status(
                    StatusKind::Success,
                    format!(
                        "Update {} staged under {} (running executable untouched).",
                        staged.version,
                        data_dir.join(crate::update::UPDATES_DIR_NAME).display()
                    ),
                );
                Ok(())
            }
            Err(error) => {
                self.update.last_error = Some(error.clone());
                self.update.last_message = None;
                self.set_status(StatusKind::Error, format!("Update staging failed: {error}"));
                Err(error)
            }
        }
    }

    /// Remove staged update artifacts from `<data-dir>/updates/`.
    pub fn discard_staged_update(&mut self) -> Result<(), String> {
        let Some(data_dir) = self.data_dir().map(Path::to_path_buf) else {
            let message =
                "No data directory is available, so there is nothing to discard.".to_owned();
            self.set_status(StatusKind::Warn, format!("Updates: {message}"));
            return Err(message);
        };
        match crate::update::discard_staged(&data_dir) {
            Ok(()) => {
                self.update.staged = None;
                self.update.last_error = None;
                self.update.last_message = Some("Discarded the staged update.".to_owned());
                self.set_status(StatusKind::Info, "Discarded the staged update.");
                Ok(())
            }
            Err(error) => {
                self.update.last_error = Some(error.clone());
                self.update.last_message = None;
                self.set_status(
                    StatusKind::Error,
                    format!("Could not discard the staged update: {error}"),
                );
                Err(error)
            }
        }
    }

    /// Apply a UI action collected by the panels.
    pub fn apply_action(&mut self, action: UiAction) {
        let failures_before = self.persistence_failures;
        match action {
            UiAction::NewSession => {
                let id = self.new_session();
                self.set_status(
                    StatusKind::Info,
                    format!("New session created ({}).", id.as_str()),
                );
            }
            UiAction::DeleteSession(id) => match self.delete_session(&id) {
                Ok(()) => self.set_status(
                    StatusKind::Info,
                    "Session deleted together with its stored history.",
                ),
                Err(error) => self.set_status(StatusKind::Warn, error),
            },
            UiAction::SelectSession(id) => self.select_session(&id),
            UiAction::OpenChat(id) => {
                self.open_tab(TabKind::Chat { session_id: id });
            }
            UiAction::ActivateTab(id) => {
                if self.tabs.iter().any(|tab| tab.id == id) {
                    self.active_tab = Some(id);
                }
            }
            UiAction::CloseTab(id) => self.request_close_tab(id),
            UiAction::OpenTab(kind) => {
                self.open_tab(kind);
            }
            UiAction::OpenEditor(path) => {
                self.open_editor(&path);
            }
            UiAction::SendMessage(session_id) => {
                if let Err(error) = self.submit_draft(&session_id) {
                    self.set_status(StatusKind::Error, error);
                }
            }
            UiAction::CancelRun(session_id) => {
                if !self.cancel_run(&session_id) {
                    self.set_status(StatusKind::Warn, "No run in progress to cancel.");
                }
            }
            UiAction::ResolveApproval(choice) => {
                if !self.resolve_approval(choice) {
                    self.set_status(StatusKind::Warn, "No approval request is pending.");
                }
            }
            UiAction::OpenWorkspace => {
                let input = self.workspace_input.clone();
                if let Err(error) = self.set_workspace(&input) {
                    self.set_status(StatusKind::Error, error);
                }
            }
            UiAction::ToggleDir(dir) => {
                let workspace = self.workspace.clone();
                self.explorer.toggle(&workspace, &dir);
            }
            UiAction::RefreshExplorer => {
                let workspace = self.workspace.clone();
                self.explorer.reload(&workspace);
                let count = self.explorer.root_count();
                self.set_status(
                    StatusKind::Info,
                    format!("Explorer refreshed ({count} root entries via list_dir)."),
                );
            }
            UiAction::CollapseExplorer => self.explorer.collapse_all(),
            UiAction::EditorSave(tab_id) => {
                if let Err(error) = self.save_editor(tab_id) {
                    self.set_status(StatusKind::Error, format!("Save failed: {error}"));
                }
            }
            UiAction::EditorReload(tab_id) => self.reload_editor(tab_id),
            UiAction::EditorSaveAndClose(tab_id) => {
                self.pending_editor_close = None;
                match self.save_editor(tab_id) {
                    Ok(()) => {
                        let path = self
                            .editors
                            .get(&tab_id)
                            .map(|buffer| buffer.path.clone())
                            .unwrap_or_default();
                        self.close_tab(tab_id);
                        self.set_status(
                            StatusKind::Success,
                            format!("Saved {path} via write_file and closed its editor tab."),
                        );
                    }
                    Err(error) => {
                        // The tab stays open with its edits; save_editor already
                        // recorded the error status and the buffer error.
                        self.set_status(
                            StatusKind::Error,
                            format!("Save failed; the editor tab stays open: {error}"),
                        );
                    }
                }
            }
            UiAction::EditorCloseDiscard(tab_id) => {
                self.pending_editor_close = None;
                let path = self
                    .editors
                    .get(&tab_id)
                    .map(|buffer| buffer.path.clone())
                    .unwrap_or_default();
                self.close_tab(tab_id);
                self.set_status(
                    StatusKind::Warn,
                    format!("Closed {path} and discarded its unsaved changes."),
                );
            }
            UiAction::EditorCloseCancel => {
                self.pending_editor_close = None;
                self.set_status(
                    StatusKind::Info,
                    "Close cancelled; the unsaved editor changes are kept.",
                );
            }
            UiAction::DiffRefresh => self.refresh_diff(),
            UiAction::DiffSetScope(scope) => {
                self.diff.scope = scope;
                self.refresh_diff();
            }
            UiAction::DiffAddComment {
                path,
                side,
                line,
                text,
            } => match self.diff.add_comment(&path, side, line, &text) {
                Ok(id) => self.set_status(
                    StatusKind::Success,
                    format!(
                        "Review comment #{id} added on {path} ({} line {line}).",
                        side_label(side)
                    ),
                ),
                Err(error) => self.set_status(StatusKind::Error, error),
            },
            UiAction::DiffEditComment { id, text } => match self.diff.edit_comment(id, &text) {
                Ok(()) => {
                    self.set_status(StatusKind::Info, format!("Review comment #{id} updated."))
                }
                Err(error) => self.set_status(StatusKind::Error, error),
            },
            UiAction::DiffDeleteComment(id) => {
                if self.diff.delete_comment(id) {
                    self.set_status(StatusKind::Info, format!("Review comment #{id} deleted."));
                } else {
                    self.set_status(StatusKind::Warn, format!("No review comment with id {id}."));
                }
            }
            UiAction::DiffResolveComment(id) => {
                if self.diff.resolve_comment(id) {
                    self.set_status(
                        StatusKind::Success,
                        format!("Review comment #{id} resolved."),
                    );
                } else {
                    self.set_status(StatusKind::Warn, format!("No review comment with id {id}."));
                }
            }
            UiAction::DiffApply { path } => {
                let workspace = self.workspace.clone();
                let result = match &path {
                    Some(path) => self.diff.apply_path(&workspace, path),
                    None => self.diff.apply_all(&workspace).map(|_| ()),
                };
                match result {
                    Ok(()) => {
                        let message = self
                            .diff
                            .status
                            .clone()
                            .unwrap_or_else(|| "Diff applied.".to_owned());
                        self.set_status(StatusKind::Success, message);
                    }
                    Err(error) => {
                        let message = self
                            .diff
                            .status
                            .clone()
                            .unwrap_or_else(|| format!("Diff apply failed: {error}"));
                        self.set_status(StatusKind::Error, message);
                    }
                }
            }
            UiAction::DiffRevert { path } => {
                let workspace = self.workspace.clone();
                let result = match &path {
                    Some(path) => self.diff.revert_path(&workspace, path),
                    None => self.diff.revert_all(&workspace).map(|_| ()),
                };
                match result {
                    Ok(()) => {
                        let message = self
                            .diff
                            .status
                            .clone()
                            .unwrap_or_else(|| "Diff reverted.".to_owned());
                        self.set_status(StatusKind::Success, message);
                    }
                    Err(error) => {
                        let message = self
                            .diff
                            .status
                            .clone()
                            .unwrap_or_else(|| format!("Diff revert failed: {error}"));
                        self.set_status(StatusKind::Error, message);
                    }
                }
            }
            UiAction::DiffForget(path) => {
                if self.diff.forget_retained(&path) {
                    self.set_status(
                        StatusKind::Info,
                        format!("Discarded the retained review patch for `{path}`."),
                    );
                } else {
                    self.set_status(
                        StatusKind::Warn,
                        format!("No retained review patch for `{path}`."),
                    );
                }
            }
            UiAction::TerminalRun => {
                if let Err(error) = self.start_terminal_command() {
                    self.set_status(StatusKind::Error, error);
                }
            }
            UiAction::TerminalStart { rows, cols } => {
                if matches!(self.terminal_runtime.phase(), TerminalPhase::Idle) {
                    self.start_terminal(rows, cols);
                }
            }
            UiAction::TerminalRestart { rows, cols } => self.restart_terminal(rows, cols),
            UiAction::TerminalKill => self.kill_terminal(),
            UiAction::TerminalClose => self.close_terminal(),
            UiAction::TerminalMode(mode) => {
                self.terminal.mode = mode;
            }
            UiAction::BrowserRenderHtml => {
                let _ = self.render_browser_html();
            }
            UiAction::BrowserFetchUrl => {
                if let Err(error) = self.start_browser_fetch() {
                    self.browser.set_fetch_error(error.clone());
                    self.set_status(StatusKind::Error, error);
                }
            }
            UiAction::BrowserBack => {
                if let Err(error) = self.browser_back() {
                    self.report_browser_error(error);
                }
            }
            UiAction::BrowserForward => {
                if let Err(error) = self.browser_forward() {
                    self.report_browser_error(error);
                }
            }
            UiAction::BrowserReload => {
                if let Err(error) = self.browser_reload() {
                    self.report_browser_error(error);
                }
            }
            UiAction::BrowserHome => {
                if let Err(error) = self.browser_home() {
                    self.report_browser_error(error);
                }
            }
            UiAction::BrowserClickNode(node) => {
                if let Err(error) = self.click_browser_node(node) {
                    self.report_browser_error(error);
                }
            }
            UiAction::BrowserSetControlValue { node, value } => {
                if let Err(error) = self.set_browser_control_value(node, value) {
                    self.report_browser_error(error);
                }
            }
            UiAction::SelectProvider(kind) => {
                self.settings.kind = kind;
                let message = if kind.is_mock() {
                    "Next run uses the offline scripted mock provider.".to_owned()
                } else {
                    format!(
                        "Next run uses {} · configure endpoint and API key below.",
                        kind.label()
                    )
                };
                self.set_status(StatusKind::Info, message);
            }
            UiAction::ResetProviderDefaults => {
                self.settings.reset_kind(self.settings.kind);
                self.set_status(StatusKind::Info, "Endpoint reset to built-in defaults.");
            }
            UiAction::ResetAllSettings => {
                self.settings.reset_all();
                self.set_status(
                    StatusKind::Info,
                    "Provider settings reset to defaults (permission mode kept).",
                );
            }
            UiAction::RefreshPlugins => {
                self.plugins.refresh();
                if let Some(error) = self.plugins.last_error.clone() {
                    self.set_status(StatusKind::Error, format!("Plugins: {error}"));
                } else {
                    self.set_status(
                        StatusKind::Info,
                        format!(
                            "Plugin list refreshed ({} installed).",
                            self.plugins.installed.len()
                        ),
                    );
                }
            }
            UiAction::InstallPlugin => match self.plugins.install_from_input() {
                Ok(plugin) => self.set_status(
                    StatusKind::Success,
                    format!(
                        "Installed plugin {} {} ({}); it is disabled until enabled.",
                        plugin.manifest.name, plugin.manifest.version, plugin.manifest.id
                    ),
                ),
                Err(error) => {
                    self.set_status(StatusKind::Error, format!("Plugin install failed: {error}"))
                }
            },
            UiAction::SetPluginEnabled { plugin_id, enabled } => {
                match self.plugins.set_enabled(&plugin_id, enabled) {
                    Ok(()) => self.set_status(
                        StatusKind::Success,
                        format!(
                            "Plugin `{plugin_id}` {}.",
                            if enabled { "enabled" } else { "disabled" }
                        ),
                    ),
                    Err(error) => self.set_status(StatusKind::Error, format!("Plugins: {error}")),
                }
            }
            UiAction::RemovePlugin(plugin_id) => match self.plugins.remove(&plugin_id) {
                Ok(()) => self.set_status(
                    StatusKind::Success,
                    format!("Plugin `{plugin_id}` removed from the registry."),
                ),
                Err(error) => self.set_status(StatusKind::Error, format!("Plugins: {error}")),
            },
            UiAction::AddTrustedPluginKey => match self.plugins.add_trusted_key_from_input() {
                Ok(()) => self.set_status(
                    StatusKind::Success,
                    self.plugins
                        .last_message
                        .clone()
                        .unwrap_or_else(|| "Trusted signing key added.".to_owned()),
                ),
                Err(error) => {
                    self.set_status(StatusKind::Error, format!("Trusted key not added: {error}"))
                }
            },
            UiAction::RemoveTrustedPluginKey(key_id) => {
                match self.plugins.remove_trusted_key(&key_id) {
                    Ok(()) => self.set_status(
                        StatusKind::Success,
                        format!("Trusted signing key `{key_id}` removed."),
                    ),
                    Err(error) => self.set_status(
                        StatusKind::Error,
                        format!("Trusted key not removed: {error}"),
                    ),
                }
            }
            UiAction::RunPlugin => match self.plugins.start_run() {
                Ok(()) => self.set_status(
                    StatusKind::Info,
                    format!("Running plugin `{}`…", self.plugins.run_plugin_id),
                ),
                Err(error) => self.set_status(
                    StatusKind::Error,
                    format!("Plugin run not started: {error}"),
                ),
            },
            UiAction::CheckForUpdates => {
                let _ = self.check_for_updates();
            }
            UiAction::DownloadUpdate => {
                let _ = self.download_update();
            }
            UiAction::StageUpdate => {
                let _ = self.stage_update();
            }
            UiAction::DiscardStagedUpdate => {
                let _ = self.discard_staged_update();
            }
        }
        // Persist provider/workspace changes made by this action (a no-op when
        // nothing persistable changed or the app is in-memory).
        self.save_settings_if_changed();
        self.report_persistence_status(failures_before);
    }
}

/// Validate a workspace path for the permission policy and canonicalise it.
fn resolve_workspace(requested: &Path) -> (PathBuf, Option<String>) {
    match PermissionPolicy::new(PermissionMode::ReadOnly, requested) {
        Ok(policy) => (policy.workspace_root().to_path_buf(), None),
        Err(error) => (
            requested.to_path_buf(),
            Some(format!("Workspace is not usable: {error}")),
        ),
    }
}

fn current_dir_or_dot() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Build the store record for a UI session, preserving UI-only fields in
/// `Session.metadata`.
fn session_record(view: &SessionView, workspace: &Path) -> Session {
    let mut metadata = BTreeMap::new();
    metadata.insert(META_SHORT.to_owned(), view.short.clone());
    metadata.insert(META_AUTO_TITLE.to_owned(), view.auto_title.to_string());
    metadata.insert(META_RUN_COUNTER.to_owned(), view.run_counter.to_string());
    if let Some(summary) = &view.last_run_summary {
        metadata.insert(META_LAST_RUN_SUMMARY.to_owned(), summary.clone());
    }
    Session {
        id: view.id.clone(),
        title: if view.title == "New session" {
            None
        } else {
            Some(view.title.clone())
        },
        workspace_root: Some(workspace.to_path_buf()),
        model: None,
        created_at_ms: view.created_at_ms,
        updated_at_ms: now_unix_millis(),
        metadata,
    }
}

/// Allocate the next unused short session handle (`s1`, `s2`, ...).
fn allocate_short(next_short: &mut u64, used: &mut BTreeSet<String>) -> String {
    loop {
        let candidate = format!("s{}", *next_short);
        *next_short += 1;
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
}

/// Rebuild a [`SessionView`] from persisted records.
///
/// The timeline is replayed from each run's stored event stream (the same
/// [`SessionView::apply_event`] the live path uses) with the event's recorded
/// timestamp. A run without events falls back to the canonical transcript
/// messages, and a session without any runs renders its transcript directly.
fn restore_session_view(
    session: Session,
    messages: Vec<Message>,
    runs: Vec<Run>,
    events: Vec<Vec<EventRecord>>,
    next_short: &mut u64,
    used_shorts: &mut BTreeSet<String>,
) -> SessionView {
    let metadata = &session.metadata;
    let stored_short = metadata
        .get(META_SHORT)
        .map(|short| short.trim().to_owned())
        .filter(|short| !short.is_empty() && !used_shorts.contains(short));
    let short = match stored_short {
        Some(short) => {
            if let Some(number) = short
                .strip_prefix('s')
                .and_then(|digits| digits.parse::<u64>().ok())
            {
                *next_short = (*next_short).max(number.saturating_add(1));
            }
            used_shorts.insert(short.clone());
            short
        }
        None => allocate_short(next_short, used_shorts),
    };
    let title = session
        .title
        .clone()
        .unwrap_or_else(|| "New session".to_owned());
    let auto_title = metadata
        .get(META_AUTO_TITLE)
        .and_then(|value| value.parse::<bool>().ok())
        .unwrap_or(title == "New session");
    let run_counter = metadata
        .get(META_RUN_COUNTER)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
        .max(runs.len() as u64);
    let last_run_summary = metadata.get(META_LAST_RUN_SUMMARY).cloned();

    let mut view = SessionView {
        id: session.id.clone(),
        short,
        title,
        created_at_ms: session.created_at_ms,
        messages: Vec::new(),
        timeline: Vec::new(),
        status: SessionStatus::Idle,
        active_run: None,
        run_counter,
        usage: Usage::default(),
        draft: String::new(),
        last_error: None,
        auto_title,
        last_run_summary,
    };

    let mut consumed = vec![false; messages.len()];
    if runs.is_empty() {
        for (index, message) in messages.iter().enumerate() {
            if message.role == Role::User {
                push_restored_user(&mut view, message);
            } else {
                apply_restored_message(&mut view, message);
            }
            consumed[index] = true;
        }
    } else {
        for (run_index, run) in runs.iter().enumerate() {
            for (index, message) in messages.iter().enumerate() {
                if !consumed[index]
                    && message.role == Role::User
                    && message.run_id.as_ref() == Some(&run.id)
                {
                    push_restored_user(&mut view, message);
                    consumed[index] = true;
                }
            }
            let run_events: &[EventRecord] =
                events.get(run_index).map(Vec::as_slice).unwrap_or(&[]);
            if run_events.is_empty() {
                // No event stream (older data): render this run's transcript
                // messages instead.
                for (index, message) in messages.iter().enumerate() {
                    if consumed[index] || message.role == Role::User {
                        continue;
                    }
                    if message.run_id.as_ref() == Some(&run.id) {
                        apply_restored_message(&mut view, message);
                        consumed[index] = true;
                    }
                }
            } else {
                // Messages of a replayed run are already represented by its
                // events; make sure the transcript fallback does not add them
                // again below.
                for (index, message) in messages.iter().enumerate() {
                    if message.role != Role::User && message.run_id.as_ref() == Some(&run.id) {
                        consumed[index] = true;
                    }
                }
                for record in run_events {
                    view.apply_event(&record.event, record.at_ms);
                }
            }
        }
        // User turns that never produced a run event (for example a worker
        // that failed to spawn or a crash before the runtime started).
        for (index, message) in messages.iter().enumerate() {
            if !consumed[index] && message.role == Role::User {
                push_restored_user(&mut view, message);
                consumed[index] = true;
            }
        }
        // Any remaining non-user message without a matching run (legacy data).
        for (index, message) in messages.iter().enumerate() {
            if !consumed[index] {
                apply_restored_message(&mut view, message);
            }
        }
    }

    if let Some(last) = runs.last() {
        view.usage = last.usage;
        view.status = match last.status {
            RunStatus::Completed => SessionStatus::Completed,
            RunStatus::Failed => SessionStatus::Failed,
            RunStatus::Cancelled => SessionStatus::Cancelled,
            // A run that was still active when the process stopped has no
            // worker behind it any more.
            _ => SessionStatus::Idle,
        };
        if last.status == RunStatus::Failed {
            if let Some(error) = &last.error {
                view.last_error = Some(error.clone());
            }
        }
    }
    view.messages = messages;
    view
}

fn push_restored_user(view: &mut SessionView, message: &Message) {
    view.timeline.push(TimelineItem::UserMessage {
        text: message.text_content(),
        at_ms: message.created_at_ms,
    });
}

/// Render one canonical transcript message as timeline rows (transcript
/// fallback used when a run has no persisted events).
fn apply_restored_message(view: &mut SessionView, message: &Message) {
    let at_ms = message.created_at_ms;
    match message.role {
        Role::System => {}
        Role::User => push_restored_user(view, message),
        Role::Assistant => {
            for block in &message.content {
                match block {
                    Content::Text { text } => {
                        if !text.is_empty() {
                            view.timeline.push(TimelineItem::AssistantText {
                                message_id: message.id.clone(),
                                text: text.clone(),
                                streaming: false,
                                at_ms,
                            });
                        }
                    }
                    Content::ToolCall {
                        id,
                        name,
                        arguments,
                    } => view.timeline.push(TimelineItem::ToolCall(ToolCallView {
                        run_id: message.run_id.clone(),
                        call_id: id.clone(),
                        name: name.clone(),
                        arguments: arguments.clone(),
                        result: None,
                    })),
                    Content::ToolResult {
                        call_id,
                        content,
                        is_error,
                    } => attach_restored_result(view, call_id, content, *is_error, at_ms),
                }
            }
        }
        Role::Tool => {
            for block in &message.content {
                if let Content::ToolResult {
                    call_id,
                    content,
                    is_error,
                } = block
                {
                    attach_restored_result(view, call_id, content, *is_error, at_ms);
                }
            }
        }
    }
}

fn attach_restored_result(
    view: &mut SessionView,
    call_id: &ToolCallId,
    content: &str,
    is_error: bool,
    at_ms: u64,
) {
    for item in view.timeline.iter_mut().rev() {
        if let TimelineItem::ToolCall(call) = item {
            if &call.call_id == call_id && call.result.is_none() {
                call.result = Some(ToolResultView {
                    content: content.to_owned(),
                    is_error,
                });
                return;
            }
        }
    }
    view.timeline.push(TimelineItem::Notice {
        text: format!("Unmatched tool result for {call_id}: {content}"),
        at_ms,
    });
}

/// Case-insensitive substring match over the searchable parts of a message
/// (mirrors `RedbStore`'s search fields).
fn message_matches_query(message: &Message, needle: &str) -> bool {
    message.content.iter().any(|block| match block {
        Content::Text { text } => text.to_lowercase().contains(needle),
        Content::ToolCall {
            name, arguments, ..
        } => {
            name.to_lowercase().contains(needle)
                || arguments.to_string().to_lowercase().contains(needle)
        }
        Content::ToolResult { content, .. } => content.to_lowercase().contains(needle),
    })
}

/// One-line preview of a message for the sidebar search results.
pub fn message_preview(message: &Message, max_chars: usize) -> String {
    let text = message.text_content();
    let source = if text.trim().is_empty() {
        message
            .content
            .iter()
            .find_map(|block| match block {
                Content::ToolResult { content, .. } => Some(content.as_str()),
                Content::ToolCall { name, .. } => Some(name.as_str()),
                Content::Text { .. } => None,
            })
            .unwrap_or("")
    } else {
        text.as_str()
    };
    let collapsed = source.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut preview: String = collapsed
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    preview.push('…');
    preview
}

fn apply_outcome(
    session: &mut SessionView,
    outcome: RunOutcome,
    error: Option<String>,
    summary: String,
) {
    session.messages = outcome.messages;
    session.usage = outcome.usage;
    session.status = match outcome.status {
        RunStatus::Completed => SessionStatus::Completed,
        RunStatus::Cancelled => SessionStatus::Cancelled,
        RunStatus::Failed => SessionStatus::Failed,
        _ => SessionStatus::Idle,
    };
    if let Some(error) = error {
        session.last_error = Some(error);
    }
    session.last_run_summary = Some(summary);
}

/// Human label of a runtime run status.
pub fn run_status_label(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Queued => "queued",
        RunStatus::Running => "running",
        RunStatus::WaitingForPermission => "waiting for permission",
        RunStatus::Completed => "completed",
        RunStatus::Failed => "failed",
        RunStatus::Cancelled => "cancelled",
    }
}

/// Short one-line summary of a permission request.
pub fn request_summary(request: &PermissionRequest) -> String {
    match &request.target {
        PermissionTarget::Path { path } => {
            format!("{} `{}`", request.capability, path.display())
        }
        PermissionTarget::Command { program, args, .. } => {
            if args.is_empty() {
                format!("execute `{program}`")
            } else {
                format!("execute `{program} {}`", args.join(" "))
            }
        }
    }
}

/// Text for a permission decision badge.
pub fn permission_decision_text(decision: &PermissionDecision) -> String {
    match decision {
        PermissionDecision::Allow => "Allowed".to_owned(),
        PermissionDecision::Deny { reason } => format!("Denied: {reason}"),
        PermissionDecision::Ask { reason } => format!("Asking: {}", ask_reason_text(reason)),
    }
}

/// Human description of why the policy asks the user.
pub fn ask_reason_text(reason: &AskReason) -> String {
    match reason {
        AskReason::OutsideWorkspace { path } => {
            format!("the target is outside the workspace ({})", path.display())
        }
        AskReason::ExecuteRequiresApproval => {
            "the permission mode requires approval for command execution".to_owned()
        }
    }
}

/// Label for a user's approval choice.
pub fn permission_choice_label(choice: &UserPermissionChoice) -> &'static str {
    match choice {
        UserPermissionChoice::AllowOnce => "allowed once",
        UserPermissionChoice::AllowAlways => "allowed always",
        UserPermissionChoice::Deny => "denied",
    }
}

/// Human label of a timeline run status.
pub fn run_finished_label(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Completed => "completed",
        RunStatus::Cancelled => "cancelled",
        RunStatus::Failed => "failed",
        RunStatus::Queued => "queued",
        RunStatus::Running => "running",
        RunStatus::WaitingForPermission => "waiting for permission",
    }
}

/// Content block summary used when windowing a canonical transcript (not
/// currently rendered; kept for tests of message round-tripping).
pub fn message_text(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            Content::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("")
}
