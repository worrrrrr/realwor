//! Headless view tests using `egui_kittest`: the real `RealworApp`
//! (`eframe::App`) is driven in a headless egui context through AccessKit.
//! No window, no GPU and no display server are needed.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_ui::state::{
    SessionStatus, TabKind, TerminalMode, TimelineItem, ToolCallStatus, UiAction,
};
use realwor_ui::terminal::TerminalPhase;
use realwor_ui::RealworApp;

static VIEW_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestWorkspace {
    path: PathBuf,
}

impl TestWorkspace {
    fn new(name: &str) -> Self {
        let counter = VIEW_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "realwor-ui-view-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create view test workspace");
        Self { path }
    }

    fn write(&self, relative: &str, content: &str) {
        let full = self.path.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(full, content).expect("write test file");
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn harness(workspace: &TestWorkspace) -> Harness<'static, RealworApp> {
    let path = workspace.path.clone();
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_max_steps(120)
        // Headless tests use egui's bundled fonts only (no system font
        // provider); symbols such as ●/▸/▾/× may be missing there while the
        // real app gets them from the system font provider.
        .allow_missing_glyphs()
        .build_eframe(move |cc| RealworApp::new(cc, path))
}

/// Step the real app frame-by-frame until `condition` holds (or fail).
fn step_until(
    harness: &mut Harness<'static, RealworApp>,
    max_steps: usize,
    mut condition: impl FnMut(&RealworApp) -> bool,
) {
    for _ in 0..max_steps {
        harness.step();
        if condition(harness.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let state = harness.state().state();
    panic!(
        "condition not reached within {max_steps} steps: pending={} session_status={:?} run_counter={:?} timeline={:?} status={:?}",
        state.pending_approval.is_some(),
        state.active_session().map(|session| session.status),
        state.active_session().map(|session| session.run_counter),
        state
            .active_session()
            .map(|session| session
                .timeline
                .iter()
                .map(|item| match item {
                    TimelineItem::UserMessage { .. } => "user",
                    TimelineItem::AssistantText { .. } => "assistant",
                    TimelineItem::ToolCall(_) => "tool_call",
                    TimelineItem::Permission(_) => "permission",
                    TimelineItem::RunStarted { .. } => "run_started",
                    TimelineItem::RunFinished { .. } => "run_finished",
                    TimelineItem::Error { .. } => "error",
                    TimelineItem::Notice { .. } => "notice",
                })
                .collect::<Vec<_>>()),
        state.status.text
    );
}

#[test]
fn shell_renders_all_chrome_panels_and_real_content() {
    let workspace = TestWorkspace::new("chrome");
    workspace.write("README.md", "# Realwor\n");
    workspace.write("src/main.rs", "fn main() {}\n");
    let mut harness = harness(&workspace);
    harness.run();

    // Top bar, sidebar, explorer and composer controls are present.
    harness.get_by_label("Realwor");
    harness.get_by_label("Provider settings");
    harness.get_by_label("+ New session");
    harness.get_by_label("Explorer");
    harness.get_by_label("SESSIONS");
    harness.get_by_label("Send");
    // Tab strip with Chat, Browser and Settings tabs.
    harness.get_by_label("Chat · New session");
    harness.get_by_label("Browser");
    harness.get_by_label("Settings");
    // Session row in the sidebar and real explorer entries from list_dir.
    harness.get_by_label("s1 · 0 run(s) · 0 token(s)");
    harness.get_by_label("· README.md");
    harness.get_by_label("▸ src");
    // Workspace picker.
    harness.get_by_label("Open");

    let app = harness.state();
    assert_eq!(app.state().tabs.len(), 3);
    assert_eq!(app.state().sessions.len(), 1);
    assert!(app.state().browser.snapshot.is_some());
}

#[test]
fn clicking_new_session_creates_a_session_and_chat_tab() {
    let workspace = TestWorkspace::new("new-session");
    let mut harness = harness(&workspace);
    harness.run();

    harness.get_by_label("+ New session").click();
    harness.run();

    let app = harness.state();
    assert_eq!(app.state().sessions.len(), 2);
    assert_eq!(app.state().sessions[1].short, "s2");
    assert_eq!(app.state().tabs.len(), 4);
    assert_eq!(
        app.state().active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Chat {
            session_id: app.state().sessions[1].id.clone()
        })
    );
    // Two session rows are now clickable by their short handle labels.
    harness.get_by_label("s1 · 0 run(s) · 0 token(s)");
    harness.get_by_label("s2 · 0 run(s) · 0 token(s)");
}

#[test]
fn browser_tab_shows_engine_snapshot_controls_and_renders_edited_html() {
    let workspace = TestWorkspace::new("browser-view");
    let mut harness = harness(&workspace);
    harness.run();

    harness.get_by_label("Browser").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .state()
            .active_tab()
            .map(|tab| tab.kind.clone()),
        Some(TabKind::Browser)
    );
    // Controls are real widgets.
    harness.get_by_label("Fetch & render");
    harness.get_by_label("Render HTML");
    harness.get_by_label("realwor-web snapshot");

    // Type new HTML into the state (the text area edits the same field) and
    // press the real button.
    let html = "<html><head><style>html, body { margin: 0; } body { background-color: #008000; }</style></head><body><p>view test</p></body></html>";
    harness.state_mut().state_mut().browser.html_input = html.to_owned();
    harness.step();
    harness.get_by_label("Render HTML").click();
    harness.run();

    let browser = &harness.state().state().browser;
    let snapshot = browser.snapshot.as_ref().expect("snapshot after render");
    assert!(browser.status.as_deref().unwrap_or("").contains("Rendered"));
    assert!(!browser.is_error, "status: {:?}", browser.status);
    assert_eq!(snapshot.frame.width, 960);
    assert!(snapshot.frame.height > 0);
    // The frame was rasterized by realwor-web's software renderer.
    let pixel = snapshot.frame.pixel(900, 5).expect("pixel");
    assert_eq!(
        (pixel.r, pixel.g, pixel.b, pixel.a),
        (0, 128, 0, 255),
        "status={:?} source={} height={}",
        browser.status,
        snapshot.source,
        snapshot.frame.height
    );
    // Texture upload happened while drawing the panel.
    assert!(browser.texture.is_some());
    assert_eq!(browser.texture_rev, browser.snapshot_rev);
}

