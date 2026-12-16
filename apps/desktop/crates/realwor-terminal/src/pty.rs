//! PTY session layer: spawn a real pseudo-terminal, pump its output into a
//! [`TerminalScreen`], accept input, resize, terminate and reap the child.
//!
//! Windows uses ConPTY (via `portable-pty`, which calls `CreatePseudoConsole`);
//! Unix uses a classic PTY. One background thread drains the PTY output into
//! the screen state, and one background thread waits for the child so exit
//! status can be observed without blocking a UI thread.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};

use crate::error::TerminalError;
use crate::screen::{
    Cell, TerminalScreen, TerminalSnapshot, DEFAULT_SCROLLBACK_LINES, MAX_DIMENSION,
};

/// Time budget used by [`PtySession`]'s `Drop` implementation.
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

const READ_BUFFER_SIZE: usize = 8 * 1024;

/// Size of a terminal in character cells and (optionally) pixels.
///
/// `rows` is the number of text lines, `cols` the number of character columns.
/// Pixel fields are hints for terminal graphics and are passed through to the
/// OS PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    /// Number of text rows.
    pub rows: u16,
    /// Number of character columns.
    pub cols: u16,
    /// Width of one cell in pixels (hint; may be 0).
    pub pixel_width: u16,
    /// Height of one cell in pixels (hint; may be 0).
    pub pixel_height: u16,
}

impl Default for TerminalSize {
    fn default() -> Self {
        TerminalSize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

impl TerminalSize {
    /// Create a size from rows and columns (rows first, matching the field order).
    pub fn new(rows: u16, cols: u16) -> Self {
        TerminalSize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        }
    }

    /// Set the pixel dimensions of one cell.
    pub fn with_pixels(mut self, pixel_width: u16, pixel_height: u16) -> Self {
        self.pixel_width = pixel_width;
        self.pixel_height = pixel_height;
        self
    }

    /// Rows and columns must both be in `1..=1000`.
    pub fn validate(&self) -> Result<(), TerminalError> {
        if self.rows == 0
            || self.cols == 0
            || self.rows as usize > MAX_DIMENSION
            || self.cols as usize > MAX_DIMENSION
        {
            Err(TerminalError::InvalidSize {
                rows: self.rows,
                cols: self.cols,
            })
        } else {
            Ok(())
        }
    }
}

impl From<TerminalSize> for PtySize {
    fn from(size: TerminalSize) -> Self {
        PtySize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: size.pixel_width,
            pixel_height: size.pixel_height,
        }
    }
}

impl From<PtySize> for TerminalSize {
    fn from(size: PtySize) -> Self {
        TerminalSize {
            rows: size.rows,
            cols: size.cols,
            pixel_width: size.pixel_width,
            pixel_height: size.pixel_height,
        }
    }
}

/// Configuration for a [`PtySession`].
///
/// Build one with [`PtyConfig::shell`] (platform default interactive shell) or
/// [`PtyConfig::new`] (explicit program) and chain the `with_*` helpers.
///
/// The child inherits the current process environment; entries in [`PtyConfig::env`]
/// are added or overridden on top of it.
#[derive(Clone, Debug)]
pub struct PtyConfig {
    /// Program to execute (a name looked up on `PATH`, or an absolute/relative path).
    pub program: String,
    /// Arguments passed to the program.
    pub args: Vec<String>,
    /// Working directory for the child; `None` inherits the parent's directory.
    pub cwd: Option<PathBuf>,
    /// Environment variables added to or overriding the inherited environment.
    pub env: BTreeMap<String, String>,
    /// Initial terminal size.
    pub size: TerminalSize,
    /// Maximum number of scrollback lines kept in memory (`0` disables scrollback).
    pub scrollback: usize,
}

impl PtyConfig {
    /// Configuration for an explicit program with default size and scrollback.
    pub fn new(program: impl Into<String>) -> Self {
        PtyConfig {
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
            size: TerminalSize::default(),
            scrollback: DEFAULT_SCROLLBACK_LINES,
        }
    }

    /// Configuration for the platform default interactive shell.
    ///
    /// * Windows: `%COMSPEC%` if set and non-empty, otherwise `cmd.exe` (no arguments).
    /// * Unix: `$SHELL` if set and non-empty, otherwise `/bin/sh`.
    pub fn shell() -> Self {
        Self::new(default_shell())
    }

