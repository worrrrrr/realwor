//! Worker-thread bridge between the UI and the real agent stack.
//!
//! * Runs are executed on a dedicated thread with the real
//!   [`realwor_runtime::AgentRuntime`], the real provider adapters
//!   ([`realwor_providers`]) and the real tools ([`realwor_tools`]).
//! * Live [`AgentEvent`]s are sent to the UI over an `mpsc` channel and are
//!   applied to the session timeline as they arrive (no simulated streaming).
//! * Permission prompts block the run thread inside a [`UiApprovalHandler`]
//!   until the user answers the approval dialog in the UI (or cancels the run).
//! * One-shot shell commands and plain-HTTP page fetches also run on worker
//!   threads so the immediate-mode UI never blocks on I/O.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use realwor_agent_core::{
    AgentError, AgentEvent, CancellationToken, FinishReason, Message, PermissionPolicy,
    PermissionRequest, PermissionRule, PermissionTarget, Provider, ProviderEvent, RunId, SessionId,
    Tool, ToolCallId, ToolContext, ToolResult, Usage, UserPermissionChoice,
};
use realwor_providers::{
    AnthropicProvider, MockProvider, OllamaProvider, OpenAiProvider, ProviderConfig,
};
use realwor_runtime::{
    AgentRuntime, ApprovalError, ApprovalHandler, CommandPermission, FnPermission, PathPermission,
    RunOutcome, RunSpec,
};
use realwor_tools::{
    EditFileTool, GitTool, GlobTool, GrepTool, ListDirTool, ReadFileTool, ShellTool, WriteFileTool,
};
use realwor_updater::{AvailableUpdate, DownloadedUpdate, Updater};
use realwor_web::{CookieJar, LoadedPage, PageLoader, Url};

use crate::provider::{ProviderKind, ProviderSettings};
use crate::storage::SharedStore;

/// Messages sent from worker threads to the UI thread.
pub enum BackendMessage {
    /// One live agent event for a run.
    Agent {
        /// Session containing the run.
        session_id: SessionId,
        /// Event emitted by the runtime.
        event: AgentEvent,
    },
    /// The runtime is blocked waiting for the user's permission decision.
    ApprovalRequest {
        /// Session containing the run.
        session_id: SessionId,
        /// Run waiting for approval.
        run_id: RunId,
        /// The request to show in the approval dialog.
        request: PermissionRequest,
        /// Oneshot channel the approval handler is blocked on.
        responder: Sender<UserPermissionChoice>,
    },
    /// A run finished (or could not be started).
    RunCompleted {
        /// Session containing the run.
        session_id: SessionId,
        /// Run id.
        run_id: RunId,
        /// Terminal outcome from the runtime, when the run executed.
        outcome: Option<RunOutcome>,
        /// Infrastructure error (policy/provider setup, worker panic, ...).
        error: Option<String>,
    },
    /// A terminal-panel command finished.
    ShellFinished {
        /// Terminal sequence number the result belongs to.
        seq: u64,
        /// Result of `ShellTool::call`.
        result: Result<ToolResult, String>,
    },
    /// A browser URL fetch finished.
    BrowserFetched {
        /// Fetch sequence number the result belongs to.
        seq: u64,
        /// URL that was fetched.
        url: String,
        /// Loaded page or error text.
        result: Result<LoadedPage, String>,
    },
    /// An update manifest check finished.
    UpdateChecked {
        /// Check sequence number the result belongs to.
        seq: u64,
        /// Manifest URL that was checked.
        url: String,
        /// The newer update for this target, `None` when already current, or an
        /// error text.
        result: Result<Option<AvailableUpdate>, String>,
    },
    /// An update asset download (and SHA-256/size verification) finished.
    UpdateDownloaded {
        /// Download sequence number the result belongs to.
        seq: u64,
        /// Verified downloaded update or an error text.
        result: Result<DownloadedUpdate, String>,
    },
}