#[test]
fn settings_tab_switches_provider_and_shows_endpoint_fields() {
    let workspace = TestWorkspace::new("settings-view");
    let mut harness = harness(&workspace);
    harness.run();

    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Provider, model & permissions");
    harness.get_by_label("OpenAI-compatible");
    harness.get_by_label("Anthropic Messages");
    harness.get_by_label("Ollama (local)");
    harness.get_by_label("Read only");
    harness.get_by_label("Workspace write");
    harness.get_by_label("Full access");
    harness.get_by_label("Reset endpoint to defaults");

    harness.get_by_label("OpenAI-compatible").click();
    harness.run();
    assert_eq!(
        harness.state().state().settings.kind,
        realwor_ui::provider::ProviderKind::OpenAiCompatible
    );
    // Endpoint fields appear for the selected provider.
    harness.get_by_label("Base URL");
    harness.get_by_label("API key");
    harness.get_by_label("Model");
    // A missing API key is surfaced before any run can start.
    assert!(harness.state().state().settings.validate().is_err());
}

#[test]
fn approval_dialog_blocks_a_real_run_until_allow_once_is_clicked() {
    let workspace = TestWorkspace::new("approval-view");
    let mut harness = harness(&workspace);
    harness.run();

    // Put a /shell prompt in the composer and click the real Send button.
    harness
        .state_mut()
        .state_mut()
        .set_draft("/shell echo view-approval-ok");
    harness.run();
    harness.get_by_label("Send").click();

    // The Send click is applied at the end of the next frame; then the run
    // starts, pauses for approval and the modal is drawn.
    step_until(&mut harness, 200, |app| {
        app.state().pending_approval.is_some()
    });
    assert_eq!(
        harness
            .state()
            .state()
            .active_session()
            .map(|session| session.status),
        Some(SessionStatus::WaitingForApproval)
    );
    // The modal is an egui Area; its centered position settles over the first
    // frames. Step a few frames so pointer hit-testing uses the settled rect.
    for _ in 0..8 {
        harness.step();
    }

    // The modal is part of the rendered UI.
    harness.get_by_label("Permission required");
    harness.get_by_label("Allow once");
    harness.get_by_label("Allow always");
    harness.get_by_label("Deny");
    harness.get_by_label("Cancel run");

    harness.get_by_label("Allow once").click();

    // Resolve the approval, let the real shell tool run echo and finish.
    step_until(&mut harness, 600, |app| {
        app.state().pending_approval.is_none()
            && app
                .state()
                .active_session()
                .map(|session| !session.status.is_active() && session.run_counter >= 1)
                .unwrap_or(false)
    });
    let state = harness.state().state();
    let session = state.active_session().expect("session");
    assert_eq!(session.status, SessionStatus::Completed);
    let call = session
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .expect("tool call row");
    assert_eq!(call.name, "shell");
    assert_eq!(call.status(), ToolCallStatus::Ok);
    let result = call.result.as_ref().expect("tool result");
    assert!(!result.is_error, "result: {}", result.content);
    assert!(
        result.content.contains("view-approval-ok"),
        "expected echo output, got: {}",
        result.content
    );
    // The modal is gone from the rendered tree.
    assert!(harness.query_by_label("Allow once").is_none());
}

