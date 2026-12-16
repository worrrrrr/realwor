//! The stateful editor document: text, undo/redo, metadata, dirty tracking, selections
//! and the editing-helper entry points.
//!
//! # What this type is (and is not)
//!
//! [`EditorDocument`] is an in-memory document model intended to sit behind a UI text
//! area. It performs **no filesystem I/O** and knows nothing about a file's on-disk
//! contents beyond the `saved_hash`/`saved_revision` bookkeeping described below. Loading
//! and saving are the caller's job:
//!
//! * Load: `EditorDocument::with_path(text, path)` creates a clean document whose language
//!   is detected from the path.
//! * Save: write [`EditorDocument::text`] to disk, then call
//!   [`EditorDocument::mark_saved`]. If the write fails, do not call `mark_saved`.
//!
//! There is no LSP/client, no server, no diagnostics, no file watching and no
//! incremental diffing against disk. The crate is also not a UI toolkit: it produces
//! styles as spans ([`crate::highlighting`]) and edits as text, leaving rendering and input
//! handling to the caller.
//!
//! # Revisions and dirty state
//!
//! * [`EditorDocument::revision`] is a monotonically increasing content version. It is
//!   bumped for every primitive text edit (insert/delete/replace, including edits inside
//!   a group), every undo/redo step and every line-ending normalization that changes the
//!   text. Selection changes and `mark_saved` do not bump it. Caches keyed on the text
//!   (for example [`crate::SearchSession`]) can compare revisions to decide when to
//!   recompute.
//! * [`EditorDocument::is_dirty`] compares a hash of the current text with the hash
//!   recorded by the last [`EditorDocument::mark_saved`] (or by construction). Because it
//!   compares content rather than revision numbers, undoing back to the saved content
//!   makes the document clean again. The hash is a fast non-cryptographic 64-bit FNV-1a
//!   hash used only as a UI dirty indicator; a collision could in theory hide a change,
//!   so do not use it as a security or persistence checksum.
//!
//! # History semantics
//!
//! * Each successful, non-no-op `insert`/`delete`/`replace` is one undo step, unless it is
//!   inside an edit group ([`EditorDocument::begin_edit_group`] /
//!   [`EditorDocument::end_edit_group`]), in which case all edits until the outermost
//!   `end_edit_group` form one step. Groups may be nested.
//! * Recording a new edit (or committing a non-empty group) clears the redo stack.
//! * The undo stack is bounded by [`EditorDocument::history_limit`] entries (default
//!   [`DEFAULT_HISTORY_LIMIT`]); the oldest entries are dropped. A group counts as one
//!   entry regardless of how many primitive edits it holds.
//! * Calling `undo` or `redo` while a group is open first commits the pending group. An
//!   empty group is discarded without creating an undo step.
//! * No-op edits (inserting an empty string, deleting an empty range, replacing a range
//!   with text identical to what it already contains, `end_edit_group` without edits)
//!   neither bump the revision nor create history entries.
//! * Selections are adjusted automatically for each edit and the selection state from
//!   before/after a history step is restored by undo/redo.
//! * [`EditorDocument::clear_history`] discards undo and redo history and abandons any
//!   pending group.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::buffer::{validate_offset, validate_range, EditError, LineEnding, Position, TextBuffer};
use crate::edit::{auto_indent_newline, matching_bracket, toggle_line_comments, IndentStyle};
use crate::history::{EditPatch, History, HistoryEntry};
use crate::language::Language;
use crate::selection::Selection;

/// Default maximum number of undo steps retained per document.
pub const DEFAULT_HISTORY_LIMIT: usize = 200;