/// Everything a run worker needs. Built by `AppState::start_run`.
pub struct RunRequest {
    /// Session containing the run.
    pub session_id: SessionId,
    /// Run id.
    pub run_id: RunId,
    /// Model id for the run.
    pub model: String,
    /// Transcript before the run (includes the triggering user message).
    pub messages: Vec<Message>,
    /// The triggering user prompt (used only to pick the mock script).
    pub prompt: String,
    /// Provider, model and permission settings snapshot.
    pub settings: ProviderSettings,
    /// Workspace root.
    pub workspace: PathBuf,
    /// "Allow always" rules remembered by the UI from earlier runs.
    pub allow_rules: Vec<PermissionRule>,
    /// Cancellation token shared with the UI.
    pub cancellation: CancellationToken,
    /// Channel back to the UI.
    pub tx: Sender<BackendMessage>,
    /// Durable store shared with the UI, when the app runs with a data
    /// directory. The runtime persists runs, produced messages and events
    /// through it (`AgentRuntime::run_with_store`); locks are taken per store
    /// operation, never for the whole run.
    pub store: Option<SharedStore>,
}

// ---------------------------------------------------------------------------
// Approval handler
// ---------------------------------------------------------------------------

/// Blocks the run thread until the UI answers the approval dialog.
struct UiApprovalHandler {
    tx: Sender<BackendMessage>,
    cancellation: CancellationToken,
    session_id: SessionId,
    run_id: RunId,
}