    /// Append one argument.
    pub fn with_arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Append several arguments.
    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Set the child's working directory.
    pub fn with_cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    /// Set an environment variable for the child (overriding the inherited value).
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Set the initial terminal size.
    pub fn with_size(mut self, size: TerminalSize) -> Self {
        self.size = size;
        self
    }

    /// Set the scrollback line limit.
    pub fn with_scrollback(mut self, lines: usize) -> Self {
        self.scrollback = lines;
        self
    }
}

impl Default for PtyConfig {
    fn default() -> Self {
        Self::shell()
    }
}

#[cfg(windows)]
fn default_shell() -> String {
    std::env::var_os("COMSPEC")
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cmd.exe".to_owned())
}

#[cfg(not(windows))]
fn default_shell() -> String {
    std::env::var_os("SHELL")
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// Exit status of the child process, copied out of the PTY backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitStatus {
    /// Numeric exit code (for a signal-terminated child this is the backend's fallback code).
    pub code: u32,
    /// `true` only when the child exited normally with code 0.
    pub success: bool,
    /// Signal name when the child was terminated by a signal (Unix).
    pub signal: Option<String>,
}

impl From<portable_pty::ExitStatus> for ExitStatus {
    fn from(status: portable_pty::ExitStatus) -> Self {
        ExitStatus {
            code: status.exit_code(),
            success: status.success(),
            signal: status.signal().map(str::to_owned),
        }
    }
}

impl std::fmt::Display for ExitStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.success {
            write!(f, "success")
        } else if let Some(signal) = &self.signal {
            write!(f, "terminated by {signal}")
        } else {
            write!(f, "exited with code {}", self.code)
        }
    }
}

/// Result of [`PtySession::shutdown`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Exit status, if the child was observed to exit before the deadline.
    pub exit_status: Option<ExitStatus>,
    /// `true` when the waiter thread was joined (or there was none).
    pub waiter_joined: bool,
    /// `true` when the reader thread was joined (or there was none).
    pub reader_joined: bool,
    /// `true` when at least one background thread was still running at the
    /// deadline and had to be detached. The session is still unusable for
    /// input, but a detached thread may keep the OS resources alive until the
    /// child/PTY finally closes.
    pub timed_out: bool,
}

// ---------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------

struct SessionState {
    /// Kept separate from the child so the child can live on the waiter thread.
    killer: Box<dyn ChildKiller + Send + Sync>,
    exit_status: Option<ExitStatus>,
    wait_error: Option<String>,
    reader_done: bool,
    reader_error: Option<String>,
    reader_bytes: u64,
    size: TerminalSize,
    pid: Option<u32>,
}

struct Shared {
    screen: Mutex<TerminalScreen>,
    /// Input side of the PTY. `None` once input is closed or the session shuts down.
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    /// Master PTY handle. Dropping it closes ConPTY / hangs up the Unix PTY.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    state: Mutex<SessionState>,
    cv: Condvar,
}

impl Shared {
    fn lock_screen(&self) -> MutexGuard<'_, TerminalScreen> {
        self.screen
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn lock_writer(&self) -> MutexGuard<'_, Option<Box<dyn Write + Send>>> {
        self.writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn lock_master(&self) -> MutexGuard<'_, Option<Box<dyn MasterPty + Send>>> {
        self.master
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn lock_state(&self) -> MutexGuard<'_, SessionState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn notify(&self) {
        self.cv.notify_all();
    }
}

fn exit_known(state: &SessionState) -> bool {
    state.exit_status.is_some() || state.wait_error.is_some()
}

// ---------------------------------------------------------------------------
// PtySession
// ---------------------------------------------------------------------------

/// A live interactive terminal session backed by a real PTY.
///
/// # Threading model
///
/// * A **reader thread** blocks on the PTY output, feeds bytes into the
///   [`TerminalScreen`] and records when the output stream closes.
/// * A **waiter thread** blocks on the child process and records its exit
///   status, waking callers of [`PtySession::wait`] / [`PtySession::wait_timeout`].
/// * Input, resize, kill, snapshots and waits all take `&self` and are safe to
///   call from different threads. [`PtySession::shutdown`] takes `&mut self`
///   because it joins the background threads.
///
/// # Lifecycle
///
/// ```no_run
/// use std::time::Duration;
/// use realwor_terminal::{ExitStatus, PtyConfig, PtySession, TerminalSize};
///
/// # fn run() -> Result<(), realwor_terminal::TerminalError> {
/// let config = PtyConfig::shell().with_size(TerminalSize::new(30, 100));
/// let mut session = PtySession::spawn(config)?;
///
/// session.write_input(b"echo hello\r\n")?;
/// let snapshot = session.snapshot();
/// println!("{}", snapshot.text());
///
/// if let Some(status) = session.wait_timeout(Duration::from_secs(5))? {
///     println!("exited: {} ({status})", status.code);
/// }
/// let report = session.shutdown(Duration::from_secs(2));
/// assert!(report.reader_joined || report.timed_out);
/// # Ok(())
/// # }
/// ```
///
/// Dropping an un-shut-down session performs a bounded shutdown automatically.
pub struct PtySession {
    shared: Arc<Shared>,
    reader_thread: Option<JoinHandle<()>>,
    waiter_thread: Option<JoinHandle<()>>,
}

