//! Interactive PTY and terminal screen state for Realwor Desktop.
//!
//! This crate is the terminal core for the next UI integration: it spawns a
//! real pseudo-terminal (Windows ConPTY via `portable-pty`, Unix PTY), pumps
//! its output through a VT/ANSI parser into a screen model, and exposes a
//! thread-safe snapshot API for a UI to poll. It contains no UI code and no
//! webview/browser engine; everything is pure Rust.
//!
//! # Layers
//!
//! * [`TerminalScreen`] — a synchronous VT state machine with no I/O: feed raw
//!   bytes, read snapshots. Useful for canned-sequence tests and for parsing
//!   recorded terminal output.
//! * [`PtySession`] — a live PTY plus background reader/waiter threads and a
//!   mutex-protected [`TerminalScreen`]. Configure it with [`PtyConfig`].
//!
//! # Quick start: screen parser
//!
//! ```
//! use realwor_terminal::{Color, TerminalScreen};
//!
//! let mut screen = TerminalScreen::new(4, 20);
//! screen.feed(b"hello\x1b[31m red\x1b[0m\r\nsecond line");
//! let snap = screen.snapshot();
//!
//! assert_eq!(snap.row_text(0), "hello red");
//! assert_eq!(snap.row_text(1), "second line");
//! assert_eq!(snap.cell(0, 6).unwrap().fg, Color::Indexed(1));
//! assert_eq!(snap.cursor_position(), (1, 11));
//! ```
//!
//! # Quick start: PTY session
//!
//! ```no_run
//! use std::time::Duration;
//! use realwor_terminal::{PtyConfig, PtySession, TerminalSize};
//!
//! # fn run() -> Result<(), realwor_terminal::TerminalError> {
//! let mut session = PtySession::spawn(
//!     PtyConfig::shell().with_size(TerminalSize::new(30, 100)),
//! )?;
//!
//! session.write_input(b"echo hello\r\n")?;
//! // Poll the screen from any thread; the reader thread is filling it.
//! let snapshot = session.snapshot();
//! println!("{}", snapshot.text());
//!
//! let status = session.wait_timeout(Duration::from_secs(2))?;
//! let report = session.shutdown(Duration::from_secs(2));
//! assert!(!report.timed_out || report.exit_status.is_some());
//! # let _ = status;
//! # Ok(())
//! # }
//! ```
//!
//! # Threading and lifecycle
//!
//! [`PtySession::spawn`] starts two named background threads:
//!
//! * `realwor-pty-reader` blocks on the PTY output, feeds bytes into the screen
//!   under a mutex, writes any terminal-query replies (cursor position reports,
//!   device attributes, ...) back to the PTY input, and marks the reader done
//!   when the stream closes. These replies are essential on Windows: ConPTY
//!   sends `ESC[6n` at startup and does not draw the prompt until it gets a
//!   cursor position report back.
//! * `realwor-pty-waiter` blocks on the child process and records its exit
//!   status, waking [`PtySession::wait`] / [`PtySession::wait_timeout`].
//!
//! `write_input`, `resize`, `kill`, `cancel`, `snapshot`, `scrollback`,
//! `try_wait`, `wait`, `wait_timeout` and `bytes_read` take `&self`, so a
//! session can be shared behind an `Arc` (it is `Send + Sync`).
//!
//! [`PtySession::shutdown`] takes `&mut self`: it closes input, requests child
//! termination, closes the PTY master to unblock the reader, waits up to the
//! given timeout for both threads to finish, and joins the ones that finished.
//! Threads still running at the deadline are detached and reported via
//! [`ShutdownReport::timed_out`]. Dropping a session runs the same bounded
//! shutdown with [`DEFAULT_SHUTDOWN_TIMEOUT`].
//!
//! # Integration notes for the UI terminal panel
//!
//! The crate is intentionally headless. To wire the terminal panel (not done in
//! this crate; the current panel still runs one-shot commands through
//! `realwor-tools`):
//!
//! 1. **Spawn** a session when the user opens/creates an interactive terminal,
//!    using `PtyConfig::shell()` or an explicit program/args, a `cwd`, extra
//!    environment variables and the panel's current size. Use
//!    [`PtySession::spawn`] on a worker thread if you want to keep the UI
//!    responsive while ConPTY/shell startup happens.
//! 2. **Input**: translate key presses to bytes yourself and call
//!    `write_input`:
//!    * printable text → UTF-8 bytes;
//!    * Enter → `\r` (Windows shells; Unix PTY line discipline maps CR to NL, so
//!      `\r` works there too), Backspace → `0x7f`, Esc → `0x1b`, Ctrl+C → `0x03`,
//!      Ctrl+D → `0x04`, Ctrl+Z → `0x1a`;
//!    * arrow keys: `ESC [ A/B/C/D` normally, or `ESC O A/B/C/D` when
//!      `snapshot.modes.application_cursor_keys` is set;
//!    * paste: wrap in `ESC[200~` / `ESC[201~` when
//!      `snapshot.modes.bracketed_paste` is set.
//! 3. **Render**: poll `snapshot()` on the UI's frame tick (or after its own
//!    timer) and paint `snapshot.cells` row-major using `ch`, `fg`, `bg`,
//!    `attrs` and `wide_tail`. Map `Color::Default` and `Color::Indexed(0..=15)`
//!    to the app theme palette; `Indexed(16..=255)` and `Rgb` are direct.
//!    Draw the cursor from `snapshot.cursor` (respect `visible`). Skip cells
//!    with `wide_tail == true` (the lead glyph covers two columns). Use
//!    `snapshot.title` for the tab label when present.
//! 4. **Scrollback**: keep a viewport offset in the UI and fetch history with
//!    `scrollback(n)` (oldest first) only while the user is scrolled back;
//!    `snapshot().scrollback_len` tells you how many lines exist. When the user
//!    types while scrolled back, most terminals jump to the bottom.
//! 5. **Resize**: call `resize(TerminalSize { rows, cols, pixel_width,
//!    pixel_height })` whenever the panel size or cell metrics change. The
//!    screen and PTY are resized together; no reflow is performed.
//! 6. **Lifecycle**: poll `try_wait()` to show an "exited" state, offer
//!    `kill()`/`cancel()` for stop, and call `shutdown(timeout)` when the tab
//!    closes. Do not call blocking `wait()` on the UI thread.
//!
//! Rendering itself is still pending on the UI side: font loading, glyph
//! rasterization/shaping, cell pixel metrics (for `pixel_width`/`pixel_height`),
//! palette themes, selection/copy, scrollbar widgets and keybinding tables are
//! not part of this crate.
//!
//! # Supported terminal features
//!
//! * Text, CR/LF/BS/TAB, UTF-8 input split across reads, wide (CJK) glyphs with
//!   cell-pair bookkeeping.
//! * Cursor movement and positioning (`CUU/CUD/CUF/CUB/CNL/CPL/CHA/CUP/HVP/VPA/
//!   HPR/VPR/CHT/CBT`), origin mode, scroll margins (DECSTBM).
//! * Erase (`ED`, `EL`, `ECH`), insert/delete (`ICH`, `DCH`, `IL`, `DL`),
//!   scroll up/down (`SU`, `SD`), insert mode (IRM), autowrap (DECAWM).
//! * SGR: bold, dim, italic, underline, blink, inverse, hidden, strikethrough;
//!   16/256-color and 24-bit foreground/background (semicolon and colon forms).
//! * Scrollback with a configurable line limit; lines scrolled off the full
//!   main screen are pushed to scrollback (not on the alternate screen).
//! * Alternate screen (`CSI ? 47 / 1047 / 1049 h/l`), cursor save/restore
//!   (`DECSC/DECRC`, `CSI s/u`), cursor visibility (`?25`), bracketed paste and
//!   application cursor key mode flags (`?2004`, `?1`), window title via OSC
//!   0/2, DECALN, RIS, soft reset (`CSI ! p`), tab stops.
//! * Query replies for cursor position (`CSI 6 n`, `CSI ? 6 n`), DSR status
//!   (`CSI 5 n`), primary device attributes (`CSI c`) and window size
//!   (`CSI 18 t`). [`TerminalScreen`] queues them; drain them with
//!   [`TerminalScreen::take_replies`]. [`PtySession`] does this automatically.
//! * DCS/APC/PM/SOS and unknown/invalid CSI/ESC/OSC sequences are consumed
//!   without printing garbage.
//!
//! # Known limitations
//!
//! * **Not yet integrated into the UI**: the terminal panel still uses one-shot
//!   commands; this crate is the core it will be wired to. FEATURES/README status
//!   is intentionally left to the integrating change.
//! * No renderer/font handling, palette mapping, selection, clipboard, mouse
//!   reporting, or scrollbar; no key encoding helpers (the UI maps keys).
//! * Only the query replies listed above are generated. OSC 10/11 color
//!   queries, DECRQM mode queries, pixel size reports (`CSI 14 t`), XTVERSION
//!   and similar are ignored, so a program that blocks on one of those will
//!   wait. Programs that use [`TerminalScreen`] directly (without
//!   [`PtySession`]) must call [`TerminalScreen::take_replies`] and write the
//!   bytes to their PTY input, or ConPTY shells will not start.
//! * No grapheme clustering: cells store one `char`; combining marks and other
//!   zero-width characters are dropped, and emoji ZWJ sequences are not joined.
//! * Resize is simple truncate/pad in the top-left corner: no reflow, no cursor
//!   anchoring, scroll margins reset, tab stops reset to every 8 columns.
//! * Alternate buffer is simplified: switching always starts with a blank
//!   alternate buffer and leaving discards it (`?47` and `?1047` do not
//!   preserve an alternate-buffer image across switches).
//! * Supported SGR attributes do not include overline, fonts, underline color
//!   (parsed and ignored), blink rate, or cursor style (DECSCUSR ignored).
//! * No sixel/kitty/iTerm graphics, hyperlinks (OSC 8 is consumed), charset
//!   translation (DEC special graphics), or right-to-left/bidi handling.
//! * Erase and scroll-filled cells use the current background color (BCE-like)
//!   with all other attributes reset.
//! * The default shell is `%COMSPEC%`/`cmd.exe` on Windows and `$SHELL`/`/bin/sh`
//!   on Unix; there is no shell discovery or profile handling.
//! * `kill` terminates the direct child; descendants are not enumerated. Closing
//!   the PTY master (in `shutdown`) hangs up the session. A child that cannot be
//!   killed may leave detached `waiter`/`reader` threads after the shutdown
//!   deadline (reported via `ShutdownReport::timed_out`).
//! * `portable-pty` 0.9's Windows child-killer reports a successful
//!   `TerminateProcess` as an `OS error 0` failure; [`PtySession::kill`]
//!   recognises that specific spurious error and treats it as success. On Unix
//!   the cloned killer sends `SIGHUP` to the direct child only.
//! * The Unix backend is implemented through `portable-pty` but the test suite
//!   was only executed on Windows in this change; Unix-only tests are compiled
//!   only on Unix.
//!
//! # Dependencies
//!
//! * `portable-pty` 0.9 — OS PTY backend (ConPTY on Windows, Unix PTY).
//! * `vte` 0.15 — VT parser state machine (screen model is owned here).
//! * `unicode-width` 0.2 — display width of printed characters.

#![forbid(unsafe_code)]

mod error;
mod pty;
mod screen;

pub use error::TerminalError;
pub use pty::{
    ExitStatus, PtyConfig, PtySession, ShutdownReport, TerminalSize, DEFAULT_SHUTDOWN_TIMEOUT,
};
pub use screen::{
    cells_to_text, Attrs, Cell, Color, CursorState, ScreenModes, TerminalScreen, TerminalSnapshot,
    DEFAULT_SCROLLBACK_LINES, MAX_DIMENSION, MAX_SCROLLBACK_LINES,
};