impl ApprovalHandler for UiApprovalHandler {
    fn approve(&self, request: &PermissionRequest) -> Result<UserPermissionChoice, ApprovalError> {
        let (responder, response) = mpsc::channel();
        let prompt = BackendMessage::ApprovalRequest {
            session_id: self.session_id.clone(),
            run_id: self.run_id.clone(),
            request: request.clone(),
            responder,
        };
        if self.tx.send(prompt).is_err() {
            return Err(ApprovalError::unavailable(
                "the UI event channel is closed (window closed?)",
            ));
        }
        loop {
            if self.cancellation.is_cancelled() {
                return Err(ApprovalError::Cancelled);
            }
            match response.recv_timeout(Duration::from_millis(25)) {
                Ok(choice) => return Ok(choice),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(ApprovalError::unavailable(
                        "the approval dialog was dismissed without an answer",
                    ))
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tools + permission plans
// ---------------------------------------------------------------------------

/// Register the eight built-in tools with permission plans that mirror their
/// real arguments (paths for file tools, command line for the shell tool, git
/// subcommand + optional path for the git tool).
pub fn register_builtin_tools(runtime: &mut AgentRuntime) -> Result<(), AgentError> {
    runtime.register_tool(
        Arc::new(ReadFileTool::new()),
        PathPermission::read("path").with_reason("read a workspace file"),
    )?;
    runtime.register_tool(
        Arc::new(WriteFileTool::new()),
        PathPermission::write("path").with_reason("create or replace a workspace file"),
    )?;
    runtime.register_tool(
        Arc::new(EditFileTool::new()),
        PathPermission::write("path").with_reason("edit a workspace file"),
    )?;
    runtime.register_tool(
        Arc::new(ListDirTool::new()),
        PathPermission::read("path")
            .workspace_default()
            .with_reason("list a workspace directory"),
    )?;
    runtime.register_tool(
        Arc::new(GlobTool::new()),
        PathPermission::read("path")
            .workspace_default()
            .with_reason("search workspace file names"),
    )?;
    runtime.register_tool(
        Arc::new(GrepTool::new()),
        PathPermission::read("path")
            .workspace_default()
            .with_reason("search workspace file contents"),
    )?;
    // `shell` executes `command` through the platform shell when `args` is
    // absent, so the policy target's program string is the whole command line.
    runtime.register_tool(
        Arc::new(ShellTool::new()),
        CommandPermission::new()
            .with_fields("command", "args", "cwd")
            .with_reason("run a shell command"),
    )?;
    // The read-only git tool: optional path read + a `git <subcommand>` command.
    runtime.register_tool(
        Arc::new(GitTool::new()),
        FnPermission::new(|call| {
            let mut requests = Vec::new();
            if let Some(path) = call.arguments.get("path").and_then(|value| value.as_str()) {
                requests.push(PermissionRequest::read_path(path));
            }
            let subcommand = call
                .arguments
                .get("command")
                .and_then(|value| value.as_str())
                .unwrap_or("status")
                .to_owned();
            requests.push(PermissionRequest::execute(
                "git",
                [subcommand],
                call.workspace_root.clone(),
            ));
            Ok(requests)
        }),
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Provider construction + mock scripting
// ---------------------------------------------------------------------------

/// Build the provider for a run. Returns an error string instead of panicking.
pub fn build_provider(
    settings: &ProviderSettings,
    prompt: &str,
) -> Result<Arc<dyn Provider>, String> {
    settings.validate()?;
    let endpoint = settings.active();
    match settings.kind {
        ProviderKind::Mock => Ok(Arc::new(mock_provider_for_prompt(
            endpoint.model.trim(),
            prompt,
        ))),
        ProviderKind::OpenAiCompatible => {
            let config = ProviderConfig::new(endpoint.base_url.trim(), endpoint.model.trim())
                .with_api_key(endpoint.api_key.trim());
            Ok(Arc::new(OpenAiProvider::new(config)))
        }
        ProviderKind::Anthropic => {
            let config = ProviderConfig::new(endpoint.base_url.trim(), endpoint.model.trim())
                .with_api_key(endpoint.api_key.trim());
            Ok(Arc::new(AnthropicProvider::new(config)))
        }
        ProviderKind::Ollama => {
            let config = ProviderConfig::new(endpoint.base_url.trim(), endpoint.model.trim());
            Ok(Arc::new(OllamaProvider::new(config)))
        }
    }
}

/// Build a fresh offline [`MockProvider`] with scripts tailored to the prompt.
///
/// Recognised demo commands:
/// * `/list` (or `/ls`) — requests a real `list_dir` tool call, then replies;
/// * `/shell <command>` — requests a real `shell` tool call (which asks for
///   approval under `WorkspaceWrite`), then replies;
/// * anything else — streams a scripted echo reply in several chunks.
pub fn mock_provider_for_prompt(model: &str, prompt: &str) -> MockProvider {
    let model = if model.trim().is_empty() {
        "mock-model"
    } else {
        model.trim()
    };
    let provider = MockProvider::new().with_model(model);
    let trimmed = prompt.trim();
    let lower = trimmed.to_ascii_lowercase();

    if lower == "/shell" || lower.starts_with("/shell ") || lower.starts_with("/shell\n") {
        let command = trimmed
            .get("/shell".len()..)
            .unwrap_or("")
            .trim()
            .to_owned();
        if !command.is_empty() {
            queue_tool_script(
                &provider,
                "shell",
                "call_mock_shell_1",
                &serde_json::json!({ "command": command }),
            );
            provider.push_events(vec![
                ProviderEvent::TextDelta {
                    delta: "The mock provider requested the real shell tool. ".to_owned(),
                },
                ProviderEvent::TextDelta {
                    delta:
                        "This scripted reply ends here; the tool result above is the real outcome."
                            .to_owned(),
                },
                ProviderEvent::Finished {
                    finish_reason: FinishReason::Stop,
                    usage: Usage::new(18, 24),
                },
            ]);
            return provider;
        }
        provider.push_events(text_script(
            "The /shell demo needs a command: type `/shell echo hello` for example. \
             The mock provider then requests a real shell tool call, which asks for approval \
             in Workspace write mode.",
        ));
        return provider;
    }

    if lower == "/list"
        || lower == "/ls"
        || lower.starts_with("/list ")
        || lower.starts_with("/ls ")
        || lower.starts_with("/list\n")
    {
        queue_tool_script(
            &provider,
            "list_dir",
            "call_mock_list_1",
            &serde_json::json!({ "path": "." }),
        );
        provider.push_events(vec![
            ProviderEvent::TextDelta {
                delta: "The mock provider listed the workspace with the real list_dir tool. "
                    .to_owned(),
            },
            ProviderEvent::TextDelta {
                delta: "The entries above come from the filesystem; this text is scripted."
                    .to_owned(),
            },
            ProviderEvent::Finished {
                finish_reason: FinishReason::Stop,
                usage: Usage::new(21, 20),
            },
        ]);
        return provider;
    }

    let answer = format!(
        "MockProvider (offline, no network) received {} character(s):\n\n{}\n\nThis reply is scripted, not a model completion. Open the Settings tab to configure a real provider (OpenAI-compatible, Anthropic or Ollama), or try the demo commands: /list calls the real list_dir tool, and /shell <command> requests approval for a real shell tool call.",
        trimmed.chars().count(),
        trimmed
    );
    provider.push_events(text_script(&answer));
    provider
}

fn queue_tool_script(
    provider: &MockProvider,
    tool_name: &str,
    call_id: &str,
    arguments: &serde_json::Value,
) {
    provider.push_events(vec![
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some(ToolCallId::from(call_id)),
            name: Some(tool_name.to_owned()),
            arguments_delta: arguments.to_string(),
        },
        ProviderEvent::Finished {
            finish_reason: FinishReason::ToolCalls,
            usage: Usage::new(16, 9),
        },
    ]);
}

/// Turn a text into a scripted stream of `TextDelta`s (three chunks) followed
/// by `Finished`.
fn text_script(text: &str) -> Vec<ProviderEvent> {
    let chars: Vec<char> = text.chars().collect();
    let chunks = 3usize;
    let size = chars.len().div_ceil(chunks).max(1);
    let mut events = Vec::new();
    for slice in chars.chunks(size) {
        let delta: String = slice.iter().collect();
        events.push(ProviderEvent::TextDelta { delta });
    }
    events.push(ProviderEvent::Finished {
        finish_reason: FinishReason::Stop,
        usage: Usage::new(16, chars.len() as u64),
    });
    events
}

// ---------------------------------------------------------------------------
// Workers
// ---------------------------------------------------------------------------

/// Spawn the worker thread for one run.
///
/// Returns `Err` only if the thread could not be spawned; in that case a
/// `RunCompleted` error message is also queued on the channel so the UI never
/// stays in a "running" state.
pub fn spawn_run(request: RunRequest) -> Result<(), String> {
    let tx = request.tx.clone();
    let session_id = request.session_id.clone();
    let run_id = request.run_id.clone();
    let thread_name = format!("realwor-run-{}", short_id(run_id.as_str()));
    std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let RunRequest {
                session_id,
                run_id,
                model,
                messages,
                prompt,
                settings,
                workspace,
                allow_rules,
                cancellation,
                tx,
                store,
            } = request;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execute_run(
                    &session_id,
                    &run_id,
                    &model,
                    &messages,
                    &prompt,
                    &settings,
                    &workspace,
                    &allow_rules,
                    &cancellation,
                    &tx,
                    store,
                )
            }));
            let failure = match result {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(payload) => Some(format!(
                    "run worker panicked: {}",
                    panic_message(payload.as_ref())
                )),
            };
            if let Some(error) = failure {
                let _ = tx.send(BackendMessage::RunCompleted {
                    session_id,
                    run_id,
                    outcome: None,
                    error: Some(error),
                });
            }
        })
        .map(|_handle| ())
        .map_err(|error| {
            let message = format!("could not spawn run worker thread: {error}");
            let _ = tx.send(BackendMessage::RunCompleted {
                session_id,
                run_id,
                outcome: None,
                error: Some(message.clone()),
            });
            message
        })
}