impl PtySession {
    /// Open a PTY and spawn the configured program inside it.
    ///
    /// Returns an error without leaving background threads behind if the PTY
    /// cannot be created, the program cannot be spawned, or a thread cannot be
    /// started.
    pub fn spawn(config: PtyConfig) -> Result<Self, TerminalError> {
        config.size.validate()?;
        if config.program.is_empty() {
            return Err(TerminalError::Spawn("program must not be empty".to_owned()));
        }
        if let Some(cwd) = &config.cwd {
            if !cwd.is_dir() {
                return Err(TerminalError::Spawn(format!(
                    "working directory does not exist or is not a directory: {}",
                    cwd.display()
                )));
            }
        }

        let mut builder = CommandBuilder::new(&config.program);
        for arg in &config.args {
            builder.arg(arg);
        }
        if let Some(cwd) = &config.cwd {
            builder.cwd(cwd);
        }
        for (key, value) in &config.env {
            builder.env(key, value);
        }

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(config.size.into())
            .map_err(|error| TerminalError::OpenPty(error.to_string()))?;

        let mut child = pair
            .slave
            .spawn_command(builder)
            .map_err(|error| TerminalError::Spawn(error.to_string()))?;
        // Drop the slave side: only the master handle (plus the child's own
        // handles) should keep the PTY alive, so closing the master hangs up
        // the session.
        let master = pair.master;
        drop(pair.slave);

        let reader = match master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                // Do not leave an orphaned child behind if the PTY handles cannot be opened.
                let _ = child.kill();
                return Err(TerminalError::OpenReader(error.to_string()));
            }
        };
        let writer = match master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                let _ = child.kill();
                return Err(TerminalError::OpenWriter(error.to_string()));
            }
        };

        let killer = child.clone_killer();
        let pid = child.process_id();

        let shared = Arc::new(Shared {
            screen: Mutex::new(TerminalScreen::with_scrollback(
                config.size.rows as usize,
                config.size.cols as usize,
                config.scrollback,
            )),
            writer: Mutex::new(Some(writer)),
            master: Mutex::new(Some(master)),
            state: Mutex::new(SessionState {
                killer,
                exit_status: None,
                wait_error: None,
                reader_done: false,
                reader_error: None,
                reader_bytes: 0,
                size: config.size,
                pid,
            }),
            cv: Condvar::new(),
        });

        let mut session = PtySession {
            shared,
            reader_thread: None,
            waiter_thread: None,
        };

        match spawn_waiter(child, Arc::clone(&session.shared)) {
            Ok(handle) => session.waiter_thread = Some(handle),
            Err(error) => {
                session.abort_failed_start();
                return Err(error);
            }
        }
        match spawn_reader(reader, Arc::clone(&session.shared)) {
            Ok(handle) => session.reader_thread = Some(handle),
            Err(error) => {
                // No reader thread will ever set `reader_done`.
                session.shared.lock_state().reader_done = true;
                session.abort_failed_start();
                return Err(error);
            }
        }
        Ok(session)
    }

    /// OS process id of the child, if the backend reports one.
    pub fn pid(&self) -> Option<u32> {
        self.shared.lock_state().pid
    }

    /// The current terminal size (pixel fields included).
    pub fn size(&self) -> TerminalSize {
        self.shared.lock_state().size
    }

    /// Send raw bytes to the child exactly as given: no newline translation or
    /// escaping is performed. Callers should encode text as UTF-8 and map keys
    /// to their terminal byte sequences (`"\r"` for Enter on Windows shells,
    /// `0x03` for Ctrl+C, `0x04` for Ctrl+D, etc.).
    ///
    /// Returns [`TerminalError::Closed`] after [`PtySession::close_input`],
    /// [`PtySession::cancel`] or [`PtySession::shutdown`].
    pub fn write_input(&self, data: &[u8]) -> Result<(), TerminalError> {
        if data.is_empty() {
            return Ok(());
        }
        let mut guard = self.shared.lock_writer();
        let writer = guard.as_mut().ok_or(TerminalError::Closed)?;
        writer
            .write_all(data)
            .map_err(|error| TerminalError::Write(error.to_string()))?;
        writer
            .flush()
            .map_err(|error| TerminalError::Write(error.to_string()))
    }

    /// UTF-8 convenience wrapper around [`PtySession::write_input`].
    pub fn write_str(&self, text: &str) -> Result<(), TerminalError> {
        self.write_input(text.as_bytes())
    }

    /// Close the input side of the PTY (EOF / EOT to the child) without killing
    /// it. Returns [`TerminalError::Closed`] if input was already closed.
    pub fn close_input(&self) -> Result<(), TerminalError> {
        let writer = self.shared.lock_writer().take();
        match writer {
            Some(writer) => {
                drop(writer);
                Ok(())
            }
            None => Err(TerminalError::Closed),
        }
    }

    /// Resize the PTY (notifying the child, e.g. via SIGWINCH on Unix) and the
    /// screen grid. The screen is resized only if the PTY resize succeeds.
    pub fn resize(&self, size: TerminalSize) -> Result<(), TerminalError> {
        size.validate()?;
        {
            let master = self.shared.lock_master();
            let master = master.as_ref().ok_or(TerminalError::Closed)?;
            master
                .resize(size.into())
                .map_err(|error| TerminalError::Resize(error.to_string()))?;
        }
        self.shared
            .lock_screen()
            .resize(size.rows as usize, size.cols as usize);
        self.shared.lock_state().size = size;
        Ok(())
    }

    /// Request that the child terminate.
    ///
    /// * Windows: `TerminateProcess` on the direct child.
    /// * Unix: `SIGHUP` to the child process.
    ///
    /// Descendant processes are not explicitly enumerated; closing the PTY
    /// master during shutdown hangs up the session (and ConPTY tears down its
    /// console session). Killing an already-exited child is a no-op.
    ///
    /// A successful return means the termination request was issued (or the
    /// child had already exited); confirm actual termination with
    /// [`PtySession::wait_timeout`] or [`PtySession::try_wait`].
    pub fn kill(&self) -> Result<(), TerminalError> {
        let mut state = self.shared.lock_state();
        if exit_known(&state) {
            return Ok(());
        }
        let result = state.killer.kill();
        drop(state);
        match result {
            Ok(()) => Ok(()),
            // portable-pty 0.9's Windows `WinChildKiller::kill` inverts the
            // TerminateProcess result check: a successful termination surfaces
            // as `Err` whose OS error is 0 ("The operation completed
            // successfully"). Treat that spurious error as success.
            Err(error) if error.raw_os_error() == Some(0) => Ok(()),
            Err(error) => {
                // The child may have exited between the check and the signal;
                // treat that as success.
                let state = self.shared.lock_state();
                if exit_known(&state) {
                    Ok(())
                } else {
                    Err(TerminalError::Kill(error.to_string()))
                }
            }
        }
    }

    /// Non-blocking cancellation: close the input side (EOF/EOT) and send the
    /// kill request to the child. Idempotent; errors are ignored. The waiter
    /// and reader threads observe the shutdown asynchronously; use
    /// [`PtySession::shutdown`] to join them.
    pub fn cancel(&self) {
        let writer = self.shared.lock_writer().take();
        drop(writer);
        let mut state = self.shared.lock_state();
        if !exit_known(&state) {
            let _ = state.killer.kill();
        }
    }

    /// Poll the cached exit status without blocking. Returns `Ok(None)` while
    /// the child is still running.
    pub fn try_wait(&self) -> Result<Option<ExitStatus>, TerminalError> {
        let state = self.shared.lock_state();
        if let Some(error) = &state.wait_error {
            return Err(TerminalError::Wait(error.clone()));
        }
        Ok(state.exit_status.clone())
    }

    /// Wait for the child to exit, blocking the calling thread indefinitely.
    ///
    /// Do **not** call this on a UI thread; use [`PtySession::try_wait`] or
    /// [`PtySession::wait_timeout`] there.
    pub fn wait(&self) -> Result<ExitStatus, TerminalError> {
        let mut state = self.shared.lock_state();
        loop {
            if let Some(error) = &state.wait_error {
                return Err(TerminalError::Wait(error.clone()));
            }
            if let Some(status) = &state.exit_status {
                return Ok(status.clone());
            }
            state = self
                .shared
                .cv
                .wait(state)
                .unwrap_or_else(|poison| poison.into_inner());
        }
    }

    /// Wait up to `timeout` for the child to exit. Returns `Ok(None)` when the
    /// timeout elapses first.
    pub fn wait_timeout(&self, timeout: Duration) -> Result<Option<ExitStatus>, TerminalError> {
        let start = Instant::now();
        let mut state = self.shared.lock_state();
        loop {
            if let Some(error) = &state.wait_error {
                return Err(TerminalError::Wait(error.clone()));
            }
            if let Some(status) = &state.exit_status {
                return Ok(Some(status.clone()));
            }
            let elapsed = start.elapsed();
            if elapsed >= timeout {
                return Ok(None);
            }
            let (guard, _) = self
                .shared
                .cv
                .wait_timeout(state, timeout - elapsed)
                .unwrap_or_else(|poison| poison.into_inner());
            state = guard;
        }
    }

    /// `true` while no exit status (or wait error) has been observed.
    pub fn is_running(&self) -> bool {
        let state = self.shared.lock_state();
        !exit_known(&state)
    }

    /// Total number of bytes consumed from the PTY output so far.
    pub fn bytes_read(&self) -> u64 {
        self.shared.lock_state().reader_bytes
    }

    /// Take a thread-safe snapshot of the visible terminal screen.
    pub fn snapshot(&self) -> TerminalSnapshot {
        self.shared.lock_screen().snapshot()
    }

    /// Fetch up to `max_lines` most recent scrollback lines, oldest first.
    pub fn scrollback(&self, max_lines: usize) -> Vec<Vec<Cell>> {
        self.shared.lock_screen().scrollback(max_lines)
    }

    /// The current window title (OSC 0/2), if any.
    pub fn title(&self) -> Option<String> {
        self.shared.lock_screen().title().map(str::to_owned)
    }

    /// The visible screen as text (rows trimmed of trailing blanks and joined by `'\n'`).
    pub fn screen_text(&self) -> String {
        self.shared.lock_screen().snapshot().text()
    }

    /// Cancel the session and wait (bounded by `timeout`) for its threads to finish.
    ///
    /// Steps: close input and request child termination; wait for the child to
    /// exit; once it has exited, close the PTY master (which unblocks the
    /// reader) and wait for the reader; then join the background threads that
    /// finished before the deadline. The PTY master is closed only after the
    /// child exits because `ClosePseudoConsole` can block while a ConPTY client
    /// is still alive; if the child does not exit in time, the PTY handles are
    /// handed to a detached reaper thread instead so shutdown stays bounded.
    /// Threads still running at the deadline are detached and
    /// `report.timed_out` is set.
    ///
    /// Calling this on an already shut-down session is harmless and returns
    /// quickly.
    pub fn shutdown(&mut self, timeout: Duration) -> ShutdownReport {
        let now = Instant::now();
        // Guard against a panic from `Instant + Duration` for absurd timeouts.
        let deadline = now
            .checked_add(timeout)
            .unwrap_or_else(|| now + Duration::from_secs(86_400 * 365));

        self.cancel();
        // Wait for the kill to land while the PTY is still open. Closing the
        // ConPTY master while the child is alive can block inside
        // ClosePseudoConsole, so only close it after the child has exited.
        let exited = self.wait_state(deadline, exit_known);
        if exited {
            self.close_pty();
            // Closing the master ends the reader's blocking read.
            let _ = self.wait_state(deadline, |state| state.reader_done);
        } else {
            // The child did not exit in time; drop the PTY handles on a
            // detached thread so a blocking close cannot make shutdown (or
            // Drop) unbounded.
            self.detach_pty_handles();
        }

        let (exit_known_now, reader_done_now, exit_status) = {
            let state = self.shared.lock_state();
            (
                exit_known(&state),
                state.reader_done,
                state.exit_status.clone(),
            )
        };

        let mut report = ShutdownReport {
            exit_status,
            waiter_joined: false,
            reader_joined: false,
            timed_out: false,
        };

        match self.waiter_thread.take() {
            Some(handle) => {
                if exit_known_now {
                    // The waiter thread is between recording the status and returning.
                    report.waiter_joined = handle.join().is_ok();
                }
                // Otherwise leave it detached; it may block forever on an unkillable child.
            }
            None => report.waiter_joined = true,
        }
        match self.reader_thread.take() {
            Some(handle) => {
                if reader_done_now {
                    report.reader_joined = handle.join().is_ok();
                }
            }
            None => report.reader_joined = true,
        }
        report.timed_out = !(report.waiter_joined && report.reader_joined);
        report
    }

    // -- internals ----------------------------------------------------------

    /// Wait on the state condvar until `predicate` holds or `deadline` passes.
    fn wait_state<F>(&self, deadline: Instant, predicate: F) -> bool
    where
        F: Fn(&SessionState) -> bool,
    {
        let mut state = self.shared.lock_state();
        loop {
            if predicate(&state) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, _) = self
                .shared
                .cv
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|poison| poison.into_inner());
            state = guard;
        }
    }

    /// Drop any remaining input writer and the master PTY handle, unblocking the
    /// reader thread.
    fn close_pty(&self) {
        let writer = self.shared.lock_writer().take();
        drop(writer);
        let master = self.shared.lock_master().take();
        drop(master);
    }

    /// Drop the PTY handles on a detached thread, for the case where the child
    /// could not be reaped within the shutdown budget.
    fn detach_pty_handles(&self) {
        let writer = self.shared.lock_writer().take();
        let master = self.shared.lock_master().take();
        if writer.is_none() && master.is_none() {
            return;
        }
        // If the thread cannot be started, the closure (and with it the
        // handles) is dropped at this point; that is the same best-effort
        // close, just performed on this thread.
        let _ = thread::Builder::new()
            .name("realwor-pty-reaper".to_owned())
            .spawn(move || {
                drop(writer);
                drop(master);
            });
    }

    /// Bounded cleanup used when a background thread could not be started.
    fn abort_failed_start(&mut self) {
        let _ = self.shutdown(Duration::from_millis(250));
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        let _ = self.shutdown(DEFAULT_SHUTDOWN_TIMEOUT);
    }
}

