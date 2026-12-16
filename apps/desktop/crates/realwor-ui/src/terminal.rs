//! Interactive PTY terminal runtime for the Terminal tab.
//!
//! The heavy lifting (ConPTY / Unix PTY, VT parsing, ANSI attributes, cursor,
//! scrollback) lives in `realwor-terminal`. This module is the UI-side bridge:
//!
//! * [`TerminalRuntime`] owns at most one [`PtySession`] for the Terminal tab.
//!   [`PtySession::spawn`] can take a while (ConPTY startup), so it runs on a
//!   short-lived worker thread and the session is installed by [`poll`]; the UI
//!   thread only polls snapshots and never blocks on the PTY.
//! * Closing moves the session to a detached reaper thread after a non-blocking
//!   `cancel`, so the tab close action returns immediately while the child is
//!   still terminated and reaped.
//! * Key and paste encoding helpers are pure functions so they can be tested
//!   without a window. The terminal panel wires them to egui events.
//!
//! [`poll`]: TerminalRuntime::poll

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use egui::{Color32, Event, Key, Modifiers};
use realwor_terminal::{
    Cell, Color as TerminalColor, ExitStatus, PtyConfig, PtySession, ScreenModes, ShutdownReport,
    TerminalError, TerminalSize, TerminalSnapshot,
};

use crate::theme;

/// Time budget for joining PTY threads when a terminal is closed or dropped.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Upper bound accepted by the terminal core (rows and columns).
pub const MAX_DIMENSION: u16 = 1000;

/// Clamp a requested terminal size to the range accepted by `realwor-terminal`.
pub fn normalize_size(size: TerminalSize) -> TerminalSize {
    TerminalSize::new(
        size.rows.clamp(1, MAX_DIMENSION),
        size.cols.clamp(1, MAX_DIMENSION),
    )
    .with_pixels(size.pixel_width, size.pixel_height)
}

// ---------------------------------------------------------------------------
// PTY session lifecycle
// ---------------------------------------------------------------------------

/// Coarse lifecycle of the interactive terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalPhase {
    /// No session has been started (or the last one was closed).
    Idle,
    /// The spawn worker is starting the shell inside a new PTY.
    Starting,
    /// The child is running and snapshots are being polled.
    Running,
    /// The child exited; the final screen stays readable until restart/close.
    Exited(ExitStatus),
    /// The PTY or child could not be created, or waiting for the child failed.
    Failed(String),
}

impl TerminalPhase {
    /// Whether a session is being started or is alive (output must be polled).
    pub fn is_active(&self) -> bool {
        matches!(self, TerminalPhase::Starting | TerminalPhase::Running)
    }

    /// Short status label for badges.
    pub fn label(&self) -> &'static str {
        match self {
            TerminalPhase::Idle => "not started",
            TerminalPhase::Starting => "starting",
            TerminalPhase::Running => "running",
            TerminalPhase::Exited(status) => {
                if status.success {
                    "exited"
                } else {
                    "exited (error)"
                }
            }
            TerminalPhase::Failed(_) => "failed",
        }
    }
}

/// Notification returned by [`TerminalRuntime::poll`] so the app can update
/// its status bar without the runtime knowing about UI state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The shell is running inside the PTY.
    Started {
        /// OS process id of the shell, when reported by the backend.
        pid: Option<u32>,
    },
    /// The child process exited.
    Exited(ExitStatus),
    /// The spawn worker could not open the PTY or start the program.
    StartFailed(String),
    /// Waiting for the child reported an error.
    WaitFailed(String),
}

/// UI-side owner of the interactive terminal session.
pub struct TerminalRuntime {
    phase: TerminalPhase,
    /// Installed live (or exited) session. Kept after exit so the final screen
    /// and scrollback stay readable.
    session: Option<PtySession>,
    /// Result channel of the in-flight spawn worker.
    spawn_rx: Option<Receiver<Result<PtySession, TerminalError>>>,
    /// Size requested by the panel. The spawn worker uses it initially and the
    /// session is resized to it once installed / whenever it changes.
    desired_size: TerminalSize,
    snapshot: Option<TerminalSnapshot>,
    /// Lines scrolled up from the live screen (0 = following output).
    scroll_offset: usize,
    /// Cached scrollback lines (oldest first) ending at the current screen.
    scrollback_view: Vec<Vec<Cell>>,
    scrollback_source_len: usize,
    scrollback_source_rows: usize,
    last_error: Option<String>,
    focus_pending: bool,
    /// Whether an idle terminal should be started automatically when the
    /// panel is shown. Cleared by an explicit close so "Close terminal" does
    /// not immediately restart the shell; re-enabled when the Terminal tab is
    /// opened again.
    auto_start: bool,
    program: Option<String>,
    cwd: Option<PathBuf>,
}

impl Default for TerminalRuntime {
    fn default() -> Self {
        Self {
            phase: TerminalPhase::Idle,
            session: None,
            spawn_rx: None,
            desired_size: TerminalSize::new(24, 100),
            snapshot: None,
            scroll_offset: 0,
            scrollback_view: Vec::new(),
            scrollback_source_len: 0,
            scrollback_source_rows: 0,
            last_error: None,
            focus_pending: false,
            auto_start: true,
            program: None,
            cwd: None,
        }
    }
}

impl TerminalRuntime {
    /// Create an idle terminal runtime.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current lifecycle phase.
    pub fn phase(&self) -> &TerminalPhase {
        &self.phase
    }

    /// `true` while the spawn worker or child is active.
    pub fn is_active(&self) -> bool {
        self.phase.is_active()
    }

    /// `true` while the child process is running.
    pub fn is_running(&self) -> bool {
        matches!(self.phase, TerminalPhase::Running)
    }

    /// Last known terminal size (rows/cols requested by the panel).
    pub fn size(&self) -> TerminalSize {
        self.desired_size
    }