#[test]
fn deny_button_in_the_dialog_blocks_the_tool_call() {
    let workspace = TestWorkspace::new("approval-deny-view");
    let mut harness = harness(&workspace);
    harness.run();

    let session_id = harness.state().state().active_session_id().unwrap();
    harness
        .state_mut()
        .state_mut()
        .set_draft("/shell echo must-not-run");
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::SendMessage(session_id.clone()));

    step_until(&mut harness, 200, |app| {
        app.state().pending_approval.is_some()
    });
    for _ in 0..8 {
        harness.step();
    }
    harness.get_by_label("Deny").click();

    step_until(&mut harness, 600, |app| {
        app.state().pending_approval.is_none()
            && app
                .state()
                .session(&session_id)
                .map(|session| !session.status.is_active())
                .unwrap_or(false)
    });
    let state = harness.state().state();
    let session = state.session(&session_id).expect("session");
    assert_eq!(session.status, SessionStatus::Completed);
    let call = session
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .expect("tool call row");
    let result = call.result.as_ref().expect("tool result");
    assert!(result.is_error);
    assert!(
        result.content.contains("permission denied"),
        "result: {}",
        result.content
    );
}

#[test]
fn explorer_dir_toggle_and_file_click_open_a_real_editor_tab() {
    let workspace = TestWorkspace::new("explorer-view");
    workspace.write("src/main.rs", "fn main() {\n    println!(\"hi\");\n}\n");
    workspace.write("README.md", "readme\n");
    let mut harness = harness(&workspace);
    harness.run();

    // The collapsed directory row is a real button.
    harness.get_by_label("▸ src").click();
    harness.run();
    harness.get_by_label("▾ src");

    // Files inside the expanded directory are listed from disk.
    harness.get_by_label("· main.rs").click();
    harness.run();

    let state = harness.state().state();
    assert_eq!(
        state.active_tab().map(|tab| tab.kind.clone()),
        Some(TabKind::Editor {
            path: "src/main.rs".to_owned()
        })
    );
    assert!(state.editor(state.active_tab().unwrap().id).is_some());
    // Editor panel widgets.
    harness.get_by_label("Save");
    harness.get_by_label("Reload");
    harness.get_by_label("Editor · main.rs");
}

