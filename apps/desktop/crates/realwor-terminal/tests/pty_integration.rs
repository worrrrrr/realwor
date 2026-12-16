//! Real-PTY integration tests.
//!
//! Every wait polls against a fixed deadline so a regression fails instead of
//! hanging. Windows tests drive a real `cmd.exe` inside ConPTY; the one Unix
//! test is compiled only on Unix (the suite was executed on Windows only).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use realwor_terminal::{PtyConfig, PtySession, TerminalError, TerminalSize};

/// Upper bound for a single "wait until the screen shows X" step.
const WAIT: Duration = Duration::from_secs(20);

fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut condition: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for_text(session: &PtySession, needle: &str, timeout: Duration) -> bool {
    wait_until(timeout, || session.snapshot().text().contains(needle))
}

/// Unique temporary working directory that is removed on drop.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "realwor-terminal-{tag}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create temp directory");
        TempDir { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(windows)]
const SHELL: &str = "cmd.exe";

#[cfg(windows)]
fn shell_config(cwd: &std::path::Path, size: TerminalSize) -> PtyConfig {
    // /D skips AutoRun commands, /Q disables echo, /K keeps the shell open.
    PtyConfig::new(SHELL)
        .with_args(["/D", "/Q", "/K"])
        .with_cwd(cwd)
        .with_size(size)
}