fn spawn_waiter(
    mut child: Box<dyn Child + Send + Sync>,
    shared: Arc<Shared>,
) -> Result<JoinHandle<()>, TerminalError> {
    thread::Builder::new()
        .name("realwor-pty-waiter".to_owned())
        .spawn(move || {
            let result = child.wait();
            {
                let mut state = shared.lock_state();
                match result {
                    Ok(status) => state.exit_status = Some(ExitStatus::from(status)),
                    Err(error) => state.wait_error = Some(error.to_string()),
                }
            }
            shared.notify();
        })
        .map_err(|error| {
            TerminalError::Thread(format!("failed to start PTY waiter thread: {error}"))
        })
}

fn spawn_reader(
    mut reader: Box<dyn Read + Send>,
    shared: Arc<Shared>,
) -> Result<JoinHandle<()>, TerminalError> {
    thread::Builder::new()
        .name("realwor-pty-reader".to_owned())
        .spawn(move || {
            let mut buffer = [0u8; READ_BUFFER_SIZE];
            let mut total: u64 = 0;
            let mut read_error = None;
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        total += count as u64;
                        // Parse into the screen and collect any terminal-query replies.
                        let replies = {
                            let mut screen = shared.lock_screen();
                            screen.feed(&buffer[..count]);
                            screen.take_replies()
                        };
                        if !replies.is_empty() {
                            // Answer queries (e.g. ConPTY's startup cursor position
                            // report) through the same writer the UI uses. A missing
                            // writer means input was closed/shut down; ignore.
                            let mut writer = shared.lock_writer();
                            if let Some(writer) = writer.as_mut() {
                                let _ = writer.write_all(&replies);
                                let _ = writer.flush();
                            }
                        }
                        shared.lock_state().reader_bytes = total;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        // A closed PTY typically surfaces as an error here (e.g. broken pipe
                        // after shutdown), so this is recorded but not treated as a failure.
                        read_error = Some(error.to_string());
                        break;
                    }
                }
            }
            {
                let mut state = shared.lock_state();
                state.reader_done = true;
                state.reader_error = read_error;
            }
            shared.notify();
        })
        .map_err(|error| {
            TerminalError::Thread(format!("failed to start PTY reader thread: {error}"))
        })
}