#[test]
fn terminal_and_diff_tabs_render_their_shells_and_run_real_tools() {
    let workspace = TestWorkspace::new("terminal-view");
    workspace.write("file.txt", "content\n");
    let mut harness = harness(&workspace);
    harness.run();

    // Open the Terminal tab through the state command layer (the "+" menu
    // pushes the same OpenTab action) and select the legacy one-shot runner
    // before the panel is first drawn (so no interactive PTY is started here;
    // the interactive terminal has its own view test below).
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::OpenTab(TabKind::Terminal));
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::TerminalMode(TerminalMode::OneShot));
    harness.run();
    harness.get_by_label("one-shot shell");
    harness.get_by_label("Run");
    harness.state_mut().state_mut().terminal.command = "echo view-terminal-ok".to_owned();
    harness.step();
    harness.get_by_label("Run").click();
    step_until(&mut harness, 800, |app| {
        !app.state().terminal.running && app.state().terminal.output.is_some()
    });
    let output = harness
        .state()
        .state()
        .terminal
        .output
        .clone()
        .expect("terminal output");
    assert!(output.contains("view-terminal-ok"), "output: {output}");

    // Diff tab.
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::OpenTab(TabKind::Diff));
    harness.run();
    harness.get_by_label("Refresh diff");
    harness.get_by_label("Path filter");
    harness.get_by_label("Refresh diff").click();
    harness.run();
    assert!(harness.state().state().diff.loaded);
}

fn test_git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn test_git(dir: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The Diff tab renders parsed hunks, review comments and working Revert /
/// Apply buttons against a real git repository, and the buttons mutate the
/// real workspace files.
#[test]
fn diff_tab_renders_parsed_hunks_comments_and_applies_and_reverts_real_files() {
    if !test_git_available() {
        return;
    }
    let workspace = TestWorkspace::new("diff-review");
    let old = "one\ntwo\nthree\nfour\n";
    let new = "one\ntwo\nTHREE\nfour\nfive\n";
    test_git(&workspace.path, &["init", "-q"]);
    test_git(
        &workspace.path,
        &["config", "user.email", "view@example.invalid"],
    );
    test_git(
        &workspace.path,
        &["config", "user.name", "Realwor View Test"],
    );
    workspace.write("notes.txt", old);
    test_git(&workspace.path, &["add", "-A"]);
    test_git(&workspace.path, &["commit", "-q", "-m", "base"]);
    workspace.write("notes.txt", new);

    let mut harness = harness(&workspace);
    harness.run();
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::OpenTab(TabKind::Diff));
    harness.run();
    harness.get_by_label("Refresh diff").click();
    harness.run();

    // Parsed file card with its working-tree action and comment controls.
    harness.get_by_label("Revert file");
    harness.get_by_label("Comment file");
    harness.get_by_label("Hunk 1  @@ -1,4 +1,5 @@");
    let state = harness.state().state();
    assert_eq!(state.diff.files.len(), 1);
    assert_eq!(state.diff.files[0].path, "notes.txt");
    assert!(state.diff.files[0].patch.old_hash.is_some());
    assert!(state.diff.files[0].patch.new_hash.is_some());

    // Add a file-level comment through the panel composer.
    harness.get_by_label("Comment file").click();
    harness.run();
    harness.state_mut().state_mut().diff.comment_draft = "file-level note".to_owned();
    harness.step();
    harness.get_by_label("Add comment").click();
    harness.run();
    assert_eq!(harness.state().state().diff.comment_count(), 1);
    harness.get_by_label("file-level note");

    // Revert the working-tree change through the real button.
    harness.get_by_label("Revert file").click();
    harness.run();
    assert_eq!(
        fs::read_to_string(workspace.path.join("notes.txt")).expect("read notes"),
        old
    );
    // The reverted patch is retained, so the same card now offers Apply.
    harness.get_by_label("Apply file");

    // Re-apply the retained patch.
    harness.get_by_label("Apply file").click();
    harness.run();
    assert_eq!(
        fs::read_to_string(workspace.path.join("notes.txt")).expect("read notes"),
        new
    );
    harness.get_by_label("Revert file");
}