#[allow(clippy::too_many_arguments)]
fn execute_run(
    session_id: &SessionId,
    run_id: &RunId,
    model: &str,
    messages: &[Message],
    prompt: &str,
    settings: &ProviderSettings,
    workspace: &Path,
    allow_rules: &[PermissionRule],
    cancellation: &CancellationToken,
    tx: &Sender<BackendMessage>,
    store: Option<SharedStore>,
) -> Result<(), String> {
    let mut policy = PermissionPolicy::new(settings.permission_mode, workspace)
        .map_err(|error| format!("invalid workspace for the permission policy: {error}"))?;
    // Remembered allow rules built by the UI (path/command prefixes) are
    // resolved by the policy exactly like rules remembered in-run. Invalid
    // rules (e.g. from an older workspace root) are ignored fail-closed.
    for rule in allow_rules {
        let _ = policy.add_rule(rule.clone());
    }
    let provider = build_provider(settings, prompt)?;
    let approval = Arc::new(UiApprovalHandler {
        tx: tx.clone(),
        cancellation: cancellation.clone(),
        session_id: session_id.clone(),
        run_id: run_id.clone(),
    });
    let mut runtime = AgentRuntime::new(provider, policy).with_approval_handler(approval);
    register_builtin_tools(&mut runtime)
        .map_err(|error| format!("could not register tools: {error}"))?;

    let spec = RunSpec::new(
        session_id.clone(),
        run_id.clone(),
        model.to_owned(),
        messages.to_vec(),
    )
    .with_cancellation(cancellation.clone());
    let mut sink = |event: &AgentEvent| {
        let _ = tx.send(BackendMessage::Agent {
            session_id: session_id.clone(),
            event: event.clone(),
        });
    };
    let outcome = match store {
        Some(mut shared) => {
            // The runtime is the single writer of runs, produced messages and
            // events for a run; SharedStore locks the redb store per operation.
            let outcome = runtime.run_with_store(spec, &mut shared, &mut sink);
            // Release our store handle before telling the UI the run finished,
            // so a restart-style reopen immediately after completion cannot
            // race a lingering worker handle on the database file.
            drop(shared);
            outcome
        }
        None => runtime.run(spec, &mut sink),
    };
    let _ = tx.send(BackendMessage::RunCompleted {
        session_id: session_id.clone(),
        run_id: run_id.clone(),
        outcome: Some(outcome),
        error: None,
    });
    Ok(())
}