/// Windows PowerShell is used to ask the child's attached console for its
/// current window size. Skip the resize test with a printed note when it is
/// not installed; it is present on stock Windows 10/11.
#[cfg(windows)]
fn powershell_available() -> bool {
    std::process::Command::new("powershell")
        .args(["-NoLogo", "-NoProfile", "-Command", "exit 0"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[test]
fn invalid_sizes_and_bad_configs_are_rejected() {
    #[cfg(windows)]
    let program = "cmd.exe";
    #[cfg(not(windows))]
    let program = "/bin/sh";

    // Zero rows / columns are rejected before any PTY or process is created.
    let err = PtySession::spawn(PtyConfig::new(program).with_size(TerminalSize::new(0, 80)))
        .err()
        .expect("zero rows must be rejected");
    assert_eq!(err, TerminalError::InvalidSize { rows: 0, cols: 80 });

    let err = PtySession::spawn(PtyConfig::new(program).with_size(TerminalSize::new(24, 1001)))
        .err()
        .expect("too-wide terminal must be rejected");
    assert_eq!(
        err,
        TerminalError::InvalidSize {
            rows: 24,
            cols: 1001
        }
    );

    // A missing program fails cleanly instead of hanging or panicking.
    let err = PtySession::spawn(PtyConfig::new("definitely-not-a-real-program-realwor"))
        .err()
        .expect("missing program must fail");
    assert!(
        matches!(err, TerminalError::Spawn(_)),
        "unexpected error: {err:?}"
    );
    assert!(err.to_string().contains("failed to spawn"), "{err}");

    // A missing working directory is reported as a spawn error.
    let missing = std::env::temp_dir().join(format!(
        "realwor-terminal-missing-cwd-{}",
        std::process::id()
    ));
    assert!(!missing.exists());
    let err = PtySession::spawn(PtyConfig::new(program).with_cwd(missing))
        .err()
        .expect("missing cwd must fail");
    assert!(
        matches!(err, TerminalError::Spawn(_)),
        "unexpected error: {err:?}"
    );

    // Size validation helper.
    assert!(TerminalSize::new(1, 1).validate().is_ok());
    assert!(TerminalSize::new(1000, 1000).validate().is_ok());
    assert!(TerminalSize::new(1, 1001).validate().is_err());
    assert!(TerminalSize::new(1001, 1).validate().is_err());
    assert!(TerminalSize::new(0, 0).validate().is_err());
}

#[test]
fn public_types_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PtySession>();
    assert_send_sync::<PtyConfig>();
    assert_send_sync::<TerminalSize>();
    assert_send_sync::<realwor_terminal::TerminalScreen>();
    assert_send_sync::<realwor_terminal::TerminalSnapshot>();
}

#[cfg(windows)]
#[test]
fn windows_shell_roundtrip_env_cwd_interactive_and_exit() {
    let temp = TempDir::new("shell");
    let probe = temp.path.join("probe.txt");
    std::fs::write(&probe, "cwd-probe-marker-7q").expect("write probe file");

    let size = TerminalSize::new(24, 120);
    let config = shell_config(&temp.path, size).with_env("REALWOR_PTY_ENV", "env-value-42");
    let mut session = PtySession::spawn(config).expect("spawn cmd.exe in ConPTY");
    assert!(session.pid().is_some());
    assert_eq!(session.size(), size);

    // The prompt only appears if ConPTY's startup cursor-position query (ESC[6n)
    // was answered by the reader thread.
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen; initial screen:\n{}",
        session.screen_text()
    );
    assert!(
        session.bytes_read() > 10,
        "ConPTY produced almost no output"
    );

    // Command execution: "realwor-output42" cannot come from the echoed input
    // ("echo %A%-%B%"), only from the shell expanding and running it.
    session.write_str("set A=realwor\r").unwrap();
    session.write_str("set B=output42\r").unwrap();
    session.write_str("echo %A%-%B%\r").unwrap();
    assert!(
        wait_for_text(&session, "realwor-output42", WAIT),
        "command output missing:\n{}",
        session.screen_text()
    );

    // Environment propagation.
    session.write_str("echo env-%REALWOR_PTY_ENV%\r").unwrap();
    assert!(
        wait_for_text(&session, "env-env-value-42", WAIT),
        "env was not propagated:\n{}",
        session.screen_text()
    );

    // Working directory propagation: `type probe.txt` resolves in the temp cwd.
    session.write_str("type probe.txt\r").unwrap();
    assert!(
        wait_for_text(&session, "cwd-probe-marker-7q", WAIT),
        "cwd was not propagated:\n{}",
        session.screen_text()
    );

    // Interactive line input: `set /p` waits for a line that is typed after the
    // command was issued; the value becomes visible only when the next command
    // expands it.
    session.write_str("set /p RV=\r").unwrap();
    assert!(
        wait_for_text(&session, "set /p RV=", WAIT),
        "set /p command was not echoed"
    );
    std::thread::sleep(Duration::from_millis(200));
    session.write_str("typed-value-9\r").unwrap();
    session.write_str("echo got-%RV%\r").unwrap();
    assert!(
        wait_for_text(&session, "got-typed-value-9", WAIT),
        "interactive input failed:\n{}",
        session.screen_text()
    );

    // Screen state reflects what the shell printed; the snapshot API is live.
    let snapshot = session.snapshot();
    assert_eq!((snapshot.rows, snapshot.cols), (24, 120));
    assert_eq!(snapshot.cells.len(), 24 * 120);
    assert!(snapshot.cursor.visible);

    // Leave normally and observe the exit status.
    session.write_str("exit\r").unwrap();
    let status = session
        .wait_timeout(Duration::from_secs(15))
        .expect("wait")
        .expect("cmd.exe did not exit within 15s");
    assert!(status.success, "unexpected exit status: {status:?}");
    assert_eq!(status.code, 0);
    assert_eq!(status.signal, None);
    assert!(!session.is_running());
    // The cached status is reported by try_wait and by a later wait().
    assert_eq!(session.try_wait().unwrap(), Some(status.clone()));
    assert_eq!(session.wait().unwrap(), status);
    // The final screen remains readable after the child exits.
    assert!(session.screen_text().contains("realwor-output42"));

    // Shutdown joins both background threads and reports the cached status.
    let report = session.shutdown(Duration::from_secs(5));
    assert_eq!(report.exit_status, Some(status));
    assert!(report.waiter_joined, "{report:?}");
    assert!(report.reader_joined, "{report:?}");
    assert!(!report.timed_out, "{report:?}");
    // Input is closed after shutdown.
    assert!(matches!(
        session.write_input(b"x"),
        Err(TerminalError::Closed)
    ));
    // A second shutdown is harmless and immediate.
    let again = session.shutdown(Duration::from_secs(1));
    assert!(
        again.waiter_joined && again.reader_joined && !again.timed_out,
        "{again:?}"
    );
}

#[cfg(windows)]
#[test]
fn windows_resize_updates_screen_and_child() {
    let temp = TempDir::new("resize");
    let mut session = PtySession::spawn(shell_config(&temp.path, TerminalSize::new(24, 100)))
        .expect("spawn cmd.exe in ConPTY");
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen:\n{}",
        session.screen_text()
    );

    if !powershell_available() {
        eprintln!(
            "skipping windows_resize_updates_screen_and_child: powershell.exe is not available"
        );
        session.cancel();
        let _ = session.wait_timeout(Duration::from_secs(10));
        let _ = session.shutdown(Duration::from_secs(5));
        return;
    }

    // The child asks its attached console for the window size.
    let size_query = "powershell -NoLogo -NoProfile -Command \"'W='+[Console]::WindowWidth+' H='+[Console]::WindowHeight\"\r";
    session.write_str(size_query).unwrap();
    assert!(
        wait_for_text(&session, "W=100 H=24", Duration::from_secs(30)),
        "child did not observe the initial 100x24 console size:\n{}",
        session.screen_text()
    );

    // Resize the PTY and the screen together.
    let new_size = TerminalSize::new(30, 40);
    session.resize(new_size).unwrap();
    assert_eq!(session.size(), new_size);
    let snapshot = session.snapshot();
    assert_eq!((snapshot.rows, snapshot.cols), (30, 40));
    assert_eq!(snapshot.cells.len(), 30 * 40);

    // The child now observes the new size and its output wraps at 40 columns.
    session.write_str(size_query).unwrap();
    assert!(
        wait_for_text(&session, "W=40 H=30", Duration::from_secs(30)),
        "child did not observe the resized 40x30 console size:\n{}",
        session.screen_text()
    );
    let snapshot = session.snapshot();
    assert_eq!((snapshot.rows, snapshot.cols), (30, 40));

    // Invalid resizes are rejected without touching the session.
    assert_eq!(
        session.resize(TerminalSize::new(0, 40)).unwrap_err(),
        TerminalError::InvalidSize { rows: 0, cols: 40 }
    );
    assert_eq!(
        session.resize(TerminalSize::new(30, 1001)).unwrap_err(),
        TerminalError::InvalidSize {
            rows: 30,
            cols: 1001
        }
    );
    assert_eq!(session.size(), new_size);
    assert_eq!(session.snapshot().cols, 40);

    session.write_str("exit\r").unwrap();
    let status = session
        .wait_timeout(Duration::from_secs(15))
        .expect("wait")
        .expect("cmd.exe did not exit after resize");
    assert!(status.success, "unexpected exit status: {status:?}");
    let report = session.shutdown(Duration::from_secs(5));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
}

