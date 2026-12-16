//! Error types for the terminal crate.

use std::fmt;

/// Errors returned by [`crate::PtySession`] operations.
///
/// The variants keep the underlying backend message as a `String` so the public
/// API does not leak `anyhow`/`portable-pty` error types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalError {
    /// The operating-system PTY (Windows ConPTY or a Unix PTY) could not be created.
    OpenPty(String),
    /// The child program could not be spawned inside the PTY.
    Spawn(String),
    /// The PTY output stream (reader) could not be opened.
    OpenReader(String),
    /// The PTY input stream (writer) could not be opened.
    OpenWriter(String),
    /// A background PTY thread could not be started.
    Thread(String),
    /// Writing input to the PTY failed.
    Write(String),
    /// Resizing the PTY (or its signal to the child) failed.
    Resize(String),
    /// Sending a termination signal to the child process failed.
    Kill(String),
    /// Waiting for the child process failed.
    Wait(String),
    /// The session has been shut down (or its input was closed); no more input can be written.
    Closed,
    /// Rows or columns are zero or exceed the supported maximum.
    InvalidSize {
        /// Requested row count.
        rows: u16,
        /// Requested column count.
        cols: u16,
    },
}

impl fmt::Display for TerminalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TerminalError::OpenPty(message) => write!(f, "failed to create PTY: {message}"),
            TerminalError::Spawn(message) => write!(f, "failed to spawn child process in PTY: {message}"),
            TerminalError::OpenReader(message) => write!(f, "failed to open PTY reader: {message}"),
            TerminalError::OpenWriter(message) => write!(f, "failed to open PTY writer: {message}"),
            TerminalError::Thread(message) => write!(f, "failed to start PTY thread: {message}"),
            TerminalError::Write(message) => write!(f, "failed to write PTY input: {message}"),
            TerminalError::Resize(message) => write!(f, "failed to resize PTY: {message}"),
            TerminalError::Kill(message) => write!(f, "failed to kill PTY child: {message}"),
            TerminalError::Wait(message) => write!(f, "failed to wait for PTY child: {message}"),
            TerminalError::Closed => write!(f, "terminal session is closed"),
            TerminalError::InvalidSize { rows, cols } => write!(
                f,
                "invalid terminal size: {rows} rows x {cols} cols (rows and cols must be between 1 and {})",
                crate::screen::MAX_DIMENSION
            ),
        }
    }
}

impl std::error::Error for TerminalError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_displayed_and_are_std_errors() {
        let err = TerminalError::Spawn("boom".to_owned());
        assert!(err.to_string().contains("boom"));
        let err = TerminalError::InvalidSize { rows: 0, cols: 80 };
        assert!(err.to_string().contains("0 rows x 80 cols"));
        let _: &dyn std::error::Error = &TerminalError::Closed;
    }
}