/// Run one terminal-panel command on a worker thread.
pub fn spawn_shell(
    workspace: PathBuf,
    seq: u64,
    command: String,
    cwd: String,
    timeout_secs: u64,
    tx: Sender<BackendMessage>,
) {
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let tool = ShellTool::new();
            let context = ToolContext::new(workspace);
            let arguments = serde_json::json!({
                "command": command,
                "cwd": cwd,
                "timeout_secs": timeout_secs,
            });
            tool.call(arguments, &context)
                .map_err(|error| error.to_string())
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => Err(format!(
                "shell worker panicked: {}",
                panic_message(payload.as_ref())
            )),
        };
        let _ = tx.send(BackendMessage::ShellFinished { seq, result });
    });
}

/// What a browser worker thread should load.
#[derive(Debug, Clone)]
pub enum BrowserFetchTarget {
    /// Fetch an absolute `http://`/`https://` URL with `PageLoader::load_url`
    /// (typed address-bar URLs, Reload, Back/Forward history traversal).
    Url(String),
    /// Resolve an `href` against `base_url` and load it with
    /// `PageLoader::load_link` (anchor clicks and script navigation requests).
    Link {
        /// Base URL of the document that requested the navigation (the final
        /// URL after redirects), if any.
        base_url: Option<Url>,
        /// The reference as written in the `href` attribute or by the script.
        href: String,
    },
}

impl BrowserFetchTarget {
    /// The string reported back in [`BackendMessage::BrowserFetched::url`].
    pub fn label(&self) -> String {
        match self {
            Self::Url(url) => url.clone(),
            Self::Link { href, .. } => href.clone(),
        }
    }
}

/// Fetch and load a plain-HTTP page on a worker thread.
pub fn spawn_browser_fetch(url: String, seq: u64, tx: Sender<BackendMessage>) {
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let loader = PageLoader::default();
            loader.load_url(&url).map_err(|error| error.to_string())
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => Err(format!(
                "browser loader panicked: {}",
                panic_message(payload.as_ref())
            )),
        };
        let _ = tx.send(BackendMessage::BrowserFetched { seq, url, result });
    });
}

/// Load a browser document on a worker thread, sharing `cookies` between this
/// page load, its external resources, and the `BrowserRuntime` that later runs
/// the page's scripts (`fetch` uses the same jar).
///
/// A link target goes through `PageLoader::load_link` (which resolves the
/// reference before any network I/O); other targets go through
/// `PageLoader::load_url`.
pub fn spawn_browser_navigation(
    target: BrowserFetchTarget,
    cookies: Arc<Mutex<CookieJar>>,
    seq: u64,
    tx: Sender<BackendMessage>,
) {
    let url = target.label();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut loader = PageLoader::default();
            loader.cookies = cookies;
            match &target {
                BrowserFetchTarget::Url(url) => loader.load_url(url),
                BrowserFetchTarget::Link { base_url, href } => {
                    loader.load_link(base_url.as_ref(), href)
                }
            }
            .map_err(|error| error.to_string())
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => Err(format!(
                "browser loader panicked: {}",
                panic_message(payload.as_ref())
            )),
        };
        let _ = tx.send(BackendMessage::BrowserFetched { seq, url, result });
    });
}