/// A fast, deterministic, non-cryptographic 64-bit FNV-1a hash of `text`'s UTF-8 bytes.
///
/// Used by [`EditorDocument::is_dirty`] as a content fingerprint. It is **not** a
/// cryptographic checksum.
pub fn content_hash(text: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in text.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// An editor document: text plus undo/redo history, language, path, selections and dirty
/// tracking.
///
/// See the [module documentation](self) for the exact revision, dirty-state and history
/// semantics.
///
/// # Examples
///
/// ```
/// use realwor_editor::{EditorDocument, Language, SearchOptions};
///
/// let mut doc = EditorDocument::with_path("fn main() {}", "src/main.rs");
/// assert_eq!(doc.language(), Language::Rust);
/// assert!(!doc.is_dirty());
///
/// doc.insert(12, "\n    println!(\"hi\");\n").unwrap();
/// assert!(doc.is_dirty());
///
/// // Grouping collapses several edits into one undo step.
/// doc.begin_edit_group();
/// doc.insert(0, "// a\n").unwrap();
/// doc.insert(0, "// b\n").unwrap();
/// doc.end_edit_group();
/// assert_eq!(doc.undo_len(), 2);
/// assert!(doc.undo());
/// assert_eq!(doc.text(), "fn main() {}\n    println!(\"hi\");\n");
/// assert!(doc.undo());
/// assert_eq!(doc.text(), "fn main() {}");
/// assert!(!doc.is_dirty());
///
/// // Replace-all is undoable as one step.
/// let replaced = doc
///     .replace_all("main", SearchOptions::default(), "start")
///     .unwrap();
/// assert_eq!(replaced, 1);
/// assert_eq!(doc.text(), "fn start() {}");
/// ```
#[derive(Debug, Clone)]
pub struct EditorDocument {
    buffer: TextBuffer,
    path: Option<PathBuf>,
    language: Language,
    revision: u64,
    saved_hash: u64,
    saved_revision: u64,
    history: History,
    group_depth: usize,
    group_patches: Vec<EditPatch>,
    group_before: Vec<Selection>,
    selections: Vec<Selection>,
    indent_style: IndentStyle,
}

impl Default for EditorDocument {
    fn default() -> Self {
        EditorDocument::new("")
    }
}

impl EditorDocument {
    /// Creates a clean document containing `text`, with no path and
    /// [`Language::PlainText`].
    pub fn new(text: &str) -> Self {
        let buffer = TextBuffer::from_text(text);
        let saved_hash = content_hash(buffer.text());
        EditorDocument {
            buffer,
            path: None,
            language: Language::PlainText,
            revision: 0,
            saved_hash,
            saved_revision: 0,
            history: History::new(DEFAULT_HISTORY_LIMIT),
            group_depth: 0,
            group_patches: Vec::new(),
            group_before: Vec::new(),
            selections: vec![Selection::caret(0)],
            indent_style: IndentStyle::default(),
        }
    }

    /// Creates a clean document and detects its language from `path`.
    ///
    /// The path is stored for metadata only; no file is read or written.
    pub fn with_path(text: &str, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let language = Language::from_path(&path);
        let mut document = EditorDocument::new(text);
        document.path = Some(path);
        document.language = language;
        document
    }

    /// Creates a clean document with an explicit language and no path.
    pub fn with_language(text: &str, language: Language) -> Self {
        let mut document = EditorDocument::new(text);
        document.language = language;
        document
    }

    // ------------------------------------------------------------------
    // Text access and position mapping
    // ------------------------------------------------------------------

    /// Returns the document text with its line endings exactly as stored.
    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Returns the underlying buffer.
    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Length of the text in bytes.
    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    /// Whether the document is empty.
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Number of lines (see [`TextBuffer::line_count`]).
    pub fn line_count(&self) -> usize {
        self.buffer.line_count()
    }

    /// Text of a zero-based line without its line terminator.
    pub fn line(&self, index: usize) -> Option<&str> {
        self.buffer.line(index)
    }

    /// The preferred line ending (first line break, or LF when there is none).
    pub fn line_ending(&self) -> LineEnding {
        self.buffer.line_ending()
    }

    /// Converts a byte offset to a zero-based [`Position`].
    ///
    /// # Errors
    ///
    /// Returns an error for offsets that are out of bounds, not on a character boundary,
    /// or that split a CRLF pair.
    pub fn line_col(&self, offset: usize) -> Result<Position, EditError> {
        self.buffer.line_col(offset)
    }

    /// Converts a [`Position`] to a byte offset. Columns past the end of a line clamp to
    /// the end of that line.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::InvalidLine`] when the line does not exist.
    pub fn offset_of(&self, position: Position) -> Result<usize, EditError> {
        self.buffer.offset_of(position)
    }

    // ------------------------------------------------------------------
    // Metadata
    // ------------------------------------------------------------------

    /// The document's path, if any.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The language used for highlighting and comment toggling.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Sets the language explicitly. The path (if any) is left unchanged.
    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    /// Sets the path and re-detects the language from it.
    ///
    /// For example, "Save As" to `notes.md` switches highlighting to Markdown. Unknown
    /// extensions reset the language to [`Language::PlainText`].
    pub fn set_path(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.language = Language::from_path(&path);
        self.path = Some(path);
    }

    /// Clears the path without changing the language.
    ///
    /// Call [`EditorDocument::set_language`] as well if the highlighting should change.
    pub fn clear_path(&mut self) {
        self.path = None;
    }

    /// The indentation style used by [`EditorDocument::newline_at`].
    pub fn indent_style(&self) -> IndentStyle {
        self.indent_style
    }

    /// Sets the indentation style used for new lines and extra indentation.
    pub fn set_indent_style(&mut self, style: IndentStyle) {
        self.indent_style = style;
    }

    // ------------------------------------------------------------------
    // Revisions and dirty state
    // ------------------------------------------------------------------

    /// The current content revision. See the [module documentation](self) for when it
    /// changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The revision at the time of the last [`EditorDocument::mark_saved`] (or
    /// construction).
    pub fn saved_revision(&self) -> u64 {
        self.saved_revision
    }

    /// Hash of the current text (see [`content_hash`]).
    pub fn content_hash(&self) -> u64 {
        content_hash(self.buffer.text())
    }

    /// Whether the current text differs from the content at the last
    /// [`EditorDocument::mark_saved`] (or construction).
    ///
    /// Because content is compared, undoing back to the saved text makes the document
    /// clean again.
    pub fn is_dirty(&self) -> bool {
        self.content_hash() != self.saved_hash
    }

    /// Records the current text as the saved state: clears the dirty flag and updates
    /// [`EditorDocument::saved_revision`].
    ///
    /// The caller must have successfully persisted [`EditorDocument::text`] before
    /// calling this.
    pub fn mark_saved(&mut self) {
        self.saved_hash = self.content_hash();
        self.saved_revision = self.revision;
    }

    // ------------------------------------------------------------------
    // Selections
    // ------------------------------------------------------------------

    /// The primary selection (the first stored selection).
    pub fn selection(&self) -> Selection {
        self.selections[0]
    }

    /// All selections. The first element is the primary one.
    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    /// Replaces all selections with a single selection.
    ///
    /// # Errors
    ///
    /// Returns an error if either endpoint is not a valid caret offset.
    pub fn set_selection(&mut self, selection: Selection) -> Result<(), EditError> {
        self.set_selections([selection])
    }

    /// Replaces all selections.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::EmptySelections`] for an empty iterator, or an offset error
    /// if any endpoint is not a valid caret offset.
    pub fn set_selections(
        &mut self,
        selections: impl IntoIterator<Item = Selection>,
    ) -> Result<(), EditError> {
        let selections: Vec<Selection> = selections.into_iter().collect();
        if selections.is_empty() {
            return Err(EditError::EmptySelections);
        }
        for selection in &selections {
            validate_offset(self.buffer.text(), selection.anchor)?;
            validate_offset(self.buffer.text(), selection.head)?;
        }
        self.selections = selections;
        Ok(())
    }

    /// Appends an additional selection.
    ///
    /// # Errors
    ///
    /// Returns an error if either endpoint is not a valid caret offset.
    pub fn add_selection(&mut self, selection: Selection) -> Result<(), EditError> {
        validate_offset(self.buffer.text(), selection.anchor)?;
        validate_offset(self.buffer.text(), selection.head)?;
        self.selections.push(selection);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------

    /// Inserts `text` literally at `offset` and records one undo step.
    ///
    /// An empty insertion is a no-op.
    ///
    /// # Errors
    ///
    /// Returns an error when `offset` is not a valid caret position.
    pub fn insert(&mut self, offset: usize, text: &str) -> Result<(), EditError> {
        validate_offset(self.buffer.text(), offset)?;
        if text.is_empty() {
            return Ok(());
        }
        let before = self.selections.clone();
        self.buffer.insert(offset, text)?;
        self.revision = self.revision.wrapping_add(1);
        self.selections = self
            .selections
            .iter()
            .map(|selection| selection.after_insert(offset, text.len()))
            .collect();
        let patch = EditPatch {
            start: offset,
            removed: String::new(),
            inserted: text.to_owned(),
        };
        self.record_patch(patch, before);
        Ok(())
    }

    /// Deletes `range` and returns the removed text, recording one undo step.
    ///
    /// An empty range is a no-op.
    ///
    /// # Errors
    ///
    /// Returns an error when the range is inverted or either end is not a valid offset.
    pub fn delete(&mut self, range: Range<usize>) -> Result<String, EditError> {
        validate_range(self.buffer.text(), &range)?;
        if range.is_empty() {
            return Ok(String::new());
        }
        let before = self.selections.clone();
        let removed = self.buffer.delete(range.clone())?;
        self.revision = self.revision.wrapping_add(1);
        self.selections = self
            .selections
            .iter()
            .map(|selection| selection.after_delete(range.clone()))
            .collect();
        let patch = EditPatch {
            start: range.start,
            removed: removed.clone(),
            inserted: String::new(),
        };
        self.record_patch(patch, before);
        Ok(removed)
    }

    /// Replaces `range` with `text` literally and returns the removed text, recording one
    /// undo step.
    ///
    /// If the range already contains exactly `text`, nothing happens and no history entry
    /// is created.
    ///
    /// # Errors
    ///
    /// Returns an error when the range is inverted or either end is not a valid offset.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<String, EditError> {
        validate_range(self.buffer.text(), &range)?;
        let removed = self.buffer.text()[range.clone()].to_owned();
        if removed == text {
            return Ok(removed);
        }
        let before = self.selections.clone();
        self.buffer.replace(range.clone(), text)?;
        self.revision = self.revision.wrapping_add(1);
        self.selections = self
            .selections
            .iter()
            .map(|selection| selection.after_replace(range.clone(), text.len()))
            .collect();
        let patch = EditPatch {
            start: range.start,
            removed: removed.clone(),
            inserted: text.to_owned(),
        };
        self.record_patch(patch, before);
        Ok(removed)
    }

    /// Replaces the whole text as one undoable edit.
    ///
    /// This is an edit, not a load: the dirty state is recomputed against the saved hash,
    /// and the previous content can be restored with `undo`. Construct a new document
    /// (for example with [`EditorDocument::with_path`]) to load content with a clean
    /// history.
    pub fn set_text(&mut self, text: &str) {
        let range = 0..self.len();
        // The range always covers the entire, valid buffer, so this cannot fail.
        let _ = self.replace(range, text);
    }

    /// Rewrites every line break to `ending` as one undoable edit and returns the number
    /// of line breaks that changed form.
    ///
    /// Lone `\r` characters are left untouched. When nothing changes, this is a no-op.
    pub fn normalize_line_endings(&mut self, ending: LineEnding) -> usize {
        let counts = self.buffer.line_ending_counts();
        let changed = match ending {
            LineEnding::Lf => counts.crlf,
            LineEnding::CrLf => counts.lf,
        };
        if changed == 0 {
            return 0;
        }
        let normalized = self.buffer.normalized_text(ending);
        let range = 0..self.len();
        // Replacing the whole buffer with a validated string cannot fail.
        let _ = self.replace(range, &normalized);
        changed
    }

    /// Records one primitive patch, either into the pending group or as its own undo
    /// step. `before` is the selection state before this primitive edit.
    fn record_patch(&mut self, patch: EditPatch, before: Vec<Selection>) {
        if self.group_depth > 0 {
            if self.group_patches.is_empty() {
                self.group_before = before;
            }
            self.group_patches.push(patch);
        } else {
            self.history.push(HistoryEntry {
                patches: vec![patch],
                selection_before: before,
                selection_after: self.selections.clone(),
            });
        }
    }

    // ------------------------------------------------------------------
    // Undo / redo and grouping
    // ------------------------------------------------------------------

    /// Starts an edit group. All edits until the matching [`EditorDocument::end_edit_group`]
    /// become a single undo step.
    ///
    /// Groups may be nested; only the outermost `end_edit_group` commits. A group that
    /// contains no successful, non-no-op edits is discarded without creating an undo
    /// step.
    pub fn begin_edit_group(&mut self) {
        self.group_depth += 1;
    }

    /// Ends the innermost edit group. Commits the group as one undo step when it is the
    /// outermost one, provided at least one edit was recorded.
    ///
    /// Calling this without an open group does nothing.
    pub fn end_edit_group(&mut self) {
        if self.group_depth == 0 {
            return;
        }
        self.group_depth -= 1;
        if self.group_depth == 0 {
            self.commit_group();
        }
    }

    /// Whether an edit group is currently open.
    pub fn is_edit_group_active(&self) -> bool {
        self.group_depth > 0
    }

    /// Commits the pending outermost group, if any, as a single undo step.
    fn commit_group(&mut self) {
        if self.group_patches.is_empty() {
            self.group_before.clear();
            return;
        }
        let patches = std::mem::take(&mut self.group_patches);
        let before = std::mem::take(&mut self.group_before);
        self.history.push(HistoryEntry {
            patches,
            selection_before: before,
            selection_after: self.selections.clone(),
        });
    }

    /// Commits any pending group immediately and resets the group depth.
    fn flush_group(&mut self) {
        if self.group_depth == 0 {
            return;
        }
        self.group_depth = 0;
        self.commit_group();
    }

    /// Undoes the most recent undo step and restores the selections recorded before it.
    ///
    /// If an edit group is open it is committed first, so the pending group is undone as
    /// a whole. Returns `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.flush_group();
        let Some(entry) = self.history.undo() else {
            return false;
        };
        for patch in entry.patches.iter().rev() {
            let inserted_range = patch.start..patch.start + patch.inserted.len();
            self.buffer
                .replace(inserted_range, &patch.removed)
                .expect("realwor-editor: history patch must apply cleanly");
        }
        self.revision = self.revision.wrapping_add(1);
        self.selections = entry.selection_before.clone();
        true
    }

    /// Redoes the most recently undone step and restores the selections recorded after it.
    ///
    /// If an edit group with pending edits is open it is committed first, which clears
    /// the redo stack, so redo returns `false`. Returns `true` when a step was redone.
    pub fn redo(&mut self) -> bool {
        self.flush_group();
        let Some(entry) = self.history.redo() else {
            return false;
        };
        for patch in &entry.patches {
            let removed_range = patch.start..patch.start + patch.removed.len();
            self.buffer
                .replace(removed_range, &patch.inserted)
                .expect("realwor-editor: history patch must apply cleanly");
        }
        self.revision = self.revision.wrapping_add(1);
        self.selections = entry.selection_after.clone();
        true
    }

    /// Whether [`EditorDocument::undo`] would undo a step.
    ///
    /// Counts a pending non-empty edit group as an undoable step (unless the history
    /// limit is zero).
    pub fn can_undo(&self) -> bool {
        self.undo_len() > 0
    }

    /// Whether [`EditorDocument::redo`] would redo a step.
    pub fn can_redo(&self) -> bool {
        self.redo_len() > 0
    }

    /// Number of undo steps currently available.
    ///
    /// A pending non-empty edit group counts as one step. When the history is already at
    /// its limit, committing the pending group drops the oldest entry, so the count stays
    /// at the limit; a limit of `0` means no steps are available.
    pub fn undo_len(&self) -> usize {
        let limit = self.history.limit();
        if !self.group_patches.is_empty() && limit > 0 {
            (self.history.undo_len() + 1).min(limit)
        } else {
            self.history.undo_len()
        }
    }

    /// Number of redo steps currently available.
    pub fn redo_len(&self) -> usize {
        if self.group_patches.is_empty() {
            self.history.redo_len()
        } else {
            // Committing the pending group will clear the redo stack.
            0
        }
    }

    /// Maximum number of undo steps retained.
    pub fn history_limit(&self) -> usize {
        self.history.limit()
    }

    /// Changes the maximum number of retained undo steps.
    ///
    /// The oldest undo and redo entries beyond the new limit are discarded immediately.
    /// A limit of `0` disables history: nothing new is recorded and existing history is
    /// cleared.
    pub fn set_history_limit(&mut self, limit: usize) {
        self.history.set_limit(limit);
    }

    /// Discards all undo and redo history and abandons any pending edit group.
    ///
    /// The document text, selections and dirty state are unaffected.
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.group_depth = 0;
        self.group_patches.clear();
        self.group_before.clear();
    }

    // ------------------------------------------------------------------
    // Editing helpers
    // ------------------------------------------------------------------

    /// Inserts a newline with auto-indentation at `offset`, using the document's
    /// [`IndentStyle`] and detected [`LineEnding`].
    ///
    /// Returns the caret offset immediately after the inserted newline and indentation.
    /// See [`auto_indent_newline`] for the exact (lexical) indentation rule.
    ///
    /// # Errors
    ///
    /// Returns an error when `offset` is not a valid caret position.
    pub fn newline_at(&mut self, offset: usize) -> Result<usize, EditError> {
        let plan = auto_indent_newline(
            self.buffer.text(),
            offset,
            self.indent_style,
            self.buffer.line_ending(),
        )?;
        let cursor = plan.cursor;
        self.insert(offset, &plan.text)?;
        Ok(cursor)
    }

    /// Returns the offset of the bracket matching the bracket at `offset`.
    ///
    /// See [`matching_bracket`] for the lexical matching rules.
    pub fn matching_bracket(&self, offset: usize) -> Option<usize> {
        matching_bracket(self.buffer.text(), offset)
    }

    /// Toggles line comments on the lines touched by `range` as one undoable edit.
    ///
    /// Returns `Some(true)` when comments were added, `Some(false)` when they were
    /// removed, and `None` when nothing was changed (unsupported language, invalid range
    /// or only blank lines). See [`toggle_line_comments`] for details.
    pub fn toggle_comment(&mut self, range: Range<usize>) -> Option<bool> {
        let edit = toggle_line_comments(self.buffer.text(), range, self.language)?;
        match self.replace(edit.range, &edit.replacement) {
            Ok(_) => Some(edit.commented),
            Err(_) => None,
        }
    }
}

impl From<&str> for EditorDocument {
    fn from(text: &str) -> Self {
        EditorDocument::new(text)
    }
}

impl From<String> for EditorDocument {
    fn from(text: String) -> Self {
        EditorDocument::new(&text)
    }
}
