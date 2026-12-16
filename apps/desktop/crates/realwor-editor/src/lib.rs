//! # realwor-editor
//!
//! A small, dependency-free native editor core for the Realwor desktop agent. It is the
//! reusable model layer that a future UI editor can sit on top of; it is **not** a UI
//! toolkit and performs **no filesystem I/O**.
//!
//! ## What is in the box
//!
//! | Area | Types / functions |
//! |---|---|
//! | Text and positions | [`TextBuffer`], [`Position`], [`LineEnding`], [`LineEndingCounts`], [`EditError`] |
//! | Stateful document | [`EditorDocument`] (text, undo/redo, dirty state, language, path, selections, history bound) |
//! | History | [`EditorDocument::begin_edit_group`] / [`EditorDocument::end_edit_group`], [`EditorDocument::undo`], [`EditorDocument::redo`] |
//! | Search and replace | [`SearchOptions`], [`SearchMatch`], [`find_all`], [`find_next`], [`find_previous`], [`SearchSession`], [`EditorDocument::replace_all`] |
//! | Highlighting | [`highlight`], [`HighlightSpan`], [`TokenKind`], [`Language`] |
//! | Editing helpers | [`auto_indent_newline`], [`matching_bracket`], [`toggle_line_comments`], [`IndentStyle`], [`Selection`] |
//!
//! ## Quick start
//!
//! ```
//! use realwor_editor::{
//!     highlight, EditorDocument, Language, LineEnding, SearchOptions, TokenKind,
//! };
//!
//! // A document whose language is detected from its path (no file is read).
//! let mut doc = EditorDocument::with_path("fn main() {}\n", "src/main.rs");
//! assert_eq!(doc.language(), Language::Rust);
//! assert!(!doc.is_dirty());
//!
//! // UTF-8-safe, byte-offset edits. `newline_at` auto-indents and follows the
//! // detected line ending.
//! doc.insert(12, "\n    let answer = 42;").unwrap();
//! let cursor = doc.newline_at(doc.len()).unwrap();
//! assert_eq!(cursor, doc.len());
//! assert!(doc.is_dirty());
//!
//! // Search is literal, with case-insensitive/whole-word options; replace-all is one
//! // undoable step.
//! let found = doc
//!     .replace_all("answer", SearchOptions::default(), "result")
//!     .unwrap();
//! assert_eq!(found, 1);
//!
//! // Highlighting yields contiguous spans a UI can style.
//! let spans = highlight(doc.text(), doc.language());
//! assert!(spans.iter().any(|span| span.kind == TokenKind::Keyword));
//!
//! // Undo restores the text and the selection state recorded for that step.
//! assert!(doc.undo());
//! assert!(doc.text().contains("answer"));
//!
//! // CRLF files keep their line endings.
//! let mut crlf = EditorDocument::new("a\r\nb");
//! assert_eq!(crlf.line_ending(), LineEnding::CrLf);
//! crlf.insert(1, "X").unwrap();
//! assert_eq!(crlf.text(), "aX\r\nb");
//! ```
//!
//! ## Conventions shared by the whole crate
//!
//! * **Byte offsets.** Offsets are byte indices into the current UTF-8 text. Every offset
//!   accepted by an API is either rejected with [`EditError`] or documented to clamp.
//!   Offsets inside a multi-byte character are rejected.
//! * **Line breaks.** Only `\n` and `\r\n` are line breaks; a lone `\r` is an ordinary
//!   character. A CRLF pair is atomic: positions between `\r` and `\n` are rejected, and
//!   search matches, selections and edits never split one. Line endings are preserved
//!   verbatim on edit; converting them is explicit
//!   ([`EditorDocument::normalize_line_endings`]).
//! * **Positions.** [`Position`] is zero-based (`line`, `column` in Unicode scalar
//!   values). `Display` renders one-based `line:column` for a status bar.
//! * **Determinism.** There is no randomness, no time dependence and no global state.
//!   Highlighting, search and history behave identically across runs.
//! * **No panics on user input.** Editing and query APIs return [`Result`] or `Option`
//!   for invalid input; tokenizers accept arbitrary text. Internal history invariants are
//!   checked with `expect` only for states this crate itself constructed.
//!
//! ## Deliberate non-goals
//!
//! * **No filesystem I/O.** Loading and saving are the caller's responsibility. Use
//!   [`EditorDocument::with_path`] to create a clean document and
//!   [`EditorDocument::mark_saved`] after a successful write. There is no file watcher,
//!   no encoding detection beyond UTF-8 and no atomic-save helper.
//! * **No LSP or language server.** No diagnostics, completion, hover, go-to-definition,
//!   formatting, code actions or server lifecycle. Highlighting is a deterministic
//!   lexical tokenizer, not a parser.
//! * **No UI integration yet.** This crate does not depend on the desktop UI crate and
//!   does not render anything; the existing multiline text area is untouched. Rendering
//!   spans and handling key events is left to a later integration step.
//! * **No regex search.** Patterns and replacements are literal strings.
//!
//! ## Testing
//!
//! Run the crate's tests from the repository root:
//!
//! ```text
//! cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-editor
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod buffer;
pub mod document;
pub mod edit;
pub mod highlighting;
pub mod language;
pub mod search;
pub mod selection;

mod history;

pub use buffer::{
    validate_offset, validate_range, EditError, LineEnding, LineEndingCounts, Position, TextBuffer,
};
pub use document::{content_hash, EditorDocument, DEFAULT_HISTORY_LIMIT};
pub use edit::{
    auto_indent_newline, matching_bracket, toggle_line_comments, CommentEdit, IndentStyle,
    NewlineInsertion,
};
pub use highlighting::{highlight, HighlightSpan, TokenKind};
pub use language::Language;
pub use search::{find_all, find_next, find_previous, SearchMatch, SearchOptions, SearchSession};
pub use selection::Selection;