#[cfg(windows)]
#[test]
fn windows_kill_terminates_child_and_shutdown_is_bounded() {
    let temp = TempDir::new("kill");
    let mut session = PtySession::spawn(shell_config(&temp.path, TerminalSize::new(20, 80)))
        .expect("spawn cmd.exe in ConPTY");
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen:\n{}",
        session.screen_text()
    );
    assert!(session.is_running());
    assert_eq!(session.wait_timeout(Duration::ZERO).unwrap(), None);

    session.kill().expect("kill running child");
    let status = session
        .wait_timeout(Duration::from_secs(10))
        .expect("wait after kill")
        .expect("child did not exit after kill");
    assert!(
        !status.success,
        "a killed child must not report success: {status:?}"
    );
    assert!(!session.is_running());
    // Killing an already-exited child is a no-op, not an error.
    session.kill().expect("second kill must be a no-op");
    // wait() after exit returns the cached status immediately.
    assert_eq!(session.wait().unwrap(), status);

    // Shutdown after kill must join both threads within its budget.
    let start = Instant::now();
    let report = session.shutdown(Duration::from_secs(5));
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "shutdown took {elapsed:?}"
    );
    assert_eq!(report.exit_status, Some(status));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
    assert!(matches!(
        session.write_input(b"echo nope\r"),
        Err(TerminalError::Closed)
    ));
    assert!(matches!(session.close_input(), Err(TerminalError::Closed)));
}

#[cfg(windows)]
#[test]
fn windows_close_input_and_cancel() {
    let temp = TempDir::new("cancel");
    let mut session = PtySession::spawn(shell_config(&temp.path, TerminalSize::new(20, 80)))
        .expect("spawn cmd.exe in ConPTY");
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen:\n{}",
        session.screen_text()
    );

    // Closing input is explicit (EOF/EOT) and rejects further writes.
    session.close_input().expect("close input");
    assert!(matches!(session.close_input(), Err(TerminalError::Closed)));
    assert!(matches!(
        session.write_input(b"echo nope\r"),
        Err(TerminalError::Closed)
    ));

    // Cancellation is non-blocking, idempotent and terminates the child.
    let start = Instant::now();
    session.cancel();
    session.cancel();
    let status = session
        .wait_timeout(Duration::from_secs(10))
        .expect("wait after cancel")
        .expect("child did not exit after cancel");
    assert!(
        !status.success,
        "a cancelled child must not report success: {status:?}"
    );
    let report = session.shutdown(Duration::from_secs(5));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
    assert_eq!(report.exit_status, Some(status));
    assert!(
        start.elapsed() < Duration::from_secs(15),
        "cancel/shutdown exceeded its budget"
    );
}

