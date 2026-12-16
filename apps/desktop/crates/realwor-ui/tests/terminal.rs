//! Real-PTY integration tests for the interactive Terminal tab.
//!
//! These tests start the platform default shell in a real ConPTY (Windows) or
//! Unix PTY through `AppState`/`TerminalRuntime`, type into it, resize it,
//! generate scrollback and close it. Every wait polls against a deadline so a
//! regression fails instead of hanging; test workspaces and sessions are
//! cleaned up on drop (the runtime's `PtySession` drop performs a bounded
//! shutdown).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use realwor_terminal::TerminalSize;
use realwor_ui::state::{AppState, TabKind, UiAction};
use realwor_ui::terminal::TerminalPhase;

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
            "realwor-ui-terminal-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test workspace");
        Self { path }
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
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn screen_text(state: &AppState) -> String {
    state
        .terminal_runtime
        .snapshot()
        .map(|snapshot| snapshot.text())
        .unwrap_or_default()
}

#[cfg(windows)]
fn shell_prompt_ready(text: &str) -> bool {
    text.contains('>')
}

#[cfg(not(windows))]
fn shell_prompt_ready(text: &str) -> bool {
    text.contains('$') || text.contains('#') || text.contains('%') || text.contains('>')
}

/// Shell loop that prints 80 numbered lines. `%i` is the interactive cmd.exe
/// for-variable syntax; POSIX shells expand `$i`.
#[cfg(windows)]
const MANY_LINES: &str = "for /L %i in (1,1,80) do @echo line%i\r";
#[cfg(not(windows))]
const MANY_LINES: &str = "i=1; while [ $i -le 80 ]; do echo line$i; i=$((i+1)); done\r";

/// Environment-variable name used to build output markers. The typed command
/// line only contains `$VAR`/`%VAR%`, so the expanded marker can only come
/// from the shell actually executing the command (not from input echo).
const MARKER_VAR: &str = "REALWOR_UI_PTY";

#[cfg(windows)]
fn set_marker_value(value: &str) -> String {
    format!("set {MARKER_VAR}={value}\r")
}

#[cfg(not(windows))]
fn set_marker_value(value: &str) -> String {
    format!("{MARKER_VAR}={value}\r")
}

#[cfg(windows)]
fn echo_marker(suffix: &str) -> String {
    format!("echo %{MARKER_VAR}%-{suffix}\r")
}

#[cfg(not(windows))]
fn echo_marker(suffix: &str) -> String {
    format!("echo ${MARKER_VAR}-{suffix}\r")
}

fn start_terminal(state: &mut AppState, rows: u16, cols: u16) {
    state.apply_action(UiAction::OpenTab(TabKind::Terminal));
    state.apply_action(UiAction::TerminalStart { rows, cols });
    assert_eq!(state.terminal_runtime.phase(), &TerminalPhase::Starting);
    assert!(
        wait_for(state, Duration::from_secs(15), |state| state
            .terminal_runtime
            .is_running()),
        "the PTY session was not installed; phase={:?} status={:?}",
        state.terminal_runtime.phase(),
        state.status.text
    );
    assert!(
        wait_for(state, Duration::from_secs(20), |state| {
            shell_prompt_ready(&screen_text(state))
        }),
        "no shell prompt appeared; screen={:?} status={:?}",
        screen_text(state),
        state.status.text
    );
}

fn terminal_tab_id(state: &AppState) -> realwor_ui::state::TabId {
    state
        .tabs
        .iter()
        .find(|tab| matches!(tab.kind, TabKind::Terminal))
        .map(|tab| tab.id)
        .expect("terminal tab")
}

