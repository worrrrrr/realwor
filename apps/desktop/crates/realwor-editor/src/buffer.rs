//! UTF-8 text buffer with byte-offset edits, line/column mapping and line-ending utilities.
//!
//! # Conventions
//!
//! * Offsets are **byte offsets into the buffer's current text**. Every offset accepted by
//!   an editing or position API must lie on a UTF-8 character boundary.
//! * Line breaks are `\n` (LF) or `\r\n` (CRLF). A lone `\r` is an ordinary character.
//! * An offset *between* the `\r` and the `\n` of a CRLF pair is rejected with
//!   [`EditError::SplitsLineBreak`]; no API in this crate ever produces such a position.
//!   This keeps a CRLF pair atomic for editing, cursors, search matches and selections.
//! * [`Position`] uses a zero-based `line` and a zero-based `column` counted in Unicode
//!   scalar values (not bytes). Its `Display` form is the conventional one-based
//!   `line:column`, suitable for a status bar.
//! * Edits are **literal**: text passed to [`TextBuffer::insert`], [`TextBuffer::delete`] or
//!   [`TextBuffer::replace`] is inserted exactly as given and existing line endings are
//!   never rewritten. Use [`TextBuffer::normalize_line_endings`] or
//!   [`LineEnding::normalize`] for explicit conversion, and
//!   [`crate::edit::auto_indent_newline`] (or [`crate::EditorDocument::newline_at`]) to
//!   insert a newline that follows the buffer's detected line ending.
//! * Nothing here performs I/O.

use std::fmt;
use std::ops::Range;

/// A line-ending convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnding {
    /// `\n` (Unix style).
    Lf,
    /// `\r\n` (Windows style).
    CrLf,
}

impl LineEnding {
    /// The literal string for this line ending.
    pub const fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }

    /// Detects the line ending of the first line break in `text`.
    ///
    /// Returns `None` when `text` contains no line break. A lone `\r` is not a line break
    /// and is ignored. Only the first line break is inspected; for mixed endings the first
    /// one wins.
    pub fn detect(text: &str) -> Option<LineEnding> {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                return Some(LineEnding::CrLf);
            }
            if bytes[i] == b'\n' {
                return Some(LineEnding::Lf);
            }
            i += 1;
        }
        None
    }

    /// Returns a copy of `text` with every line break converted to `ending`.
    ///
    /// Lone `\r` characters are preserved. The function is byte-exact for all other
    /// content and never panics.
    pub fn normalize(text: &str, ending: LineEnding) -> String {
        let mut out = String::with_capacity(text.len());
        normalize_into(text, ending, &mut out);
        out
    }
}

impl fmt::Display for LineEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Counts of the different line-break forms in a buffer.
///
/// Useful for diagnostics ("this file has mixed endings") and for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineEndingCounts {
    /// Number of bare `\n` line breaks.
    pub lf: usize,
    /// Number of `\r\n` line breaks.
    pub crlf: usize,
    /// Number of `\r` characters that are not followed by `\n` (ordinary characters).
    pub lone_cr: usize,
}

/// Errors returned by buffer and document operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The offset is past the end of the text.
    OutOfBounds {
        /// The offending offset.
        offset: usize,
        /// Current length of the text in bytes.
        len: usize,
    },
    /// The offset does not lie on a UTF-8 character boundary.
    NotCharBoundary {
        /// The offending offset.
        offset: usize,
    },
    /// The offset lies between the `\r` and the `\n` of a CRLF pair.
    SplitsLineBreak {
        /// The offending offset.
        offset: usize,
    },
    /// A range had `start > end`.
    RangeInverted {
        /// Range start.
        start: usize,
        /// Range end.
        end: usize,
    },
    /// A line index is past the last line.
    InvalidLine {
        /// The offending zero-based line index.
        line: usize,
    },
    /// An empty selection list was supplied where at least one selection is required.
    EmptySelections,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::OutOfBounds { offset, len } => {
                write!(
                    f,
                    "offset {offset} is out of bounds for text of length {len}"
                )
            }
            EditError::NotCharBoundary { offset } => {
                write!(f, "offset {offset} is not a UTF-8 character boundary")
            }
            EditError::SplitsLineBreak { offset } => {
                write!(f, "offset {offset} splits a CRLF line break")
            }
            EditError::RangeInverted { start, end } => {
                write!(f, "range start {start} is greater than range end {end}")
            }
            EditError::InvalidLine { line } => write!(f, "line {line} does not exist"),
            EditError::EmptySelections => f.write_str("at least one selection is required"),
        }
    }
}

impl std::error::Error for EditError {}

/// A zero-based line/column position. `column` counts Unicode scalar values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Position {
    /// Zero-based line index.
    pub line: usize,
    /// Zero-based column index, counted in chars within the line.
    pub column: usize,
}

impl Position {
    /// The position at the start of the first line.
    pub const ZERO: Position = Position { line: 0, column: 0 };