/// Poll the shell prompt in the rendered PTY snapshot the same way the state
/// integration tests do (cmd.exe prints `>`, POSIX shells print `$`/`#`).
#[cfg(windows)]
fn shell_prompt_ready(text: &str) -> bool {
    text.contains('>')
}

#[cfg(not(windows))]
fn shell_prompt_ready(text: &str) -> bool {
    text.contains('$') || text.contains('#') || text.contains('%') || text.contains('>')
}

/// Environment-variable name used to build an output marker that cannot come
/// from the echoed command line itself.
const MARKER_VAR: &str = "REALWOR_UI_VIEW_PTY";

#[cfg(windows)]
fn set_marker_value(value: &str) -> String {
    format!("set {MARKER_VAR}={value}")
}

#[cfg(not(windows))]
fn set_marker_value(value: &str) -> String {
    format!("{MARKER_VAR}={value}")
}

#[cfg(windows)]
fn echo_marker(suffix: &str) -> String {
    format!("echo %{MARKER_VAR}%-{suffix}")
}

#[cfg(not(windows))]
fn echo_marker(suffix: &str) -> String {
    format!("echo ${MARKER_VAR}-{suffix}")
}

/// A foreground command that keeps running long enough for Ctrl+C to be tested.
#[cfg(windows)]
const LONG_RUNNING_COMMAND: &str = "echo ctrl-c-started & ping -n 30 127.0.0.1";
#[cfg(not(windows))]
const LONG_RUNNING_COMMAND: &str =
    "echo ctrl-c-started; i=0; while [ $i -lt 30 ]; do i=$((i+1)); echo tick$i; sleep 1; done";

/// Output proving the platform-specific long-running command has actually
/// started executing (so Ctrl+C is not sent during the shell's command
/// transition, where cmd.exe can drop it).
#[cfg(windows)]
fn long_running_started(text: &str) -> bool {
    text.contains("Pinging") || text.contains("PING:")
}

#[cfg(not(windows))]
fn long_running_started(text: &str) -> bool {
    text.contains("tick1")
}

/// Feed one shell command line through egui's keyboard event path.
fn type_shell_line(harness: &mut Harness<'static, RealworApp>, line: &str) {
    harness
        .input_mut()
        .events
        .push(egui::Event::Text(line.to_owned()));
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    });
}