#[test]
fn interactive_terminal_runs_a_real_shell_with_input_output_resize_scrollback_and_close() {
    let workspace = TestWorkspace::new("lifecycle");
    let mut state = AppState::new(workspace.path());

    // No PTY is spawned until the Terminal tab asks for one.
    assert_eq!(state.terminal_runtime.phase(), &TerminalPhase::Idle);
    start_terminal(&mut state, 24, 100);
    assert!(state.terminal_runtime.pid().is_some());
    assert_eq!(state.terminal_runtime.size(), TerminalSize::new(24, 100));
    // The shell was started in the workspace (reported in the header).
    assert_eq!(
        state.terminal_runtime.cwd().map(|cwd| cwd.as_path()),
        Some(workspace.path())
    );

    // Real input -> real shell output. The marker is produced by expanding a
    // shell variable, so it can only appear if the shell executed the command
    // (the typed command line itself contains `$REALWOR_UI_PTY`, not the value).
    let token = format!("realwor-ui-pty-ok-{}", std::process::id());
    let marker = format!("{token}-done");
    state
        .terminal_input(set_marker_value(&token).as_bytes())
        .expect("write variable assignment to the PTY");
    state
        .terminal_input(echo_marker("done").as_bytes())
        .expect("write echo to the PTY");
    assert!(
        wait_for(&mut state, Duration::from_secs(20), |state| {
            screen_text(state).contains(&marker)
        }),
        "marker missing from snapshot; screen={:?}",
        screen_text(&state)
    );
    let snapshot = state.terminal_runtime.snapshot().expect("snapshot");
    assert_eq!((snapshot.rows, snapshot.cols), (24, 100));
    assert!(snapshot.cursor.visible);

    // Resizing updates the PTY and the screen grid together.
    state
        .terminal_runtime
        .resize(TerminalSize::new(30, 90))
        .expect("resize the PTY");
    assert_eq!(state.terminal_runtime.size(), TerminalSize::new(30, 90));
    let snapshot = state
        .terminal_runtime
        .snapshot()
        .expect("snapshot after resize");
    assert_eq!((snapshot.rows, snapshot.cols), (30, 90));
    assert!(
        wait_for(&mut state, Duration::from_secs(10), |state| {
            state
                .terminal_runtime
                .snapshot()
                .map(|snapshot| (snapshot.rows, snapshot.cols) == (30, 90))
                .unwrap_or(false)
        }),
        "snapshot did not keep the resized dimensions"
    );
    // The resized shell still accepts input and produces output.
    state
        .terminal_input(echo_marker("resized").as_bytes())
        .expect("write after resize");
    assert!(
        wait_for(&mut state, Duration::from_secs(20), |state| {
            screen_text(state).contains(&format!("{token}-resized"))
        }),
        "output after resize missing; screen={:?}",
        screen_text(&state)
    );

    // Produce more lines than the 30-row screen so scrollback is populated.
    state
        .terminal_input(MANY_LINES.as_bytes())
        .expect("write the line loop");
    assert!(
        wait_for(&mut state, Duration::from_secs(25), |state| {
            let text = screen_text(state);
            text.contains("line80")
                && state
                    .terminal_runtime
                    .snapshot()
                    .map(|snapshot| snapshot.scrollback_len >= 5)
                    .unwrap_or(false)
        }),
        "loop output/scrollback missing; screen={:?} scrollback={:?}",
        screen_text(&state),
        state
            .terminal_runtime
            .snapshot()
            .map(|snapshot| snapshot.scrollback_len)
    );

    // Scrollback viewing: five lines back, with a non-empty cached window.
    state.terminal_runtime.scroll_up(5);
    assert!(state.terminal_runtime.is_scrolled_back());
    assert_eq!(state.terminal_runtime.scroll_offset(), 5);
    assert!(
        !state.terminal_runtime.scrollback_view().is_empty(),
        "scrollback view was not fetched"
    );
    assert!(
        state
            .terminal_runtime
            .scrollback_view()
            .iter()
            .all(|line| line.len() == 90),
        "scrollback lines must be re-fitted to the resized width"
    );

    // Typing jumps back to the live view and the command still executes.
    state
        .terminal_input(echo_marker("bottom").as_bytes())
        .expect("write while scrolled back");
    assert_eq!(state.terminal_runtime.scroll_offset(), 0);
    assert!(!state.terminal_runtime.is_scrolled_back());
    assert!(state.terminal_runtime.scrollback_view().is_empty());
    assert!(
        wait_for(&mut state, Duration::from_secs(20), |state| {
            screen_text(state).contains(&format!("{token}-bottom"))
        }),
        "input after scrollback missing; screen={:?}",
        screen_text(&state)
    );

    // Closing the Terminal tab terminates and tears down the session.
    let tab = terminal_tab_id(&state);
    state.apply_action(UiAction::CloseTab(tab));
    assert_eq!(state.terminal_runtime.phase(), &TerminalPhase::Idle);
    assert!(state.terminal_runtime.snapshot().is_none());
    assert!(state.terminal_runtime.pid().is_none());
    assert!(state
        .tabs
        .iter()
        .all(|tab| !matches!(tab.kind, TabKind::Terminal)));
    assert!(!state.terminal_runtime.is_active());
}