    /// Creates a new position.
    pub const fn new(line: usize, column: usize) -> Self {
        Position { line, column }
    }
}

impl fmt::Display for Position {
    /// Formats the position as one-based `line:column`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line + 1, self.column + 1)
    }
}

/// Normalizes line breaks into `out`, returning how many line breaks changed form.
fn normalize_into(text: &str, ending: LineEnding, out: &mut String) -> usize {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut start = 0usize;
    let mut changed = 0usize;
    while i < bytes.len() {
        let (current, width) = if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n'
        {
            (Some(LineEnding::CrLf), 2)
        } else if bytes[i] == b'\n' {
            (Some(LineEnding::Lf), 1)
        } else {
            (None, 1)
        };
        if let Some(current) = current {
            // `i` and `start` always sit on ASCII line-break boundaries, so these slices are
            // valid UTF-8 ranges.
            out.push_str(&text[start..i]);
            out.push_str(ending.as_str());
            if current != ending {
                changed += 1;
            }
            i += width;
            start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[start..]);
    changed
}

/// Validates a cursor offset for `text`.
///
/// Rejects offsets past the end, offsets inside a multi-byte character and offsets
/// between the `\r` and `\n` of a CRLF pair.
pub fn validate_offset(text: &str, offset: usize) -> Result<(), EditError> {
    let len = text.len();
    if offset > len {
        return Err(EditError::OutOfBounds { offset, len });
    }
    if !text.is_char_boundary(offset) {
        return Err(EditError::NotCharBoundary { offset });
    }
    let bytes = text.as_bytes();
    if offset > 0 && offset < len && bytes[offset - 1] == b'\r' && bytes[offset] == b'\n' {
        return Err(EditError::SplitsLineBreak { offset });
    }
    Ok(())
}

/// Validates a half-open byte range for `text`.
///
/// Both ends must satisfy [`validate_offset`] and `start <= end`.
pub fn validate_range(text: &str, range: &Range<usize>) -> Result<(), EditError> {
    if range.start > range.end {
        return Err(EditError::RangeInverted {
            start: range.start,
            end: range.end,
        });
    }
    validate_offset(text, range.start)?;
    validate_offset(text, range.end)
}

/// A UTF-8 text buffer supporting safe byte-offset edits and line/column mapping.
///
/// The buffer stores the text exactly as supplied, including its original line endings.
/// All edits are literal (see the [module documentation](self)).
///
/// # Examples
///
/// ```
/// use realwor_editor::{LineEnding, Position, TextBuffer};
///
/// let mut buffer = TextBuffer::from_text("fn main() {}");
/// buffer.insert(3, "/*x*/ ").unwrap();
/// assert_eq!(buffer.text(), "fn /*x*/ main() {}");
/// assert_eq!(buffer.line_col(3).unwrap(), Position::new(0, 3));
/// assert_eq!(buffer.offset_of(Position::new(0, 10)).unwrap(), 10);
///
/// // CRLF pairs are preserved and cannot be split by an edit.
/// let mut crlf = TextBuffer::from_text("a\r\nb");
/// assert_eq!(crlf.line_ending(), LineEnding::CrLf);
/// assert!(crlf.delete(1..2).is_err());
/// crlf.insert(1, "X").unwrap();
/// assert_eq!(crlf.text(), "aX\r\nb");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TextBuffer {
    text: String,
}

impl TextBuffer {
    /// Creates an empty buffer.
    pub fn new() -> Self {
        TextBuffer {
            text: String::new(),
        }
    }

    /// Creates a buffer containing `text` verbatim.
    pub fn from_text(text: impl Into<String>) -> Self {
        TextBuffer { text: text.into() }
    }

    /// Returns the buffer's text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Consumes the buffer and returns its text.
    pub fn into_string(self) -> String {
        self.text
    }