    /// Latest snapshot, if a session has produced one.
    pub fn snapshot(&self) -> Option<&TerminalSnapshot> {
        self.snapshot.as_ref()
    }

    /// Cached scrollback lines backing the scrolled-back viewport, oldest
    /// first. The panel maps viewport rows to these lines plus the screen.
    pub fn scrollback_view(&self) -> &[Vec<Cell>] {
        &self.scrollback_view
    }

    /// Number of lines the viewport is scrolled up from live output.
    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Whether the viewport is currently showing scrollback history.
    pub fn is_scrolled_back(&self) -> bool {
        self.scroll_offset > 0
    }

    /// Most recent input / resize / wait error, shown in the panel.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Program configured for the current/last session (for the header).
    pub fn program(&self) -> Option<&str> {
        self.program.as_deref()
    }

    /// Working directory configured for the current/last session.
    pub fn cwd(&self) -> Option<&PathBuf> {
        self.cwd.as_ref()
    }

    /// OS process id of the shell, when a session is installed.
    pub fn pid(&self) -> Option<u32> {
        self.session.as_ref().and_then(|session| session.pid())
    }

    /// Take the "focus the terminal surface" request set when a session
    /// finishes starting.
    pub fn take_focus_pending(&mut self) -> bool {
        std::mem::take(&mut self.focus_pending)
    }

    /// Whether an idle terminal should start automatically when its panel is
    /// shown. True initially and after the Terminal tab is opened; false after
    /// an explicit close so the panel can stay idle until the user starts it.
    pub fn auto_start(&self) -> bool {
        self.auto_start
    }

    /// Re-enable automatic start (called when the Terminal tab is opened).
    pub fn allow_auto_start(&mut self) {
        self.auto_start = true;
    }

    /// Start a new PTY session, replacing any existing one.
    ///
    /// The actual `PtySession::spawn` happens on a worker thread; call
    /// [`TerminalRuntime::poll`] to install the session and observe failures.
    /// Returns an error only when the worker thread itself cannot be started.
    pub fn start(&mut self, mut config: PtyConfig, size: TerminalSize) -> Result<(), String> {
        self.close();
        let size = normalize_size(size);
        self.desired_size = size;
        config.size = size;
        self.program = Some(config.program.clone());
        self.cwd = config.cwd.clone();
        self.phase = TerminalPhase::Starting;
        self.last_error = None;
        self.auto_start = true;

        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("realwor-ui-terminal-spawn".to_owned())
            .spawn(move || {
                let result = PtySession::spawn(config);
                if let Err(mpsc::SendError(result)) = tx.send(result) {
                    // The runtime was dropped or restarted while spawning: do
                    // not leak a live child. Drop-on-send gives the session back.
                    if let Ok(mut session) = result {
                        let _ = session.shutdown(Duration::from_millis(500));
                    }
                }
            });
        match worker {
            Ok(_handle) => {
                self.spawn_rx = Some(rx);
                Ok(())
            }
            Err(error) => {
                let message = format!("could not start the terminal spawn thread: {error}");
                self.phase = TerminalPhase::Failed(message.clone());
                Err(message)
            }
        }
    }

    /// Poll for spawn completion, refresh the snapshot and observe process exit.
    /// Never blocks. Returns lifecycle events for the caller's status line.
    pub fn poll(&mut self) -> Vec<TerminalEvent> {
        let mut events = Vec::new();

        if let Some(rx) = self.spawn_rx.take() {
            match rx.try_recv() {
                Ok(Ok(session)) => {
                    self.last_error = None;
                    let target = self.desired_size;
                    if session.size() != target {
                        if let Err(error) = session.resize(target) {
                            self.last_error =
                                Some(format!("Could not resize the new terminal: {error}"));
                        }
                    }
                    self.snapshot = Some(session.snapshot());
                    self.scroll_offset = 0;
                    self.scrollback_view.clear();
                    self.scrollback_source_len = 0;
                    self.scrollback_source_rows = 0;
                    let pid = session.pid();
                    self.session = Some(session);
                    self.phase = TerminalPhase::Running;
                    self.focus_pending = true;
                    events.push(TerminalEvent::Started { pid });
                }
                Ok(Err(error)) => {
                    let message = format!("Could not start terminal: {error}");
                    self.phase = TerminalPhase::Failed(message.clone());
                    events.push(TerminalEvent::StartFailed(message));
                }
                Err(TryRecvError::Empty) => {
                    self.spawn_rx = Some(rx);
                }
                Err(TryRecvError::Disconnected) => {
                    let message =
                        "the terminal spawn worker stopped before reporting a result".to_owned();
                    self.phase = TerminalPhase::Failed(message.clone());
                    events.push(TerminalEvent::StartFailed(message));
                }
            }
        }

        if let Some(session) = self.session.as_ref() {
            let snapshot = session.snapshot();
            if self.scroll_offset > snapshot.scrollback_len {
                self.scroll_offset = snapshot.scrollback_len;
            }
            if self.scroll_offset > 0 {
                let stale = self.scrollback_source_len != snapshot.scrollback_len
                    || self.scrollback_source_rows != snapshot.rows
                    || self.scrollback_view.is_empty();
                if stale {
                    self.scrollback_view = session.scrollback(self.scroll_offset + snapshot.rows);
                    self.scrollback_source_len = snapshot.scrollback_len;
                    self.scrollback_source_rows = snapshot.rows;
                }
            } else {
                self.scrollback_view.clear();
                self.scrollback_source_len = 0;
                self.scrollback_source_rows = 0;
            }
            self.snapshot = Some(snapshot);

            match session.try_wait() {
                Ok(Some(status)) => {
                    if matches!(self.phase, TerminalPhase::Running) {
                        self.phase = TerminalPhase::Exited(status.clone());
                        events.push(TerminalEvent::Exited(status));
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    let message = error.to_string();
                    let seen = self
                        .last_error
                        .as_deref()
                        .map(|seen| seen.contains(&message))
                        .unwrap_or(false);
                    if !seen {
                        self.last_error = Some(format!("Terminal wait failed: {message}"));
                        events.push(TerminalEvent::WaitFailed(message));
                    }
                }
            }
        }

        events
    }

    /// Write raw bytes to the PTY. Only valid while the child is running.
    pub fn input(&mut self, bytes: &[u8]) -> Result<(), TerminalError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let result = {
            let Some(session) = self.session.as_ref() else {
                return Err(TerminalError::Closed);
            };
            if !matches!(self.phase, TerminalPhase::Running) {
                return Err(TerminalError::Closed);
            }
            session.write_input(bytes)
        };
        match result {
            Ok(()) => {
                // Most terminals jump to the live view when the user types.
                self.scroll_to_bottom();
                Ok(())
            }
            Err(error) => {
                self.last_error = Some(format!("Terminal input failed: {error}"));
                Err(error)
            }
        }
    }