/// Check an update manifest on a worker thread (`realwor_updater::Updater`).
pub fn spawn_update_check(manifest_url: String, seq: u64, tx: Sender<BackendMessage>) {
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let updater = Updater::new(
                crate::update::current_version(),
                crate::update::current_target(),
            );
            updater
                .check(&manifest_url)
                .map_err(|error| error.to_string())
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => Err(format!(
                "update check worker panicked: {}",
                panic_message(payload.as_ref())
            )),
        };
        let _ = tx.send(BackendMessage::UpdateChecked {
            seq,
            url: manifest_url,
            result,
        });
    });
}

/// Download and verify an update asset on a worker thread.
pub fn spawn_update_download(available: AvailableUpdate, seq: u64, tx: Sender<BackendMessage>) {
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let updater = Updater::new(
                crate::update::current_version(),
                crate::update::current_target(),
            );
            updater
                .download(&available)
                .map_err(|error| error.to_string())
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => Err(format!(
                "update download worker panicked: {}",
                panic_message(payload.as_ref())
            )),
        };
        let _ = tx.send(BackendMessage::UpdateDownloaded { seq, result });
    });
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

/// Compact id fragment used in worker thread names and derived run ids.
pub fn short_id(id: &str) -> String {
    let tail: String = id
        .chars()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    tail
}

/// Remember an "allow always" user choice as a policy rule for future runs.
///
/// Mirrors the runtime's own rule shape: an allow rule over the requested path
/// prefix or command prefix, limited to the requested capability. The policy
/// re-validates the rule (mode ceiling, outside-workspace writes) when it is
/// added on the next run, so this can only weaken behaviour where the mode
/// would have asked anyway.
pub fn allow_rule_for_request(request: &PermissionRequest) -> Option<PermissionRule> {
    use realwor_agent_core::{RuleEffect, RuleScope};
    let scope = match &request.target {
        PermissionTarget::Path { path } => RuleScope::PathPrefix { path: path.clone() },
        PermissionTarget::Command { program, args, .. } => RuleScope::CommandPrefix {
            program: program.clone(),
            args_prefix: args.clone(),
        },
    };
    Some(PermissionRule {
        effect: RuleEffect::Allow,
        scope,
        capability: Some(request.capability),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_script_plain_prompt_streams_three_deltas_then_finishes() {
        let events = text_script("hello world");
        assert_eq!(events.len(), 4);
        assert!(matches!(events[0], ProviderEvent::TextDelta { .. }));
        assert!(matches!(
            events.last(),
            Some(ProviderEvent::Finished {
                finish_reason: FinishReason::Stop,
                ..
            })
        ));
    }

    #[test]
    fn mock_provider_queues_list_dir_tool_call_for_slash_list() {
        let provider = mock_provider_for_prompt("mock-model", "/list");
        assert_eq!(provider.pending_scripts(), 2);
    }

    #[test]
    fn allow_rule_mirrors_path_and_command_targets() {
        let path_request = PermissionRequest::write_path("notes.txt");
        let rule = allow_rule_for_request(&path_request).unwrap();
        assert!(matches!(
            rule.scope,
            realwor_agent_core::RuleScope::PathPrefix { .. }
        ));

        let command_request = PermissionRequest::execute("cargo", ["test"], ".");
        let rule = allow_rule_for_request(&command_request).unwrap();
        match rule.scope {
            realwor_agent_core::RuleScope::CommandPrefix {
                program,
                args_prefix,
            } => {
                assert_eq!(program, "cargo");
                assert_eq!(args_prefix, vec!["test".to_owned()]);
            }
            other => panic!("unexpected scope: {other:?}"),
        }
    }
}