#[cfg(windows)]
#[test]
fn windows_blocking_wait_unblocks_on_exit() {
    let temp = TempDir::new("wait");
    let mut session = PtySession::spawn(shell_config(&temp.path, TerminalSize::new(20, 80)))
        .expect("spawn cmd.exe in ConPTY");
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen:\n{}",
        session.screen_text()
    );

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = sender.send(session.wait());
        });
        // Let the other thread block in wait(), then ask the shell to exit.
        std::thread::sleep(Duration::from_millis(100));
        session.write_str("exit\r").unwrap();
        let result = receiver
            .recv_timeout(Duration::from_secs(15))
            .expect("wait() did not return after the shell exited");
        let status = result.expect("wait() failed");
        assert!(status.success, "unexpected exit status: {status:?}");
    });

    let report = session.shutdown(Duration::from_secs(5));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
}

#[cfg(windows)]
#[test]
fn windows_drop_is_bounded() {
    let temp = TempDir::new("drop");
    let session = PtySession::spawn(shell_config(&temp.path, TerminalSize::new(20, 80)))
        .expect("spawn cmd.exe in ConPTY");
    assert!(
        wait_for_text(&session, ">", WAIT),
        "no prompt on screen:\n{}",
        session.screen_text()
    );
    let start = Instant::now();
    drop(session);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(6),
        "dropping a live session took {elapsed:?}; expected the bounded shutdown"
    );
}

#[cfg(unix)]
#[test]
fn unix_shell_roundtrip() {
    let temp = TempDir::new("sh");
    let size = TerminalSize::new(24, 100);
    let mut session = PtySession::spawn(
        PtyConfig::new("/bin/sh")
            .with_cwd(temp.path.clone())
            .with_env("REALWOR_PTY_ENV", "env-value-42")
            .with_size(size),
    )
    .expect("spawn /bin/sh in a Unix PTY");
    assert!(session.pid().is_some());
    assert!(
        wait_until(WAIT, || session.bytes_read() > 0),
        "shell produced no output"
    );

    session.write_str("echo unix-marker-$((40+2))\n").unwrap();
    assert!(
        wait_for_text(&session, "unix-marker-42", WAIT),
        "command output missing:\n{}",
        session.screen_text()
    );
    session.write_str("echo env-$REALWOR_PTY_ENV\n").unwrap();
    assert!(
        wait_for_text(&session, "env-env-value-42", WAIT),
        "env not propagated:\n{}",
        session.screen_text()
    );

    session.resize(TerminalSize::new(30, 90)).unwrap();
    assert_eq!(session.snapshot().rows, 30);
    assert_eq!(session.snapshot().cols, 90);

    session.write_str("exit\n").unwrap();
    let status = session
        .wait_timeout(Duration::from_secs(15))
        .expect("wait")
        .expect("/bin/sh did not exit");
    assert!(status.success, "unexpected exit status: {status:?}");
    let report = session.shutdown(Duration::from_secs(5));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
}

#[cfg(unix)]
#[test]
fn unix_kill_terminates_child() {
    let temp = TempDir::new("unix-kill");
    let mut session = PtySession::spawn(
        PtyConfig::new("/bin/sh")
            .with_cwd(temp.path.clone())
            .with_size(TerminalSize::new(20, 80)),
    )
    .expect("spawn /bin/sh in a Unix PTY");
    assert!(
        wait_until(WAIT, || session.bytes_read() > 0),
        "shell produced no output"
    );
    session.kill().expect("kill");
    let status = session
        .wait_timeout(Duration::from_secs(10))
        .expect("wait")
        .expect("/bin/sh did not exit after kill");
    assert!(
        !status.success,
        "a killed child must not report success: {status:?}"
    );
    let report = session.shutdown(Duration::from_secs(5));
    assert!(
        report.waiter_joined && report.reader_joined && !report.timed_out,
        "{report:?}"
    );
}