    /// Resize the PTY and screen grid. While the spawn worker is still
    /// starting, the size is remembered and applied once the session arrives.
    pub fn resize(&mut self, size: TerminalSize) -> Result<(), TerminalError> {
        let size = normalize_size(size);
        self.desired_size = size;
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        if !matches!(self.phase, TerminalPhase::Running) {
            return Ok(());
        }
        if session.size() == size {
            return Ok(());
        }
        match session.resize(size) {
            Ok(()) => {
                let snapshot = session.snapshot();
                if self.scroll_offset > snapshot.scrollback_len {
                    self.scroll_offset = snapshot.scrollback_len;
                }
                if self.scroll_offset > 0 {
                    self.scrollback_view = session.scrollback(self.scroll_offset + snapshot.rows);
                    self.scrollback_source_len = snapshot.scrollback_len;
                    self.scrollback_source_rows = snapshot.rows;
                }
                self.snapshot = Some(snapshot);
                Ok(())
            }
            Err(error) => {
                self.last_error = Some(format!("Could not resize terminal: {error}"));
                Err(error)
            }
        }
    }

    /// Ask the child to terminate. Non-blocking; the exit is observed by
    /// [`TerminalRuntime::poll`].
    pub fn kill(&mut self) -> Result<(), TerminalError> {
        let result = match self.session.as_ref() {
            Some(session)
                if !matches!(
                    self.phase,
                    TerminalPhase::Exited(_) | TerminalPhase::Failed(_)
                ) =>
            {
                session.kill()
            }
            _ => Ok(()),
        };
        if let Err(error) = &result {
            self.last_error = Some(format!("Could not kill terminal: {error}"));
        }
        result
    }

    /// Close the session without blocking: cancel the child, hand the session
    /// to a detached reaper thread for joining, and reset to [`TerminalPhase::Idle`].
    /// A spawn worker that is still starting is detached; its result is shut
    /// down by the worker when the channel is gone.
    pub fn close(&mut self) {
        self.spawn_rx = None;
        let session = self.session.take();
        self.reset_state();
        // An explicit close must not be undone by the panel's auto-start.
        self.auto_start = false;
        if let Some(mut session) = session {
            // Issue the termination request now so the child does not outlive
            // this call even if the reaper thread is not scheduled immediately.
            session.cancel();
            let _ = thread::Builder::new()
                .name("realwor-ui-terminal-reaper".to_owned())
                .spawn(move || {
                    let _ = session.shutdown(CLOSE_TIMEOUT);
                });
        }
    }

    /// Close the session and wait (bounded by `timeout`) for the child and the
    /// PTY threads. Intended for tests and deterministic shutdown paths; the UI
    /// uses [`TerminalRuntime::close`] so the frame does not block.
    pub fn shutdown_now(&mut self, timeout: Duration) -> Option<ShutdownReport> {
        self.spawn_rx = None;
        let session = self.session.take();
        self.reset_state();
        session.map(|mut session| session.shutdown(timeout))
    }

    /// Scroll the viewport up by `lines` (towards older scrollback).
    pub fn scroll_up(&mut self, lines: usize) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let new = (self.scroll_offset.saturating_add(lines)).min(snapshot.scrollback_len);
        if new != self.scroll_offset {
            self.scroll_offset = new;
            self.refresh_scrollback();
        }
    }

    /// Scroll the viewport down by `lines` (towards live output).
    pub fn scroll_down(&mut self, lines: usize) {
        let new = self.scroll_offset.saturating_sub(lines);
        if new != self.scroll_offset {
            self.scroll_offset = new;
            if new == 0 {
                self.scrollback_view.clear();
                self.scrollback_source_len = 0;
                self.scrollback_source_rows = 0;
            } else {
                self.refresh_scrollback();
            }
        }
    }

    /// Return to the live view.
    pub fn scroll_to_bottom(&mut self) {
        self.scroll_offset = 0;
        self.scrollback_view.clear();
        self.scrollback_source_len = 0;
        self.scrollback_source_rows = 0;
    }

    fn refresh_scrollback(&mut self) {
        let Some(session) = self.session.as_ref() else {
            self.scrollback_view.clear();
            return;
        };
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        if self.scroll_offset == 0 {
            self.scrollback_view.clear();
            self.scrollback_source_len = 0;
            self.scrollback_source_rows = 0;
            return;
        }
        let offset = self.scroll_offset.min(snapshot.scrollback_len);
        self.scrollback_view = session.scrollback(offset + snapshot.rows);
        self.scrollback_source_len = snapshot.scrollback_len;
        self.scrollback_source_rows = snapshot.rows;
    }

    fn reset_state(&mut self) {
        self.phase = TerminalPhase::Idle;
        self.snapshot = None;
        self.scroll_offset = 0;
        self.scrollback_view.clear();
        self.scrollback_source_len = 0;
        self.scrollback_source_rows = 0;
        self.last_error = None;
        self.focus_pending = false;
    }
}