#[test]
fn interactive_terminal_tab_spawns_a_real_pty_and_accepts_input() {
    let workspace = TestWorkspace::new("pty-view");
    let mut harness = harness(&workspace);
    harness.run();

    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::OpenTab(TabKind::Terminal));
    harness.run();

    // Drive real frames until the ConPTY shell is installed in the runtime.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.step();
        if harness.state().state().terminal_runtime.is_running() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the interactive terminal did not start; phase={:?} status={:?}",
            harness.state().state().terminal_runtime.phase(),
            harness.state().state().status.text
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // The interactive tab exposes its real controls and status badge.
    harness.get_by_label("interactive PTY");
    harness.get_by_label("Restart terminal");
    harness.get_by_label("Kill terminal");
    harness.get_by_label("Close terminal");

    // Wait for the prompt, then type two commands through egui's keyboard
    // event path (the panel must be focused after the session starts). The
    // marker is produced by expanding a shell variable so it can only appear
    // when the shell actually executes the `echo`.
    let token = format!("view-pty-ok-{}", std::process::id());
    let marker = format!("{token}-done");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut sent = false;
    let text = loop {
        harness.step();
        let (current, inject) = {
            let state = harness.state_mut().state_mut();
            let current = state
                .terminal_runtime
                .snapshot()
                .map(|snapshot| snapshot.text())
                .unwrap_or_default();
            let inject = !sent && shell_prompt_ready(&current);
            (current, inject)
        };
        if inject {
            // Drive the same egui event path as a real keyboard: text plus
            // Enter. The panel auto-focuses the terminal when its session
            // starts, so these must reach the PTY without any state shortcut.
            type_shell_line(&mut harness, &set_marker_value(&token));
            type_shell_line(&mut harness, &echo_marker("done"));
            sent = true;
        }
        if current.contains(&marker) {
            break current;
        }
        assert!(
            Instant::now() < deadline,
            "no PTY output after typing; sent={sent} text={current:?} status={:?}",
            harness.state().state().status.text
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(text.contains(&marker), "screen: {text}");

    // Ctrl+C: egui-winit turns keyboard Ctrl+C into `Event::Copy` before a Key
    // event is emitted. The focused terminal must map that back to 0x03 so a
    // long-running foreground command is interrupted; the follow-up `echo`
    // (again expanding the shell variable) can only run if the interrupt
    // landed well before the 30-second ping/sleep would finish.
    type_shell_line(&mut harness, LONG_RUNNING_COMMAND);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        harness.step();
        let current = harness
            .state()
            .state()
            .terminal_runtime
            .snapshot()
            .map(|snapshot| snapshot.text())
            .unwrap_or_default();
        if long_running_started(&current) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the long-running command did not start; screen: {current:?} status={:?}",
            harness.state().state().status.text
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    harness.input_mut().events.push(egui::Event::Copy);
    harness.step();
    std::thread::sleep(Duration::from_millis(250));
    type_shell_line(&mut harness, &echo_marker("after-ctrl-c"));
    let after_marker = format!("{token}-after-ctrl-c");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        harness.step();
        let current = harness
            .state()
            .state()
            .terminal_runtime
            .snapshot()
            .map(|snapshot| snapshot.text())
            .unwrap_or_default();
        if current.contains(&after_marker) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Ctrl+C did not interrupt the foreground command; screen: {current:?} status={:?}",
            harness.state().state().status.text
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // The terminal runtime owns a real session with the panel's grid size.
    let runtime = &harness.state().state().terminal_runtime;
    let snapshot = runtime.snapshot().expect("PTY snapshot");
    assert!(snapshot.rows >= 1 && snapshot.cols >= 1);
    assert!(
        runtime.pid().is_some(),
        "the PTY child must have a process id"
    );

    // "Close terminal" ends the session, and the panel must stay idle rather
    // than auto-starting another shell; "Start terminal" opens a new one.
    harness.get_by_label("Close terminal").click();
    for _ in 0..6 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    let state = harness.state().state();
    assert_eq!(
        state.terminal_runtime.phase(),
        &TerminalPhase::Idle,
        "Close terminal must not be undone by auto-start"
    );
    assert!(!state.terminal_runtime.auto_start());
    assert!(state.terminal_runtime.snapshot().is_none());
    harness.get_by_label("Start terminal");
    harness.get_by_label("Start terminal").click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.step();
        if harness.state().state().terminal_runtime.is_running() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Start terminal did not open a new PTY; phase={:?} status={:?}",
            harness.state().state().terminal_runtime.phase(),
            harness.state().state().status.text
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // Closing the Terminal tab closes the PTY session.
    let tab_id = harness
        .state()
        .state()
        .tabs
        .iter()
        .find(|tab| matches!(tab.kind, TabKind::Terminal))
        .map(|tab| tab.id)
        .expect("terminal tab");
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::CloseTab(tab_id));
    harness.step();
    assert_eq!(
        harness.state().state().terminal_runtime.phase(),
        &TerminalPhase::Idle
    );
    assert!(harness
        .state()
        .state()
        .terminal_runtime
        .snapshot()
        .is_none());
}