    /// Length of the text in bytes.
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Replaces the entire content verbatim.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }

    /// The preferred line ending: the ending of the first line break, or LF when the text
    /// contains no line break.
    pub fn line_ending(&self) -> LineEnding {
        LineEnding::detect(&self.text).unwrap_or(LineEnding::Lf)
    }

    /// Counts LF, CRLF and lone-CR occurrences in the buffer.
    pub fn line_ending_counts(&self) -> LineEndingCounts {
        let bytes = self.text.as_bytes();
        let mut counts = LineEndingCounts::default();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\r' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    counts.crlf += 1;
                    i += 2;
                } else {
                    counts.lone_cr += 1;
                    i += 1;
                }
            } else if bytes[i] == b'\n' {
                counts.lf += 1;
                i += 1;
            } else {
                i += 1;
            }
        }
        counts
    }

    /// Rewrites every line break in the buffer to `ending` in place.
    ///
    /// Returns the number of line breaks that changed form. Lone `\r` characters are left
    /// untouched.
    pub fn normalize_line_endings(&mut self, ending: LineEnding) -> usize {
        let mut out = String::with_capacity(self.text.len());
        let changed = normalize_into(&self.text, ending, &mut out);
        self.text = out;
        changed
    }

    /// Returns the text with every line break converted to `ending`, leaving the buffer
    /// untouched.
    pub fn normalized_text(&self, ending: LineEnding) -> String {
        LineEnding::normalize(&self.text, ending)
    }

    /// Inserts `text` literally at `offset`.
    ///
    /// Inserting an empty string succeeds without changing the buffer.
    ///
    /// # Errors
    ///
    /// Returns an error if `offset` is out of bounds, not a character boundary, or splits
    /// a CRLF pair.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), EditError> {
        validate_offset(&self.text, offset)?;
        if text.is_empty() {
            return Ok(());
        }
        self.text.insert_str(offset, text);
        Ok(())
    }

    /// Deletes `range` and returns the removed text.
    ///
    /// An empty range is a no-op returning an empty string.
    ///
    /// # Errors
    ///
    /// Returns an error if the range is inverted or either end is not a valid offset.
    pub fn delete(&mut self, range: Range<usize>) -> Result<String, EditError> {
        validate_range(&self.text, &range)?;
        if range.is_empty() {
            return Ok(String::new());
        }
        let removed = self.text[range.clone()].to_owned();
        self.text.replace_range(range, "");
        Ok(removed)
    }

    /// Replaces `range` with `text` literally and returns the removed text.
    ///
    /// # Errors
    ///
    /// Returns an error if the range is inverted or either end is not a valid offset.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<String, EditError> {
        validate_range(&self.text, &range)?;
        if range.is_empty() && text.is_empty() {
            return Ok(String::new());
        }
        let removed = self.text[range.clone()].to_owned();
        self.text.replace_range(range, text);
        Ok(removed)
    }

    /// Number of lines. An empty buffer has one (empty) line; a trailing line break starts
    /// a final empty line.
    pub fn line_count(&self) -> usize {
        self.text.bytes().filter(|&b| b == b'\n').count() + 1
    }

    /// Byte range of line `index`, excluding its line terminator.
    ///
    /// For CRLF the returned range ends before `\r`. A lone `\r` is included in the line
    /// content.
    pub fn line_span(&self, index: usize) -> Option<Range<usize>> {
        let bytes = self.text.as_bytes();
        let mut start = 0usize;
        let mut current = 0usize;
        loop {
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'\n' {
                end += 1;
            }
            // `end` points at '\n' (and thus `end < len`) or at EOF. Only strip '\r' when a
            // '\n' actually follows it; a trailing lone '\r' is content.
            let content_end = if end < bytes.len() && end > start && bytes[end - 1] == b'\r' {
                end - 1
            } else {
                end
            };
            if current == index {
                return Some(start..content_end);
            }
            if end == bytes.len() {
                return None;
            }
            start = end + 1;
            current += 1;
        }
    }

    /// Starting byte offset of line `index`, or `None` if the line does not exist.
    pub fn line_start_offset(&self, index: usize) -> Option<usize> {
        self.line_span(index).map(|span| span.start)
    }

    /// Text of line `index` without its line terminator, or `None` if out of bounds.
    pub fn line(&self, index: usize) -> Option<&str> {
        self.line_span(index).map(|span| &self.text[span])
    }

    /// Converts a byte offset to a [`Position`].
    ///
    /// # Errors
    ///
    /// Returns an error for invalid offsets (see [`validate_offset`]).
    pub fn line_col(&self, offset: usize) -> Result<Position, EditError> {
        validate_offset(&self.text, offset)?;
        let bytes = self.text.as_bytes();
        let mut line = 0usize;
        let mut line_start = 0usize;
        for (i, &byte) in bytes[..offset].iter().enumerate() {
            if byte == b'\n' {
                line += 1;
                line_start = i + 1;
            }
        }
        let column = self.text[line_start..offset].chars().count();
        Ok(Position { line, column })
    }

    /// Converts a [`Position`] to a byte offset.
    ///
    /// A `column` past the end of the line clamps to the end of that line (before the line
    /// terminator, i.e. before `\r\n` for CRLF lines).
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidLine`] when `position.line` does not exist.
    pub fn offset_of(&self, position: Position) -> Result<usize, EditError> {
        let span = self
            .line_span(position.line)
            .ok_or(EditError::InvalidLine {
                line: position.line,
            })?;
        let mut offset = span.start;
        for (i, ch) in self.text[span.start..span.end].chars().enumerate() {
            if i >= position.column {
                break;
            }
            offset += ch.len_utf8();
        }
        Ok(offset)
    }
}

impl fmt::Display for TextBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<&str> for TextBuffer {
    fn from(text: &str) -> Self {
        TextBuffer::from_text(text)
    }
}

impl From<String> for TextBuffer {
    fn from(text: String) -> Self {
        TextBuffer { text }
    }
}

impl AsRef<str> for TextBuffer {
    fn as_ref(&self) -> &str {
        &self.text
    }
}