// ---------------------------------------------------------------------------
// Keyboard / paste encoding
// ---------------------------------------------------------------------------

/// Bytes produced from one frame of egui input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EncodedInput {
    /// Bytes to write to the PTY.
    pub bytes: Vec<u8>,
    /// Page-up (+) / page-down (-) scrollback pages requested with Shift.
    pub scroll_pages: i32,
}

/// Map egui input events to PTY bytes.
///
/// `frame_modifiers` is the keyboard modifier state for the frame and is used
/// to suppress the `Text` event that can accompany Ctrl+letter shortcuts (the
/// key event already produced the control byte). `allow_scrollback` enables
/// Shift+PageUp/PageDown local scrolling on the main screen; on the alternate
/// screen those keys are forwarded to the application instead.
pub fn encode_events(
    events: &[Event],
    frame_modifiers: Modifiers,
    modes: &ScreenModes,
    allow_scrollback: bool,
) -> EncodedInput {
    let mut out = EncodedInput::default();
    let ctrl_text = (frame_modifiers.ctrl || frame_modifiers.command) && !frame_modifiers.alt;
    for event in events {
        match event {
            Event::Text(text) => {
                if !ctrl_text {
                    out.bytes.extend_from_slice(text.as_bytes());
                }
            }
            // egui-winit (with the `clipboard` feature eframe enables) turns
            // Ctrl+C/X/V into Copy/Cut/Paste events before the key event is
            // emitted. In a terminal, Ctrl+C is the interrupt character and
            // Ctrl+X is the next control character, so restore those bytes on
            // the platforms where Ctrl is the command modifier. (On macOS
            // Cmd+C/Cmd+X are real copy/cut shortcuts and are left alone;
            // Ctrl+C there still arrives as a Key event.)
            Event::Copy => {
                if cfg!(not(target_os = "macos")) {
                    out.bytes.push(0x03);
                }
            }
            Event::Cut => {
                if cfg!(not(target_os = "macos")) {
                    out.bytes.push(0x18);
                }
            }
            Event::Paste(text) => {
                out.bytes
                    .extend_from_slice(&encode_paste(text, modes.bracketed_paste));
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if matches!(key, Key::PageUp | Key::PageDown)
                    && modifiers.shift
                    && allow_scrollback
                    && !modes.alternate_screen
                {
                    out.scroll_pages += if *key == Key::PageUp { 1 } else { -1 };
                    continue;
                }
                if let Some(bytes) = encode_key(*key, *modifiers, modes) {
                    out.bytes.extend_from_slice(&bytes);
                }
            }
            _ => {}
        }
    }
    out
}

fn modifier_parameter(modifiers: Modifiers) -> u8 {
    let mut value = 1;
    if modifiers.shift {
        value += 1;
    }
    if modifiers.alt {
        value += 2;
    }
    if modifiers.ctrl {
        value += 4;
    }
    value
}

fn csi_cursor(final_byte: char, modifiers: Modifiers, modes: &ScreenModes) -> Vec<u8> {
    let parameter = modifier_parameter(modifiers);
    if parameter > 1 {
        format!("\x1b[1;{parameter}{final_byte}").into_bytes()
    } else if modes.application_cursor_keys {
        format!("\x1bO{final_byte}").into_bytes()
    } else {
        format!("\x1b[{final_byte}").into_bytes()
    }
}