#[test]
fn terminal_kill_action_marks_the_session_exited_and_close_resets_it() {
    let workspace = TestWorkspace::new("kill");
    let mut state = AppState::new(workspace.path());
    start_terminal(&mut state, 20, 80);

    state.apply_action(UiAction::TerminalKill);
    assert!(
        wait_for(&mut state, Duration::from_secs(15), |state| matches!(
            state.terminal_runtime.phase(),
            TerminalPhase::Exited(status) if !status.success
        )),
        "killed child did not report a non-success exit; phase={:?}",
        state.terminal_runtime.phase()
    );
    // The final screen remains available until the session is closed.
    assert!(state.terminal_runtime.snapshot().is_some());
    // Input is rejected after exit and the error is surfaced for the footer.
    assert!(state.terminal_input(b"echo nope\r").is_err());

    state.apply_action(UiAction::TerminalClose);
    assert_eq!(state.terminal_runtime.phase(), &TerminalPhase::Idle);
    assert!(state.terminal_runtime.snapshot().is_none());
    assert!(!state.is_busy());
}

#[test]
fn terminal_shutdown_now_joins_the_pty_threads_and_reports_the_exit() {
    let workspace = TestWorkspace::new("shutdown");
    let mut state = AppState::new(workspace.path());
    start_terminal(&mut state, 20, 80);

    let report = state
        .terminal_runtime
        .shutdown_now(Duration::from_secs(8))
        .expect("a live session");
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "shutdown did not join both PTY threads: {report:?}"
    );
    assert!(
        report.exit_status.is_some(),
        "the cancelled child must be reaped: {report:?}"
    );
    assert_eq!(state.terminal_runtime.phase(), &TerminalPhase::Idle);
    assert!(state.terminal_runtime.snapshot().is_none());
    // Closing an idle runtime is harmless.
    assert!(state
        .terminal_runtime
        .shutdown_now(Duration::from_secs(1))
        .is_none());
}

/// Whether an OS process with `pid` is still alive (best effort, used only to
/// check that dropping the app state reaped the PTY child).
fn process_is_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output();
        match output {
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stdout);
                text.contains(&format!("\"{pid}\""))
            }
            // If tasklist is unavailable we cannot prove anything; do not fail
            // the test for an environment limitation.
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
}

#[test]
fn dropping_the_app_state_terminates_a_live_pty() {
    let workspace = TestWorkspace::new("drop");
    let mut state = AppState::new(workspace.path());
    start_terminal(&mut state, 20, 80);
    let pid = state.terminal_runtime.pid().expect("the PTY child pid");

    // Dropping AppState drops TerminalRuntime -> PtySession::drop, whose
    // bounded shutdown cancels the child and joins the PTY threads.
    drop(state);

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if !process_is_alive(pid) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the PTY child (pid {pid}) survived dropping the app state"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