fn csi_tilde(number: u8, modifiers: Modifiers) -> Vec<u8> {
    let parameter = modifier_parameter(modifiers);
    if parameter > 1 {
        format!("\x1b[{number};{parameter}~").into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

fn function_key(number: u8, modifiers: Modifiers) -> Vec<u8> {
    let parameter = modifier_parameter(modifiers);
    if parameter > 1 {
        format!("\x1b[{number};{parameter}~").into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

/// F1-F4 use SS3 (`ESC O P` ... `ESC O S`) unmodified and the CSI 1;modifier
/// form when any modifier is held; DECCKM does not affect them.
fn ss3_function_key(final_byte: char, modifiers: Modifiers) -> Vec<u8> {
    let parameter = modifier_parameter(modifiers);
    if parameter > 1 {
        format!("\x1b[1;{parameter}{final_byte}").into_bytes()
    } else {
        format!("\x1bO{final_byte}").into_bytes()
    }
}

/// Control byte for Ctrl+<key>, when the key has an ASCII control meaning.
fn control_byte(key: Key) -> Option<u8> {
    let byte = match key {
        Key::A => 0x01,
        Key::B => 0x02,
        Key::C => 0x03,
        Key::D => 0x04,
        Key::E => 0x05,
        Key::F => 0x06,
        Key::G => 0x07,
        Key::H => 0x08,
        Key::I => 0x09,
        Key::J => 0x0a,
        Key::K => 0x0b,
        Key::L => 0x0c,
        Key::M => 0x0d,
        Key::N => 0x0e,
        Key::O => 0x0f,
        Key::P => 0x10,
        Key::Q => 0x11,
        Key::R => 0x12,
        Key::S => 0x13,
        Key::T => 0x14,
        Key::U => 0x15,
        Key::V => 0x16,
        Key::W => 0x17,
        Key::X => 0x18,
        Key::Y => 0x19,
        Key::Z => 0x1a,
        Key::Space => 0x00,
        Key::OpenBracket => 0x1b,
        Key::Backslash => 0x1c,
        Key::CloseBracket => 0x1d,
        Key::Minus => 0x1f,
        Key::Slash => 0x7f,
        _ => return None,
    };
    Some(byte)
}

/// Encode one key press as the byte sequence a terminal application expects.
///
/// Returns `None` for keys that do not produce terminal input on their own
/// (printable text arrives separately as [`Event::Text`]).
pub fn encode_key(key: Key, modifiers: Modifiers, modes: &ScreenModes) -> Option<Vec<u8>> {
    if modifiers.ctrl && !modifiers.alt {
        if let Some(byte) = control_byte(key) {
            return Some(vec![byte]);
        }
    }
    let bytes = match key {
        Key::Enter => vec![b'\r'],
        Key::Backspace => vec![0x7f],
        Key::Tab if modifiers.shift => b"\x1b[Z".to_vec(),
        Key::Tab => vec![b'\t'],
        Key::Escape => vec![0x1b],
        Key::ArrowUp => csi_cursor('A', modifiers, modes),
        Key::ArrowDown => csi_cursor('B', modifiers, modes),
        Key::ArrowRight => csi_cursor('C', modifiers, modes),
        Key::ArrowLeft => csi_cursor('D', modifiers, modes),
        Key::Home => csi_cursor('H', modifiers, modes),
        Key::End => csi_cursor('F', modifiers, modes),
        Key::PageUp => csi_tilde(5, modifiers),
        Key::PageDown => csi_tilde(6, modifiers),
        Key::Insert => csi_tilde(2, modifiers),
        Key::Delete => csi_tilde(3, modifiers),
        Key::F1 => ss3_function_key('P', modifiers),
        Key::F2 => ss3_function_key('Q', modifiers),
        Key::F3 => ss3_function_key('R', modifiers),
        Key::F4 => ss3_function_key('S', modifiers),
        Key::F5 => function_key(15, modifiers),
        Key::F6 => function_key(17, modifiers),
        Key::F7 => function_key(18, modifiers),
        Key::F8 => function_key(19, modifiers),
        Key::F9 => function_key(20, modifiers),
        Key::F10 => function_key(21, modifiers),
        Key::F11 => function_key(23, modifiers),
        Key::F12 => function_key(24, modifiers),
        _ => return None,
    };
    Some(bytes)
}

/// Encode pasted text. Non-bracketed paste normalizes line endings to CR (what
/// interactive shells expect from the keyboard). Bracketed paste wraps the
/// text unchanged in `ESC[200~` ... `ESC[201~`.
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        let mut out = Vec::with_capacity(text.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        return out;
    }
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(b'\r');
            }
            '\n' => out.push(b'\r'),
            other => {
                let mut buffer = [0u8; 4];
                out.extend_from_slice(other.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Colors and cell styles
// ---------------------------------------------------------------------------

/// Standard 16 ANSI colors (VS Code dark terminal palette, readable on the
/// shell's dark canvas).
const ANSI_16: [Color32; 16] = [
    Color32::from_rgb(0x00, 0x00, 0x00),
    Color32::from_rgb(0xcd, 0x31, 0x31),
    Color32::from_rgb(0x0d, 0xbc, 0x79),
    Color32::from_rgb(0xe5, 0xe5, 0x10),
    Color32::from_rgb(0x24, 0x72, 0xc8),
    Color32::from_rgb(0xbc, 0x3f, 0xbc),
    Color32::from_rgb(0x11, 0xa8, 0xcd),
    Color32::from_rgb(0xe5, 0xe5, 0xe5),
    Color32::from_rgb(0x66, 0x66, 0x66),
    Color32::from_rgb(0xf1, 0x4c, 0x4c),
    Color32::from_rgb(0x23, 0xd1, 0x8b),
    Color32::from_rgb(0xf5, 0xf5, 0x43),
    Color32::from_rgb(0x3b, 0x8e, 0xea),
    Color32::from_rgb(0xd6, 0x70, 0xd6),
    Color32::from_rgb(0x29, 0xb8, 0xdb),
    Color32::from_rgb(0xe5, 0xe5, 0xe5),
];

/// Resolve a 256-color palette index (0-15 ANSI, 16-231 color cube, 232-255
/// grayscale ramp) to an RGB color.
pub fn indexed_color(index: u8) -> Color32 {
    match index {
        0..=15 => ANSI_16[index as usize],
        16..=231 => {
            const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let value = index - 16;
            let red = STEPS[(value / 36) as usize];
            let green = STEPS[((value / 6) % 6) as usize];
            let blue = STEPS[(value % 6) as usize];
            Color32::from_rgb(red, green, blue)
        }
        _ => {
            let level = 8u16 + 10u16 * (index as u16 - 232);
            let level = level as u8;
            Color32::from_rgb(level, level, level)
        }
    }
}

/// Resolve a cell color to RGB. `default` is used for [`TerminalColor::Default`].
/// Bold text maps the eight standard colors to their bright variants.
pub fn resolve_cell_color(color: TerminalColor, default: Color32, bold: bool) -> Color32 {
    match color {
        TerminalColor::Default => default,
        TerminalColor::Indexed(index) => {
            let index = if bold && index < 8 { index + 8 } else { index };
            indexed_color(index)
        }
        TerminalColor::Rgb(red, green, blue) => Color32::from_rgb(red, green, blue),
    }
}

/// Resolved visual style of one terminal cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCellStyle {
    /// Glyph color.
    pub fg: Color32,
    /// Cell background.
    pub bg: Color32,
    /// Bold (bright ANSI color + faux-bold double draw).
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underline.
    pub underline: bool,
    /// Strikethrough.
    pub strikethrough: bool,
    /// Blink (the panel hides the glyph on the off phase).
    pub blink: bool,
    /// Concealed (glyph drawn in the background color / skipped).
    pub hidden: bool,
}

fn blend_toward(foreground: Color32, background: Color32, amount: f32) -> Color32 {
    let mix = |a: u8, b: u8| -> u8 {
        (a as f32 + (b as f32 - a as f32) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        mix(foreground.r(), background.r()),
        mix(foreground.g(), background.g()),
        mix(foreground.b(), background.b()),
    )
}

/// Apply SGR attributes and theme defaults to one cell.
pub fn cell_style(cell: &Cell) -> TerminalCellStyle {
    let mut fg = resolve_cell_color(cell.fg, theme::TERM_FG, cell.attrs.bold);
    let mut bg = resolve_cell_color(cell.bg, theme::TERM_BG, false);
    if cell.attrs.inverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.attrs.dim {
        fg = blend_toward(fg, bg, 0.55);
    }
    let hidden = cell.attrs.hidden;
    if hidden {
        fg = bg;
    }
    TerminalCellStyle {
        fg,
        bg,
        bold: cell.attrs.bold,
        italic: cell.attrs.italic,
        underline: cell.attrs.underline,
        strikethrough: cell.attrs.strikethrough,
        blink: cell.attrs.blink,
        hidden,
    }
}

// ---------------------------------------------------------------------------
// Viewport mapping
// ---------------------------------------------------------------------------

/// The cells of one viewport row while possibly scrolled back.
///
/// `offset` is the number of lines scrolled up from the live screen.
/// `scrollback` must hold the most recent `offset + rows` scrollback lines as
/// returned by [`TerminalRuntime::scrollback_view`] (or `PtySession::scrollback`).
/// Rows before the live screen come from `scrollback`; the rest come from the
/// visible snapshot rows shifted down by `offset`.
pub fn viewport_row<'a>(
    snapshot: &'a TerminalSnapshot,
    scrollback: &'a [Vec<Cell>],
    offset: usize,
    row: usize,
) -> Option<&'a [Cell]> {
    if row >= snapshot.rows {
        return None;
    }
    let offset = offset.min(snapshot.scrollback_len);
    if row < offset {
        let start = scrollback.len().checked_sub(offset)?;
        scrollback.get(start + row).map(Vec::as_slice)
    } else {
        snapshot.row_cells(row - offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_terminal::{cells_to_text, CursorState};

    fn modes() -> ScreenModes {
        ScreenModes::default()
    }

    fn plain() -> Modifiers {
        Modifiers::default()
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn canonical_key_sequences_are_encoded() {
        let normal = modes();
        let cases = [
            (Key::Enter, b"\r".to_vec()),
            (Key::Backspace, vec![0x7f]),
            (Key::Tab, b"\t".to_vec()),
            (Key::Escape, vec![0x1b]),
            (Key::ArrowUp, b"\x1b[A".to_vec()),
            (Key::ArrowDown, b"\x1b[B".to_vec()),
            (Key::ArrowRight, b"\x1b[C".to_vec()),
            (Key::ArrowLeft, b"\x1b[D".to_vec()),
            (Key::Home, b"\x1b[H".to_vec()),
            (Key::End, b"\x1b[F".to_vec()),
            (Key::PageUp, b"\x1b[5~".to_vec()),
            (Key::PageDown, b"\x1b[6~".to_vec()),
            (Key::Insert, b"\x1b[2~".to_vec()),
            (Key::Delete, b"\x1b[3~".to_vec()),
            (Key::F1, b"\x1bOP".to_vec()),
            (Key::F5, b"\x1b[15~".to_vec()),
            (Key::F12, b"\x1b[24~".to_vec()),
        ];
        for (key, expected) in cases {
            assert_eq!(
                encode_key(key, plain(), &normal).as_deref(),
                Some(expected.as_slice()),
                "key {key:?}"
            );
        }
        // Printable characters are delivered through Text events, not Key.
        assert_eq!(encode_key(Key::A, plain(), &normal), None);
        assert_eq!(encode_key(Key::Num1, plain(), &normal), None);
    }

    #[test]
    fn application_cursor_mode_uses_ss3_for_arrows_and_home_end() {
        let mut app = modes();
        app.application_cursor_keys = true;
        assert_eq!(
            encode_key(Key::ArrowUp, plain(), &app).unwrap(),
            b"\x1bOA".to_vec()
        );
        assert_eq!(
            encode_key(Key::ArrowLeft, plain(), &app).unwrap(),
            b"\x1bOD".to_vec()
        );
        assert_eq!(
            encode_key(Key::Home, plain(), &app).unwrap(),
            b"\x1bOH".to_vec()
        );
        assert_eq!(
            encode_key(Key::End, plain(), &app).unwrap(),
            b"\x1bOF".to_vec()
        );
        // Modified cursor keys always use the CSI 1;modifier form.
        assert_eq!(
            encode_key(Key::ArrowUp, ctrl(), &app).unwrap(),
            b"\x1b[1;5A".to_vec()
        );
        // PageUp/PageDown and function keys 5+ do not change with DECCKM.
        assert_eq!(
            encode_key(Key::PageUp, plain(), &app).unwrap(),
            b"\x1b[5~".to_vec()
        );
        assert_eq!(
            encode_key(Key::F1, plain(), &app).unwrap(),
            b"\x1bOP".to_vec()
        );
    }

    #[test]
    fn control_keys_ctrl_c_and_shift_tab() {
        let normal = modes();
        assert_eq!(encode_key(Key::C, ctrl(), &normal).unwrap(), vec![0x03]);
        assert_eq!(encode_key(Key::D, ctrl(), &normal).unwrap(), vec![0x04]);
        assert_eq!(encode_key(Key::Z, ctrl(), &normal).unwrap(), vec![0x1a]);
        assert_eq!(encode_key(Key::A, ctrl(), &normal).unwrap(), vec![0x01]);
        assert_eq!(encode_key(Key::Space, ctrl(), &normal).unwrap(), vec![0x00]);
        assert_eq!(
            encode_key(Key::OpenBracket, ctrl(), &normal).unwrap(),
            vec![0x1b]
        );
        assert_eq!(
            encode_key(Key::Tab, shift(), &normal).unwrap(),
            b"\x1b[Z".to_vec()
        );
        // Tab with shift keeps its reverse-tab encoding even with Ctrl held.
        assert_eq!(
            encode_key(
                Key::Tab,
                Modifiers {
                    shift: true,
                    ctrl: true,
                    ..Modifiers::default()
                },
                &normal
            )
            .unwrap(),
            b"\x1b[Z".to_vec()
        );
    }

    #[test]
    fn modified_editing_and_function_keys_include_a_parameter() {
        let normal = modes();
        assert_eq!(
            encode_key(Key::PageDown, shift(), &normal).unwrap(),
            b"\x1b[6;2~".to_vec()
        );
        assert_eq!(
            encode_key(Key::Delete, ctrl(), &normal).unwrap(),
            b"\x1b[3;5~".to_vec()
        );
        assert_eq!(
            encode_key(Key::F5, ctrl(), &normal).unwrap(),
            b"\x1b[15;5~".to_vec()
        );
    }

    #[test]
    fn paste_normalizes_newlines_unless_bracketed() {
        assert_eq!(encode_paste("a\nb", false), b"a\rb".to_vec());
        assert_eq!(encode_paste("a\r\nb", false), b"a\rb".to_vec());
        assert_eq!(encode_paste("a\rb", false), b"a\rb".to_vec());
        assert_eq!(encode_paste("héllo", false), "héllo".as_bytes().to_vec());
        assert_eq!(
            encode_paste("a\nb", true),
            b"\x1b[200~a\nb\x1b[201~".to_vec()
        );
    }

    #[test]
    fn encode_events_maps_text_keys_paste_and_shift_scroll() {
        let normal = modes();
        // Ctrl+C key produces 0x03; the accompanying Text("c") is suppressed.
        let events = vec![
            Event::Key {
                key: Key::C,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl(),
            },
            Event::Text("c".to_owned()),
            Event::Text("hello".to_owned()),
        ];
        let encoded = encode_events(&events, ctrl(), &normal, true);
        assert_eq!(encoded.bytes, b"\x03".to_vec());
        assert_eq!(encoded.scroll_pages, 0);

        // Plain text is delivered while no shortcut modifier is held.
        let encoded = encode_events(&[Event::Text("hello".to_owned())], plain(), &normal, true);
        assert_eq!(encoded.bytes, b"hello".to_vec());

        // egui-winit converts Ctrl+C / Ctrl+X into Copy / Cut events on
        // non-macOS platforms; the terminal must still receive 0x03 / 0x18.
        let encoded = encode_events(&[Event::Copy, Event::Cut], ctrl(), &normal, true);
        if cfg!(not(target_os = "macos")) {
            assert_eq!(encoded.bytes, vec![0x03, 0x18]);
        } else {
            assert!(encoded.bytes.is_empty());
        }

        // Shift+PageUp/PageDown scroll locally on the main screen.
        let scroll_events = vec![
            Event::Key {
                key: Key::PageUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: shift(),
            },
            Event::Key {
                key: Key::PageDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: shift(),
            },
        ];
        let encoded = encode_events(&scroll_events[..1], shift(), &normal, true);
        assert!(encoded.bytes.is_empty());
        assert_eq!(encoded.scroll_pages, 1);
        let encoded = encode_events(&scroll_events[1..], shift(), &normal, true);
        assert!(encoded.bytes.is_empty());
        assert_eq!(encoded.scroll_pages, -1);
        // Without scrollback allowed they are forwarded as modified keys.
        let encoded = encode_events(&scroll_events[..1], shift(), &normal, false);
        assert_eq!(encoded.bytes, b"\x1b[5;2~".to_vec());
        assert_eq!(encoded.scroll_pages, 0);

        // On the alternate screen Shift+PageUp is forwarded to the application.
        let mut alt = modes();
        alt.alternate_screen = true;
        let encoded = encode_events(&scroll_events[..1], shift(), &alt, true);
        assert_eq!(encoded.bytes, b"\x1b[5;2~".to_vec());
        assert_eq!(encoded.scroll_pages, 0);

        // Plain PageUp is always forwarded as keyboard input.
        let plain_page = vec![Event::Key {
            key: Key::PageUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: plain(),
        }];
        let encoded = encode_events(&plain_page, plain(), &normal, true);
        assert_eq!(encoded.bytes, b"\x1b[5~".to_vec());

        // Paste events use the bracketed mode flag.
        let mut bracketed = modes();
        bracketed.bracketed_paste = true;
        let encoded = encode_events(
            &[Event::Paste("x\ny".to_owned())],
            plain(),
            &bracketed,
            true,
        );
        assert_eq!(encoded.bytes, b"\x1b[200~x\ny\x1b[201~".to_vec());
    }

    #[test]
    fn palette_maps_ansi_256_and_truecolor() {
        assert_eq!(indexed_color(0), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed_color(1), Color32::from_rgb(0xcd, 0x31, 0x31));
        assert_eq!(indexed_color(15), Color32::from_rgb(0xe5, 0xe5, 0xe5));
        assert_eq!(indexed_color(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed_color(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(indexed_color(21), Color32::from_rgb(0, 0, 255));
        assert_eq!(indexed_color(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(indexed_color(255), Color32::from_rgb(238, 238, 238));
        assert_eq!(
            resolve_cell_color(TerminalColor::Rgb(1, 2, 3), theme::TERM_FG, false),
            Color32::from_rgb(1, 2, 3)
        );
        assert_eq!(
            resolve_cell_color(TerminalColor::Default, theme::TERM_FG, false),
            theme::TERM_FG
        );
        // Bold promotes the eight standard colors to their bright variants.
        assert_eq!(
            resolve_cell_color(TerminalColor::Indexed(1), theme::TERM_FG, true),
            indexed_color(9)
        );
        // ...but does not touch the extended palette or default color.
        assert_eq!(
            resolve_cell_color(TerminalColor::Indexed(196), theme::TERM_FG, true),
            indexed_color(196)
        );
        assert_eq!(
            resolve_cell_color(TerminalColor::Default, theme::TERM_BG, true),
            theme::TERM_BG
        );
    }

    #[test]
    fn cell_style_handles_inverse_dim_hidden_and_attributes() {
        let mut cell = Cell::blank();
        cell.ch = 'x';
        cell.fg = TerminalColor::Indexed(2);
        cell.bg = TerminalColor::Indexed(4);
        let style = cell_style(&cell);
        assert_eq!(style.fg, indexed_color(2));
        assert_eq!(style.bg, indexed_color(4));
        assert!(!style.bold && !style.italic && !style.underline && !style.strikethrough);

        cell.attrs.inverse = true;
        let style = cell_style(&cell);
        assert_eq!(style.fg, indexed_color(4));
        assert_eq!(style.bg, indexed_color(2));

        cell.attrs.inverse = false;
        cell.attrs.bold = true;
        cell.attrs.italic = true;
        cell.attrs.underline = true;
        cell.attrs.strikethrough = true;
        cell.attrs.blink = true;
        let style = cell_style(&cell);
        assert_eq!(style.fg, indexed_color(10));
        assert!(
            style.bold && style.italic && style.underline && style.strikethrough && style.blink
        );

        cell.attrs.dim = true;
        let dimmed = cell_style(&cell);
        assert_ne!(dimmed.fg, style.fg);
        assert_ne!(dimmed.fg, dimmed.bg);

        cell.attrs.hidden = true;
        let hidden = cell_style(&cell);
        assert!(hidden.hidden);
        assert_eq!(hidden.fg, hidden.bg);
    }

    #[test]
    fn viewport_rows_map_scrollback_then_screen() {
        let mut snapshot = TerminalSnapshot {
            rows: 2,
            cols: 2,
            cells: vec![Cell::blank(); 4],
            cursor: CursorState {
                row: 0,
                col: 0,
                visible: true,
                pending_wrap: false,
            },
            title: None,
            alternate_screen: false,
            scrollback_len: 3,
            modes: ScreenModes::default(),
        };
        snapshot.cells[0].ch = 'A';
        snapshot.cells[1].ch = 'B';
        snapshot.cells[2].ch = 'C';
        snapshot.cells[3].ch = 'D';

        let mut scrollback = Vec::new();
        for text in ["xy", "zw", "uv"] {
            let mut line = vec![Cell::blank(); 2];
            for (index, ch) in text.chars().enumerate() {
                line[index].ch = ch;
            }
            scrollback.push(line);
        }

        let text = |offset: usize, row: usize| -> String {
            cells_to_text(viewport_row(&snapshot, &scrollback, offset, row).unwrap())
        };
        // Live view.
        assert_eq!(text(0, 0), "AB");
        assert_eq!(text(0, 1), "CD");
        // One line back: newest scrollback line above the top screen row.
        assert_eq!(text(1, 0), "uv");
        assert_eq!(text(1, 1), "AB");
        // Two lines back: the two newest scrollback lines.
        assert_eq!(text(2, 0), "zw");
        assert_eq!(text(2, 1), "uv");
        // Fully back: the oldest scrollback line replaces the screen.
        assert_eq!(text(3, 0), "xy");
        assert_eq!(text(3, 1), "zw");
        // Out-of-range row is None.
        assert!(viewport_row(&snapshot, &scrollback, 0, 2).is_none());
    }

    #[test]
    fn runtime_without_session_rejects_input_and_tracks_desired_size() {
        let mut runtime = TerminalRuntime::new();
        assert_eq!(runtime.phase(), &TerminalPhase::Idle);
        assert!(!runtime.is_active());
        assert!(runtime.auto_start());
        assert!(matches!(runtime.input(b"x"), Err(TerminalError::Closed)));
        runtime.resize(TerminalSize::new(40, 120)).unwrap();
        assert_eq!(runtime.size(), TerminalSize::new(40, 120));
        runtime.kill().unwrap();
        // Invalid sizes are clamped to the supported range.
        runtime.resize(TerminalSize::new(0, 5000)).unwrap();
        assert_eq!(runtime.size(), TerminalSize::new(1, 1000));
        assert_eq!(runtime.scroll_offset(), 0);
        assert!(!runtime.is_scrolled_back());
        runtime.scroll_up(10);
        assert_eq!(runtime.scroll_offset(), 0);
        // An explicit close keeps an idle terminal from auto-starting again;
        // reopening the Terminal tab re-enables the automatic start.
        runtime.close();
        assert!(!runtime.auto_start());
        runtime.allow_auto_start();
        assert!(runtime.auto_start());
    }

    #[test]
    fn starting_a_missing_program_reports_failure_without_hanging() {
        let mut runtime = TerminalRuntime::new();
        runtime
            .start(
                PtyConfig::new("definitely-not-a-real-program-realwor-ui")
                    .with_size(TerminalSize::new(10, 40)),
                TerminalSize::new(10, 40),
            )
            .unwrap();
        assert!(runtime.is_active());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut events = Vec::new();
        while std::time::Instant::now() < deadline {
            events.extend(runtime.poll());
            if matches!(runtime.phase(), TerminalPhase::Failed(_)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(runtime.phase(), TerminalPhase::Failed(_)),
            "phase: {:?}",
            runtime.phase()
        );
        assert!(runtime.snapshot().is_none());
        assert!(events
            .iter()
            .any(|event| matches!(event, TerminalEvent::StartFailed(_))));
        // Closing a failed runtime is harmless.
        runtime.close();
        assert_eq!(runtime.phase(), &TerminalPhase::Idle);
        assert!(runtime.last_error().is_none());
    }
}
