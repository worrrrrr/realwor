//! Workspace-facing panel models: file tree, editor buffers, diff, shell and
//! the embedded browser snapshot.
//!
//! These are the real integrations behind the "functional shells":
//!
//! * the file tree calls [`realwor_tools::ListDirTool`] (workspace-confined);
//! * editor buffers are backed by `realwor-editor`'s `EditorDocument` (UTF-8
//!   safe edits, undo/redo, literal search/replace, auto-indent, lexical
//!   highlighting); saves go through [`realwor_tools::WriteFileTool`];
//! * the diff panel's model lives in [`crate::diff_review`]: it fetches
//!   `git diff` through `realwor-git`, parses it with `realwor-diff`, and
//!   applies/reverts parsed file patches with SHA-256 base/result checks;
//! * the terminal's legacy one-shot runner runs commands through
//!   [`realwor_tools::ShellTool`] on a worker thread; the default interactive
//!   terminal lives in [`crate::terminal`] and `realwor-terminal`;
//! * the browser renders HTML with the in-house `realwor-web` engine
//!   (tokenizer → DOM → JavaScript → CSS cascade → layout → display list →
//!   software rasterizer) and shows the resulting bitmap frame as a texture.
//!
//! Everything that is *not* wired yet is reported in the panel UI instead of
//! being simulated.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use realwor_agent_core::{Tool, ToolContext};
use realwor_editor::{
    EditError, EditorDocument, HighlightSpan, Language, SearchMatch, SearchOptions, SearchSession,
    Selection,
};
use realwor_tools::{ListDirTool, WriteFileTool};
use realwor_web::{
    BrowserRuntime, CookieJar, DisplayList, Document, LayoutBox, LayoutEngine, LayoutResult,
    LoadedPage, NavigationRequest, PageLoader, Rect, SoftwareRenderer, StyleResolver, Url,
};

/// Key of the workspace root in the file tree maps.
pub const ROOT_KEY: &str = ".";

/// Largest file the built-in editor loads (UTF-8 bytes).
pub const EDITOR_MAX_BYTES: u64 = 512 * 1024;

/// Default viewport width used for browser snapshots (CSS pixels).
pub const BROWSER_VIEWPORT_WIDTH: f32 = 960.0;

/// Snapshots are cropped to this height to bound render time, memory and
/// texture size.
pub const BROWSER_MAX_SNAPSHOT_HEIGHT: u32 = 2400;

/// Maximum number of automatic (script- or event-initiated) navigations in a
/// row before the Browser tab stops the chain as a navigation loop. Pages that
/// navigate to a URL already in the chain, or to the current URL, stop earlier.
pub const BROWSER_MAX_AUTO_NAVIGATIONS: usize = 8;

// ---------------------------------------------------------------------------
// File tree
// ---------------------------------------------------------------------------

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// Workspace-relative path without a trailing slash.
    pub path: String,
    /// Last path segment.
    pub name: String,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Whether `list_dir` marked the entry as a symlink/junction (`@`).
    pub is_link: bool,
}

/// Lazily-loaded workspace file tree backed by `list_dir`.
#[derive(Clone, Debug, Default)]
pub struct FileTreeState {
    /// Child entries per directory key (`"."` for the workspace root).
    pub children: BTreeMap<String, Vec<FileEntry>>,
    /// Directories currently expanded.
    pub expanded: BTreeSet<String>,
    /// Last listing error per directory key.
    pub errors: BTreeMap<String, String>,
    /// Whether the most recent `list_dir` output was truncated.
    pub truncated: bool,
}

impl FileTreeState {
    /// Reload the workspace root and every expanded directory.
    pub fn reload(&mut self, workspace: &Path) {
        self.children.clear();
        self.errors.clear();
        self.truncated = false;
        self.load_dir(workspace, ROOT_KEY);
        let expanded: Vec<String> = self.expanded.iter().cloned().collect();
        for dir in expanded {
            self.load_dir(workspace, &dir);
        }
    }

    /// List one directory through `ListDirTool` and cache its children.
    ///
    /// Returns `true` when the listing succeeded.
    pub fn load_dir(&mut self, workspace: &Path, dir: &str) -> bool {
        let tool = ListDirTool::new();
        let context = ToolContext::new(workspace.to_path_buf());
        let path_arg = if dir == ROOT_KEY { "." } else { dir };
        let arguments = serde_json::json!({ "path": path_arg });
        match tool.call(arguments, &context) {
            Ok(result) if !result.is_error => {
                let (entries, truncated) = parse_list_dir(&result.content);
                self.truncated |= truncated;
                self.children.insert(dir.to_owned(), entries);
                self.errors.remove(dir);
                true
            }
            Ok(result) => {
                self.errors.insert(dir.to_owned(), result.content);
                false
            }
            Err(error) => {
                self.errors.insert(dir.to_owned(), error.to_string());
                false
            }
        }
    }

    /// Expand or collapse a directory, loading it on first expansion.
    pub fn toggle(&mut self, workspace: &Path, dir: &str) {
        if self.expanded.contains(dir) {
            self.expanded.remove(dir);
            return;
        }
        // Re-list on expand so the tree reflects changes made since last time.
        self.load_dir(workspace, dir);
        self.expanded.insert(dir.to_owned());
    }

    /// Collapse every directory (children stay cached).
    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// Cached children of a directory.
    pub fn entries(&self, dir: &str) -> &[FileEntry] {
        self.children.get(dir).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Last error for a directory, if any.
    pub fn error(&self, dir: &str) -> Option<&str> {
        self.errors.get(dir).map(String::as_str)
    }

    /// Number of root entries.
    pub fn root_count(&self) -> usize {
        self.children.get(ROOT_KEY).map(Vec::len).unwrap_or(0)
    }
}

/// Parse `list_dir` output into entries.
///
/// The tool prints workspace-relative paths; directories end with `/` and
/// symlinks/junctions with `@`. Pseudo-lines such as `(empty directory)` and
/// `[truncated: ...]` are not entries.
pub fn parse_list_dir(output: &str) -> (Vec<FileEntry>, bool) {
    let mut entries = Vec::new();
    let mut truncated = false;
    for raw in output.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if line == "(empty directory)" {
            continue;
        }
        if line.starts_with("[truncated") {
            truncated = true;
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            // Other pseudo-lines printed by the tool.
            continue;
        }
        let (without_link, is_link) = match line.strip_suffix('@') {
            Some(stripped) => (stripped, true),
            None => (line, false),
        };
        let (without_slash, is_dir) = match without_link.strip_suffix('/') {
            Some(stripped) => (stripped, true),
            None => (without_link, false),
        };
        let path = without_slash.replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path.as_str()).to_owned();
        entries.push(FileEntry {
            path,
            name,
            is_dir,
            is_link,
        });
    }
    (entries, truncated)
}

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

/// Validate a workspace-relative path lexically.
///
/// Absolute paths, `..` and path prefixes other than normal components are
/// rejected. This is a UI convenience: the actual tools re-check containment
/// (including symlinks and Windows junctions) before touching the filesystem.
pub fn safe_relative_path(input: &str) -> Result<PathBuf, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("path is empty".to_owned());
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err(format!(
            "`{trimmed}` is absolute; enter a workspace-relative path"
        ));
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(format!("`{trimmed}` contains `..`, which is not allowed"))
            }
            _ => {
                return Err(format!(
                    "`{trimmed}` contains an unsupported path component"
                ))
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err("path is empty".to_owned());
    }
    Ok(out)
}

pub(crate) fn parent_chain_inside(workspace_canon: &Path, full: &Path) -> bool {
    let mut probe = full.parent();
    while let Some(dir) = probe {
        if dir.as_os_str().is_empty() {
            break;
        }
        if let Ok(canon) = fs::canonicalize(dir) {
            return canon.starts_with(workspace_canon);
        }
        probe = dir.parent();
    }
    false
}

// ---------------------------------------------------------------------------
// Editor buffers
// ---------------------------------------------------------------------------

/// Find/replace bar state for one editor buffer.
#[derive(Clone, Debug)]
pub struct EditorSearchState {
    /// Whether the find/replace bar is visible.
    pub open: bool,
    /// Literal search pattern.
    pub query: String,
    /// Literal replacement text.
    pub replacement: String,
    /// Match case exactly.
    pub case_sensitive: bool,
    /// Require matches not to be adjacent to an alphanumeric character or `_`.
    pub whole_word: bool,
    /// Byte range of the match currently selected/highlighted, if any.
    pub current: Option<Range<usize>>,
    /// Last replace/navigation result shown in the find bar.
    pub status: Option<String>,
    /// Cached matches with the document revision they were computed for.
    session: SearchSession,
}

impl Default for EditorSearchState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            replacement: String::new(),
            case_sensitive: true,
            whole_word: false,
            current: None,
            status: None,
            session: SearchSession::new("", SearchOptions::default()),
        }
    }
}

impl EditorSearchState {
    /// The search options selected in the UI; navigation always wraps.
    pub fn options(&self) -> SearchOptions {
        SearchOptions {
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            wrap: true,
        }
    }

    /// Recompute the cached matches when the document revision, pattern or options changed.
    pub fn refresh(&mut self, document: &EditorDocument) {
        let options = self.options();
        if self.session.options() != options {
            self.session.set_options(options);
        }
        if self.session.pattern() != self.query.as_str() {
            self.session.set_pattern(self.query.clone());
        }
        self.session.refresh_document(document);
        if let Some(current) = &self.current {
            if !self.session.matches().iter().any(|m| m.range() == *current) {
                self.current = None;
            }
        }
    }

    /// Cached matches for the current document revision (call [`Self::refresh`] first).
    pub fn matches(&self) -> &[SearchMatch] {
        self.session.matches()
    }

    /// Number of cached matches.
    pub fn match_count(&self) -> usize {
        self.session.matches().len()
    }

    /// Index of [`Self::current`] within [`Self::matches`], if it is still a match.
    pub fn current_index(&self) -> Option<usize> {
        let current = self.current.as_ref()?;
        self.session
            .matches()
            .iter()
            .position(|found| found.range() == *current)
    }
}

/// Cached lexical highlight spans for one text/language pair.
#[derive(Clone, Debug)]
pub(crate) struct HighlightCache {
    pub(crate) language: Language,
    pub(crate) hash: u64,
    pub(crate) spans: Vec<HighlightSpan>,
}

/// The in-app editor buffer for one workspace file, backed by [`EditorDocument`].
///
/// `document` is the authoritative editing model (text, undo/redo, dirty state,
/// language and search). `text` is a compatibility mirror of `document.text()`:
/// callers that assign to the mirror directly have their text folded back into
/// the document as one undoable edit by [`EditorBuffer::sync_text_mirror`] before
/// any document, search or save operation.
#[derive(Clone, Debug)]
pub struct EditorBuffer {
    /// Workspace-relative path (normalised with `/`).
    pub path: String,
    /// Mirror of `document.text()`, kept in sync by [`EditorBuffer`] operations.
    pub text: String,
    /// Authoritative editing source (text, undo/redo, dirty state, language).
    pub document: EditorDocument,
    /// The file did not exist when the buffer was opened.
    pub is_new: bool,
    /// Loading failed (binary, too large, outside workspace, ...); editing and
    /// saving are disabled.
    pub read_only: bool,
    /// Last operation status line.
    pub status: Option<String>,
    /// Last error, if any.
    pub error: Option<String>,
    /// Byte length of the loaded text.
    pub bytes_loaded: usize,
    /// Find/replace bar state.
    pub search: EditorSearchState,
    /// Selection to apply to the egui text widget on the next frame (after a
    /// programmatic edit, undo/redo or search navigation).
    pub(crate) pending_cursor: Option<Selection>,
    /// Byte offset the editor should scroll into view on the next frame.
    pub(crate) pending_reveal: Option<usize>,
    /// Cached highlight spans for the current text.
    pub(crate) highlight_cache: Option<HighlightCache>,
}

impl EditorBuffer {
    /// Open a buffer for a workspace-relative path, loading it if it exists.
    pub fn load(workspace: &Path, relative: &str) -> Self {
        let path = relative.trim().replace('\\', "/");
        let mut buffer = Self {
            document: EditorDocument::with_path("", &path),
            path,
            text: String::new(),
            is_new: false,
            read_only: false,
            status: None,
            error: None,
            bytes_loaded: 0,
            search: EditorSearchState::default(),
            pending_cursor: None,
            pending_reveal: None,
            highlight_cache: None,
        };
        let rel = match safe_relative_path(relative) {
            Ok(rel) => rel,
            Err(message) => {
                buffer.fail(message);
                return buffer;
            }
        };
        let workspace_canon = match fs::canonicalize(workspace) {
            Ok(path) => path,
            Err(error) => {
                buffer.fail(format!("workspace is not accessible: {error}"));
                return buffer;
            }
        };
        let full = workspace_canon.join(&rel);
        match fs::canonicalize(&full) {
            Ok(canon) => {
                if !canon.starts_with(&workspace_canon) {
                    buffer.fail(format!("`{}` resolves outside the workspace", buffer.path));
                    return buffer;
                }
                let metadata = match fs::metadata(&canon) {
                    Ok(metadata) => metadata,
                    Err(error) => {
                        buffer.fail(format!("cannot inspect file: {error}"));
                        return buffer;
                    }
                };
                if metadata.is_dir() {
                    buffer.fail(format!("`{}` is a directory, not a file", buffer.path));
                    return buffer;
                }
                if metadata.len() > EDITOR_MAX_BYTES {
                    buffer.fail(format!(
                        "file is {} bytes; the built-in editor loads at most {} bytes",
                        metadata.len(),
                        EDITOR_MAX_BYTES
                    ));
                    return buffer;
                }
                match fs::read_to_string(&canon) {
                    Ok(text) => {
                        buffer.bytes_loaded = text.len();
                        buffer.text = text.clone();
                        buffer.document = EditorDocument::with_path(&text, &buffer.path);
                        buffer.status =
                            Some(format!("Loaded {} bytes from disk", buffer.bytes_loaded));
                    }
                    Err(error) => {
                        buffer.fail(format!("cannot read file as UTF-8 text: {error}"));
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if !parent_chain_inside(&workspace_canon, &full) {
                    buffer.fail(format!("`{}` resolves outside the workspace", buffer.path));
                    return buffer;
                }
                buffer.is_new = true;
                buffer.status = Some("New file — not created yet".to_owned());
            }
            Err(error) => {
                buffer.fail(format!("cannot open file: {error}"));
            }
        }
        buffer
    }

    fn fail(&mut self, message: String) {
        self.read_only = true;
        self.text.clear();
        self.document = EditorDocument::with_path("", &self.path);
        self.highlight_cache = None;
        self.status = Some("Not editable".to_owned());
        self.error = Some(message);
    }

    /// Fold a directly assigned [`Self::text`] mirror into the document as one undoable edit.
    pub fn sync_text_mirror(&mut self) {
        if self.text != self.document.text() {
            self.document.set_text(&self.text);
            self.pending_cursor = Some(self.document.selection());
            self.pending_reveal = None;
        }
    }

    /// Copy the document text into the compatibility mirror after a document edit.
    fn after_document_edit(&mut self) {
        self.text = self.document.text().to_owned();
        self.pending_cursor = Some(self.document.selection());
    }

    /// Whether the buffer differs from the last saved text.
    pub fn is_dirty(&self) -> bool {
        !self.read_only && (self.document.is_dirty() || self.text != self.document.text())
    }

    /// Highlight spans cached by the most recent editor render, if any.
    ///
    /// The Editor tab fills this cache from `realwor_editor::highlight` whenever
    /// the text or language changes; this is `None` before the first render.
    pub fn cached_highlight_spans(&self) -> Option<&[HighlightSpan]> {
        self.highlight_cache
            .as_ref()
            .map(|cache| cache.spans.as_slice())
    }

    /// Insert `text` at a byte offset as one undoable edit.
    pub fn insert_text(&mut self, offset: usize, text: &str) -> Result<(), EditError> {
        self.sync_text_mirror();
        if text.is_empty() {
            return self.document.insert(offset, text);
        }
        // Put the document caret at the insertion point first so the edit's
        // selection bookkeeping (undo/redo restore) lands after the inserted text.
        let _ = self.document.set_selection(Selection::caret(offset));
        let result = self.document.insert(offset, text);
        if result.is_ok() {
            self.after_document_edit();
        }
        result
    }

    /// Insert a newline with auto-indentation at `offset`, using the document's
    /// indent style and detected line ending. Returns the caret offset after the
    /// inserted newline and indentation.
    pub fn newline_at(&mut self, offset: usize) -> Result<usize, EditError> {
        self.sync_text_mirror();
        let _ = self.document.set_selection(Selection::caret(offset));
        let cursor = self.document.newline_at(offset)?;
        self.text = self.document.text().to_owned();
        self.pending_cursor = Some(Selection::caret(cursor));
        self.pending_reveal = None;
        Ok(cursor)
    }

    /// Undo the most recent edit step. Returns `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.sync_text_mirror();
        let changed = self.document.undo();
        if changed {
            self.after_document_edit();
            self.pending_reveal = Some(self.document.selection().head);
        }
        changed
    }

    /// Redo the most recently undone edit step. Returns `false` when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        self.sync_text_mirror();
        let changed = self.document.redo();
        if changed {
            self.after_document_edit();
            self.pending_reveal = Some(self.document.selection().head);
        }
        changed
    }

    /// Toggle line comments on the lines touched by the current selection as one
    /// undoable edit. Returns `Some(commented)` when something changed.
    pub fn toggle_comment(&mut self) -> Option<bool> {
        self.sync_text_mirror();
        let range = self.document.selection().range();
        let result = self.document.toggle_comment(range);
        if result.is_some() {
            self.after_document_edit();
            self.pending_reveal = Some(self.document.selection().head);
        }
        result
    }

    /// Reload the buffer from disk, discarding unsaved edits. The find-bar inputs
    /// (not the current match) are kept.
    pub fn reload(&mut self, workspace: &Path) {
        let old = std::mem::take(&mut self.search);
        let mut fresh = Self::load(workspace, &self.path);
        fresh.search.open = old.open;
        fresh.search.query = old.query;
        fresh.search.replacement = old.replacement;
        fresh.search.case_sensitive = old.case_sensitive;
        fresh.search.whole_word = old.whole_word;
        *self = fresh;
    }

    /// Save through `WriteFileTool` (workspace confinement + atomic write) and
    /// mark the document clean on success.
    pub fn save(&mut self, workspace: &Path) -> Result<(), String> {
        if self.read_only {
            return Err(self
                .error
                .clone()
                .unwrap_or_else(|| "buffer is read-only".to_owned()));
        }
        if let Err(message) = safe_relative_path(&self.path) {
            self.error = Some(message.clone());
            self.status = Some("Save failed".to_owned());
            return Err(message);
        }
        // Fold any direct assignment to the compatibility mirror into the document.
        self.sync_text_mirror();
        let content = self.document.text().to_owned();
        let tool = WriteFileTool::new();
        let context = ToolContext::new(workspace.to_path_buf());
        let arguments = serde_json::json!({ "path": self.path, "content": content });
        match tool.call(arguments, &context) {
            Ok(result) if result.is_error => {
                self.error = Some(result.content.clone());
                self.status = Some("Save failed".to_owned());
                Err(result.content)
            }
            Ok(_) => {
                self.document.mark_saved();
                self.text = self.document.text().to_owned();
                self.is_new = false;
                self.bytes_loaded = content.len();
                self.error = None;
                self.status = Some(format!("Saved {} bytes via write_file", content.len()));
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.error = Some(message.clone());
                self.status = Some("Save failed".to_owned());
                Err(message)
            }
        }
    }

    /// Recompute search matches for the current text, query and options.
    pub fn refresh_search(&mut self) {
        self.sync_text_mirror();
        self.search.refresh(&self.document);
    }

    /// Select the byte range `range` in the document and queue the widget cursor
    /// to follow it (and scroll it into view) on the next editor render.
    ///
    /// Returns `false` when the range is invalid (out of bounds or splitting a
    /// UTF-8 character or CRLF pair).
    pub fn select_range(&mut self, range: Range<usize>) -> bool {
        self.sync_text_mirror();
        if self
            .document
            .set_selection(Selection::new(range.start, range.end))
            .is_err()
        {
            return false;
        }
        self.search.current = None;
        self.pending_cursor = Some(self.document.selection());
        self.pending_reveal = Some(range.start);
        true
    }

    /// Select the next literal match (wrapping at the end) and scroll to it.
    pub fn search_next(&mut self) -> Option<SearchMatch> {
        self.refresh_search();
        let from = match &self.search.current {
            Some(current) => current.end,
            None => self.document.selection().head,
        };
        let found = self.search.session.next(from)?;
        self.select_match(found);
        Some(found)
    }

    /// Select the previous literal match (wrapping at the start) and scroll to it.
    pub fn search_previous(&mut self) -> Option<SearchMatch> {
        self.refresh_search();
        let from = match &self.search.current {
            Some(current) => current.start,
            None => self.document.selection().head,
        };
        let found = self.search.session.previous(from)?;
        self.select_match(found);
        Some(found)
    }

    fn select_match(&mut self, found: SearchMatch) {
        self.search.current = Some(found.range());
        let _ = self
            .document
            .set_selection(Selection::new(found.start, found.end));
        self.pending_cursor = Some(self.document.selection());
        self.pending_reveal = Some(found.start);
    }

    /// Replace the current (or next) match with the replacement text. Returns the
    /// replaced range in the pre-edit text, if a match was replaced, and advances
    /// the selection to the following match.
    pub fn replace_search_match(&mut self) -> Option<Range<usize>> {
        self.refresh_search();
        if self.search.query.is_empty() {
            return None;
        }
        let replacement = self.search.replacement.clone();
        let from = match &self.search.current {
            Some(current) => current.start,
            None => self.document.selection().head,
        };
        let found = self.search.session.next(from)?;
        if let Err(error) = self.document.replace(found.range(), &replacement) {
            self.search.status = Some(format!("Replace failed: {error}"));
            return None;
        }
        self.text = self.document.text().to_owned();
        self.search.current = None;
        self.search.refresh(&self.document);
        let next_from = found.start + replacement.len();
        if let Some(next) = self.search.session.next(next_from) {
            self.select_match(next);
        } else {
            self.pending_cursor = Some(self.document.selection());
            self.pending_reveal = Some(next_from.min(self.document.len()));
        }
        self.search.status = Some("Replaced 1 match".to_owned());
        Some(found.range())
    }

    /// Replace every literal match as one undoable edit and return the number of
    /// matches replaced.
    pub fn replace_all_search(&mut self) -> usize {
        self.refresh_search();
        let query = self.search.query.clone();
        let replacement = self.search.replacement.clone();
        let options = self.search.options();
        let count = match self.document.replace_all(&query, options, &replacement) {
            Ok(count) => count,
            Err(error) => {
                self.search.status = Some(format!("Replace all failed: {error}"));
                return 0;
            }
        };
        self.text = self.document.text().to_owned();
        self.search.current = None;
        self.search.refresh(&self.document);
        self.pending_cursor = Some(self.document.selection());
        self.pending_reveal = Some(self.document.selection().head);
        self.search.status = Some(format!("Replaced {count} match(es)"));
        count
    }
}

// ---------------------------------------------------------------------------
// Diff panel
// ---------------------------------------------------------------------------

/// Visual class of a unified-diff line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    /// `diff --git`, `---`, `+++`, `index` headers.
    Header,
    /// `@@ ... @@` hunk header.
    Hunk,
    /// Added line (`+`).
    Added,
    /// Removed line (`-`).
    Removed,
    /// Context line (leading space).
    Context,
    /// Anything else (`\ No newline`, binary notices, ...).
    Meta,
}

/// Classify one line of a unified diff for colouring.
pub fn classify_diff_line(line: &str) -> DiffLineKind {
    if line.starts_with("diff --git") || line.starts_with("diff --") {
        DiffLineKind::Header
    } else if line.starts_with("@@") {
        DiffLineKind::Hunk
    } else if line.starts_with("+++") || line.starts_with("---") {
        DiffLineKind::Header
    } else if line.starts_with('+') {
        DiffLineKind::Added
    } else if line.starts_with('-') {
        DiffLineKind::Removed
    } else if line.starts_with(' ') {
        DiffLineKind::Context
    } else {
        DiffLineKind::Meta
    }
}

pub use crate::diff_review::DiffState;

// ---------------------------------------------------------------------------
// Terminal panel
// ---------------------------------------------------------------------------

/// Which terminal experience the Terminal tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalMode {
    /// Real interactive PTY shell rendered cell-by-cell (`realwor-terminal`).
    #[default]
    Interactive,
    /// One-shot command executed through `realwor-tools`' shell tool on a
    /// worker thread (kept as a secondary mode).
    OneShot,
}

/// Terminal tab state. The interactive PTY session itself lives in
/// `AppState::terminal_runtime`; this struct holds the selected mode and the
/// one-shot runner fields (command, cwd, timeout, last output).
#[derive(Clone, Debug)]
pub struct TerminalState {
    /// Interactive PTY or one-shot runner.
    pub mode: TerminalMode,
    /// Command line typed by the user (interpreted by the platform shell).
    pub command: String,
    /// Working directory relative to the workspace root.
    pub cwd: String,
    /// Seconds before the shell tool times out the command.
    pub timeout_secs: u64,
    /// Captured output of the last finished command.
    pub output: Option<String>,
    /// Whether the last result was an error.
    pub is_error: bool,
    /// Whether a command is currently running.
    pub running: bool,
    /// The command line that produced `output`.
    pub last_command: Option<String>,
    /// Sequence number of the in-flight / last command.
    pub seq: u64,
}

impl Default for TerminalState {
    fn default() -> Self {
        Self {
            mode: TerminalMode::Interactive,
            command: String::new(),
            cwd: ".".to_owned(),
            timeout_secs: 30,
            output: None,
            is_error: false,
            running: false,
            last_command: None,
            seq: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Browser panel
// ---------------------------------------------------------------------------

/// Built-in sample page rendered by the realwor-web engine when the Browser
/// tab first opens (no network needed).
pub const SAMPLE_HTML: &str = r#"<html>
  <body>
    <div class="hero">
      <div class="title">Realwor Web Engine</div>
      <div class="subtitle">HTML tokenizer, DOM, JavaScript, CSS cascade, layout and software rasterizer - all written in pure Rust and shown inside the native desktop shell.</div>
    </div>
    <div class="card">
      <div class="row blue">HTML tokenizer + DOM tree</div>
      <div class="row green">CSS cascade + box-model layout</div>
      <div class="row amber">JavaScript interpreter (DOM updated below)</div>
      <div class="row slate" id="script-status">JavaScript has not run yet</div>
      <div class="note">This frame was rasterized by realwor-web at a 960 px viewport and uploaded as a texture. The placeholder bitmap font is not a real font stack yet.</div>
    </div>
    <div class="footer">No webview, no Chromium, no Servo, no Electron, no Tauri.</div>
    <script>
      let status = document.getElementById("script-status");
      status.textContent = "DOM updated by the Realwor JavaScript interpreter";
      status.setAttribute("data-state", "ready");
    </script>
  </body>
</html>
"#;

/// CSS embedded in the sample page. `PageLoader` also collects `<style>` and
/// `<link rel="stylesheet">` from any page rendered in the tab.
const SAMPLE_CSS: &str = r#"
html, body { margin: 0; }
body { background-color: #eef2f7; padding: 24px; color: #0f172a; }
.hero { background-color: #111827; padding: 20px; border: 2px solid #5b8cff; }
.title { font-size: 24px; color: #ffffff; margin-bottom: 8px; }
.subtitle { font-size: 10px; color: #a9b6d3; }
.card { background-color: #ffffff; padding: 14px; border: 1px solid #cbd5e1; margin-top: 16px; }
.row { padding: 8px; margin-top: 8px; color: #ffffff; font-size: 11px; }
.blue { background-color: #2563eb; }
.green { background-color: #15803d; }
.amber { background-color: #b45309; }
.slate { background-color: #475569; }
.note { font-size: 9px; color: #475569; margin-top: 12px; }
.footer { font-size: 9px; color: #64748b; margin-top: 12px; }
"#;

/// A rendered browser frame plus engine metadata.
#[derive(Clone)]
pub struct BrowserSnapshot {
    /// Page title (or the source label when there is none).
    pub title: String,
    /// Where the frame came from ("inline HTML" or the fetched URL).
    pub source: String,
    /// Rasterized RGBA frame.
    pub frame: realwor_web::Frame,
    /// Number of display-list items painted.
    pub display_items: usize,
    /// Whether the page was taller than [`BROWSER_MAX_SNAPSHOT_HEIGHT`] and
    /// cropped.
    pub cropped: bool,
    /// Console output lines captured from the JS interpreter.
    pub js_output: Vec<String>,
    /// Script execution error, if any (the page is still rendered).
    pub js_error: Option<String>,
    /// Number of external resources fetched by the page loader.
    pub resources_loaded: usize,
    /// CSS rules gathered from `<style>` / linked stylesheets.
    pub css_bytes: usize,
}

/// One entry of the Browser tab's session history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserHistoryEntry {
    /// Final document URL after redirects, for pages loaded over HTTP(S).
    pub url: Option<String>,
    /// Base URL of the document, when it had one.
    pub base_url: Option<String>,
    /// Page title at the time the entry was rendered.
    pub title: String,
    /// Inline HTML for entries rendered from the sample page or HTML editor.
    pub html: Option<String>,
    /// Human-readable source label (the requested URL, "HTML editor input", ...).
    pub source: String,
}

/// A link on the current page with its resolved absolute target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserLink {
    /// DOM node id of the `<a>` element.
    pub node: usize,
    /// Visible link text, whitespace-collapsed.
    pub text: String,
    /// Raw `href` attribute.
    pub href: String,
    /// Resolved absolute HTTP(S) URL, when the link is navigable.
    pub url: Option<String>,
    /// Why the reference cannot be navigated to, if it cannot.
    pub error: Option<String>,
}

impl BrowserLink {
    /// Whether the link resolved to an HTTP(S) target the host may load.
    pub fn is_navigable(&self) -> bool {
        self.url.is_some()
    }
}

/// A form control on the current page and its current value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserControl {
    /// DOM node id.
    pub node: usize,
    /// `control_type`: input type, `button` type, `select-one`/`select-multiple`
    /// or `textarea`.
    pub kind: String,
    /// `name` attribute (empty when unnamed).
    pub name: String,
    /// Short label used in the controls panel.
    pub label: String,
    /// Current value from `Document::control_value`.
    pub value: String,
    /// Checkedness for checkbox/radio inputs, `None` for other controls.
    pub checked: Option<bool>,
    /// Whether the control carries the `disabled` attribute.
    pub disabled: bool,
    /// Option values for `<select>` controls (empty for other controls).
    pub options: Vec<String>,
}

/// A link's layout box in snapshot coordinates (CSS pixels) for canvas
/// hit-testing. Coordinates are relative to the top-left of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrowserHitTarget {
    /// DOM node id of the `<a>` element.
    pub node: usize,
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Box width.
    pub width: f32,
    /// Box height.
    pub height: f32,
}

impl BrowserHitTarget {
    /// Whether a point in snapshot coordinates falls inside this box.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && x >= self.x
            && x < self.x + self.width
            && y >= self.y
            && y < self.y + self.height
    }
}

/// How a successful browser load updates the history list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserNavigationKind {
    /// A new document: drop forward entries and push a new history entry.
    New,
    /// Back/Forward traversal to an existing history entry.
    Traverse,
    /// Reload the current entry in place.
    Reload,
}

/// A background browser load that has not finished yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingBrowserNavigation {
    /// How the finished load should update history.
    pub kind: BrowserNavigationKind,
    /// URL the navigation was asked for (resolved target for links).
    pub requested_url: String,
    /// History index to select after a successful [`BrowserNavigationKind::Traverse`].
    pub target_index: Option<usize>,
    /// True when page script/event code initiated the navigation.
    pub automatic: bool,
}

/// Browser tab state: address bar / HTML inputs, navigation history, the live
/// DOM/JS runtime and the last engine snapshot.
pub struct BrowserState {
    /// URL typed by the user in the address bar.
    pub url_input: String,
    /// HTML source typed by the user.
    pub html_input: String,
    /// Last rendered frame and engine metadata.
    pub snapshot: Option<BrowserSnapshot>,
    /// Status line under the controls.
    pub status: Option<String>,
    /// Whether the status line reports an error.
    pub is_error: bool,
    /// Whether a page load is in flight on a worker thread.
    pub fetching: bool,
    /// URL currently being fetched.
    pub fetching_url: Option<String>,
    /// Sequence number of the in-flight fetch.
    pub fetch_seq: u64,
    /// Monotonic revision of `snapshot` (used to refresh the texture).
    pub snapshot_rev: u64,
    /// Cached egui texture for the snapshot (created lazily by the panel).
    pub texture: Option<egui::TextureHandle>,
    /// Revision the cached texture was built from.
    pub texture_rev: u64,
    /// Final URL of the current document after redirects; `None` for inline HTML.
    pub current_url: Option<String>,
    /// URL requested for the current document (before redirects).
    pub requested_url: Option<String>,
    /// Base URL of the current document (the final URL after redirects), used
    /// to resolve relative links and `location` assignments.
    pub base_url: Option<Url>,
    /// Session history, oldest first.
    pub history: Vec<BrowserHistoryEntry>,
    /// Index of the current page in [`Self::history`].
    pub history_index: usize,
    /// Live DOM + JavaScript runtime for the current document. Kept on the UI
    /// thread so scripts, link clicks and form events operate on the same DOM.
    pub runtime: Option<BrowserRuntime>,
    /// Cookie jar shared by page loads, their subresources and script `fetch`.
    pub cookies: Arc<Mutex<CookieJar>>,
    /// CSS collected for the current page (reused to re-layout after events).
    pub css: String,
    /// Links on the current page with resolved targets.
    pub links: Vec<BrowserLink>,
    /// Form controls on the current page with their current values.
    pub controls: Vec<BrowserControl>,
    /// Successful form name/value pairs (`Document::form_entries`).
    pub form_entries: Vec<(String, String)>,
    /// Link layout boxes used for canvas hit-testing.
    pub hit_targets: Vec<BrowserHitTarget>,
    /// The background load in flight, if any.
    pub pending_nav: Option<PendingBrowserNavigation>,
    /// URLs of the automatic navigation chain currently in progress.
    pub auto_nav_chain: Vec<String>,
    /// Number of automatic navigations started in the current chain.
    pub auto_nav_count: usize,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            url_input: "http://example.com/".to_owned(),
            html_input: SAMPLE_HTML.to_owned(),
            snapshot: None,
            status: None,
            is_error: false,
            fetching: false,
            fetching_url: None,
            fetch_seq: 0,
            snapshot_rev: 0,
            texture: None,
            texture_rev: 0,
            current_url: None,
            requested_url: None,
            base_url: None,
            history: Vec::new(),
            history_index: 0,
            runtime: None,
            cookies: Arc::new(Mutex::new(CookieJar::new())),
            css: String::new(),
            links: Vec::new(),
            controls: Vec::new(),
            form_entries: Vec::new(),
            hit_targets: Vec::new(),
            pending_nav: None,
            auto_nav_chain: Vec::new(),
            auto_nav_count: 0,
        }
    }
}

impl BrowserState {
    /// A [`PageLoader`] configured with this tab's shared cookie jar.
    pub fn loader(&self) -> PageLoader {
        let mut loader = PageLoader::default();
        loader.cookies = self.cookies.clone();
        loader
    }

    /// Whether there is an earlier page in the session history.
    pub fn can_back(&self) -> bool {
        !self.history.is_empty() && self.history_index > 0
    }

    /// Whether there is a later page in the session history.
    pub fn can_forward(&self) -> bool {
        !self.history.is_empty() && self.history_index + 1 < self.history.len()
    }

    /// Clear the automatic-navigation chain (called on user navigation and
    /// whenever a loaded page no longer queues a navigation request).
    pub fn clear_auto_navigation(&mut self) {
        self.auto_nav_chain.clear();
        self.auto_nav_count = 0;
    }

    /// Push a history entry after dropping forward entries.
    pub fn push_history(&mut self, entry: BrowserHistoryEntry) {
        if self.history.is_empty() {
            self.history_index = 0;
        } else if self.history_index + 1 < self.history.len() {
            self.history.truncate(self.history_index + 1);
        }
        self.history.push(entry);
        self.history_index = self.history.len().saturating_sub(1);
    }

    /// Build a history entry for the document currently displayed.
    pub fn history_entry(&self, html: Option<String>, source: String) -> BrowserHistoryEntry {
        BrowserHistoryEntry {
            url: self.current_url.clone(),
            base_url: self.base_url.as_ref().map(Url::as_string),
            title: self
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.title.clone())
                .unwrap_or_else(|| source.clone()),
            html,
            source,
        }
    }

    /// Render the built-in sample page (no network) with the sample CSS
    /// applied in addition to anything the loader collects. The page becomes a
    /// new history entry (it is the Home page).
    pub fn render_sample(&mut self) -> Result<(), String> {
        // `PageLoader` collects <style>/<link>; the sample keeps its CSS in a
        // constant so it stays readable, so parse and append it via a tiny
        // wrapper style element around the sample HTML.
        let html = format!(
            "<html><head><style>{SAMPLE_CSS}</style></head>{}</html>",
            SAMPLE_HTML
                .trim_start()
                .strip_prefix("<html>")
                .unwrap_or(SAMPLE_HTML)
                .trim_end()
                .strip_suffix("</html>")
                .unwrap_or(SAMPLE_HTML)
        );
        self.render_html(&html, None, "built-in sample page")
    }

    /// Load inline HTML through `PageLoader` (collects `<style>` and linked
    /// stylesheets/scripts; external resources are fetched over HTTP or
    /// HTTPS/TLS), render it and push it as a new history entry.
    pub fn render_html(
        &mut self,
        html: &str,
        base_url: Option<&Url>,
        source: &str,
    ) -> Result<(), String> {
        self.render_inline(html, base_url, source)?;
        let entry = self.history_entry(Some(html.to_owned()), source.to_owned());
        self.push_history(entry);
        self.clear_auto_navigation();
        Ok(())
    }

    /// Load and render inline HTML without touching the history list. Used by
    /// [`Self::render_html`] and by history navigation to an inline entry.
    pub fn render_inline(
        &mut self,
        html: &str,
        base_url: Option<&Url>,
        source: &str,
    ) -> Result<(), String> {
        let loader = self.loader();
        match loader.load_html(html, base_url) {
            Ok(page) => {
                self.render_loaded_inner(page, source, false);
                Ok(())
            }
            Err(error) => {
                let message = format!("Page load failed: {error}");
                self.status = Some(message.clone());
                self.is_error = true;
                Err(message)
            }
        }
    }

    /// Render an already loaded page on this thread. Leaves any navigation
    /// requests queued by the page's scripts in the live runtime for the host
    /// to drain with [`Self::take_navigation_requests`].
    pub fn render_loaded(&mut self, page: LoadedPage, source: &str) {
        let from_url = page.base_url.is_some();
        self.render_loaded_inner(page, source, from_url);
    }

    /// Shared implementation for URL documents (`from_url == true`) and
    /// inline HTML (`from_url == false`).
    fn render_loaded_inner(&mut self, page: LoadedPage, source: &str, from_url: bool) {
        let resources_loaded = page.resources_loaded;
        let css = page.css;
        let base_url = page.base_url.clone();
        let mut runtime = BrowserRuntime::with_client(page.document, self.loader().client());
        runtime.set_base_url(base_url.clone());
        let js_error = match runtime.run_scripts() {
            Ok(_) => None,
            Err(error) => Some(error.to_string()),
        };
        let document = runtime.document.borrow().clone();
        let js_output = runtime.output();
        self.runtime = Some(runtime);
        self.css = css;
        self.base_url = base_url;
        self.current_url = if from_url {
            self.base_url.as_ref().map(Url::as_string)
        } else {
            None
        };
        self.requested_url = self.current_url.clone();
        let css = self.css.clone();
        self.store_rendered_document(
            &document,
            &css,
            source,
            resources_loaded,
            js_error,
            js_output,
        );
    }

    /// Re-layout and rasterize the live DOM without re-running scripts or
    /// reloading anything. Used after host-dispatched events changed the DOM.
    pub fn rerender_current(&mut self) {
        let (document, js_output) = {
            let Some(runtime) = self.runtime.as_ref() else {
                return;
            };
            (runtime.document.borrow().clone(), runtime.output())
        };
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let source = snapshot.source.clone();
        let resources_loaded = snapshot.resources_loaded;
        let js_error = snapshot.js_error.clone();
        let css = self.css.clone();
        self.store_rendered_document(
            &document,
            &css,
            &source,
            resources_loaded,
            js_error,
            js_output,
        );
    }

    /// Compute layout, links/forms, the display list and the software frame
    /// for `document`, then publish it as the current snapshot.
    #[allow(clippy::too_many_arguments)]
    fn store_rendered_document(
        &mut self,
        document: &Document,
        css: &str,
        source: &str,
        resources_loaded: usize,
        js_error: Option<String>,
        js_output: Vec<String>,
    ) {
        let styles = StyleResolver::from_css(css).compute(document);
        let layout = LayoutEngine::layout(document, &styles, BROWSER_VIEWPORT_WIDTH);
        self.links = collect_browser_links(document);
        self.controls = collect_browser_controls(document);
        self.form_entries = document.all_form_entries();
        self.hit_targets = collect_browser_hit_targets(document, &layout);
        let mut display = DisplayList::build(&layout);
        let content_height = display.height;
        let cropped = content_height > BROWSER_MAX_SNAPSHOT_HEIGHT;
        if cropped {
            display.height = BROWSER_MAX_SNAPSHOT_HEIGHT;
        }
        let display_items = display.items.len();
        let frame = SoftwareRenderer::render(&display);
        let title = document
            .find_first("title")
            .map(|id| document.text_content(id).trim().to_owned())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| source.to_owned());
        let mut status = format!(
            "Rendered {}x{} frame ({content_height}px content, {display_items} display items, {resources_loaded} external resource(s), JavaScript: {}).",
            frame.width,
            frame.height,
            if js_error.is_some() { "error" } else { "ran / none" }
        );
        if cropped {
            status.push_str(&format!(
                " Snapshot cropped to {BROWSER_MAX_SNAPSHOT_HEIGHT}px."
            ));
        }
        if let Some(error) = &js_error {
            status.push_str(&format!(" JS error: {error}"));
        }
        self.snapshot = Some(BrowserSnapshot {
            title,
            source: source.to_owned(),
            frame,
            display_items,
            cropped,
            js_output,
            js_error,
            resources_loaded,
            css_bytes: css.len(),
        });
        self.snapshot_rev = self.snapshot_rev.wrapping_add(1);
        self.status = Some(status);
        self.is_error = false;
        // Force the panel to re-upload the texture for the new snapshot.
        self.texture = None;
    }

    /// Remove and return every navigation request queued by page scripts or
    /// host-dispatched events since the last drain.
    pub fn take_navigation_requests(&mut self) -> Vec<NavigationRequest> {
        let mut requests = Vec::new();
        if let Some(runtime) = self.runtime.as_mut() {
            while let Some(request) = runtime.take_navigation_request() {
                requests.push(request);
            }
        }
        requests
    }

    /// Hit-test a point in snapshot coordinates (CSS pixels) against the
    /// link layout boxes, returning the link's DOM node id.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        self.hit_targets
            .iter()
            .filter(|target| target.contains(x, y))
            .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
            .map(|target| target.node)
    }

    /// Store a failed HTTP fetch. The previous snapshot, history position,
    /// links and form controls are left untouched.
    pub fn set_fetch_error(&mut self, message: String) {
        self.fetching = false;
        self.fetching_url = None;
        self.status = Some(message.clone());
        self.is_error = true;
    }
}

/// Collapse runs of ASCII/Unicode whitespace into single spaces.
fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Collect `<a href>` links with resolved targets and visible text.
fn collect_browser_links(document: &Document) -> Vec<BrowserLink> {
    document
        .links()
        .into_iter()
        .map(|link| BrowserLink {
            node: link.node,
            text: collapse_whitespace(&document.text_content(link.node)),
            href: link.href.clone(),
            url: link.resolved.clone().ok(),
            error: link.resolved.err().map(|error| error.to_string()),
        })
        .collect()
}

/// Collect form controls with their current values.
fn collect_browser_controls(document: &Document) -> Vec<BrowserControl> {
    document
        .form_controls(document.root())
        .into_iter()
        .map(|node| {
            let kind = document.control_type(node).unwrap_or_default();
            let name = document.attribute(node, "name").unwrap_or("").to_string();
            let value = document.control_value(node).unwrap_or_default();
            let checked = document.input_checked(node);
            let disabled = document.has_attribute(node, "disabled");
            let label = match document.element_name(node) {
                Some("button") => {
                    let text = collapse_whitespace(&document.text_content(node));
                    if !text.is_empty() {
                        text
                    } else if !value.is_empty() {
                        value.clone()
                    } else {
                        "button".to_owned()
                    }
                }
                Some("input")
                    if matches!(kind.as_str(), "submit" | "reset" | "button" | "image") =>
                {
                    if !value.is_empty() {
                        value.clone()
                    } else if !name.is_empty() {
                        name.clone()
                    } else {
                        kind.clone()
                    }
                }
                _ => {
                    let placeholder = document.attribute(node, "placeholder").unwrap_or("");
                    if !placeholder.is_empty() {
                        placeholder.to_owned()
                    } else if !name.is_empty() {
                        name.clone()
                    } else {
                        kind.clone()
                    }
                }
            };
            let options = if document.element_name(node) == Some("select") {
                document
                    .option_nodes(node)
                    .into_iter()
                    .map(|option| document.option_value(option))
                    .collect()
            } else {
                Vec::new()
            };
            BrowserControl {
                node,
                kind,
                name,
                label,
                value,
                checked,
                disabled,
                options,
            }
        })
        .collect()
}

/// Link layout boxes used for click hit-testing on the snapshot image.
///
/// The engine does not materialize boxes for inline elements (an `<a>`'s text
/// is laid out as text boxes with the anchor's computed style), so every box
/// whose DOM node is an anchor, or a descendant of an anchor, contributes to
/// that anchor's clickable rectangle. The rectangles are the union of those
/// boxes in document order.
fn collect_browser_hit_targets(
    document: &Document,
    layout: &LayoutResult,
) -> Vec<BrowserHitTarget> {
    fn walk(document: &Document, layout_box: &LayoutBox, rects: &mut Vec<(usize, Rect)>) {
        if let Some(node) = layout_box.node {
            let anchor = if document.element_name(node) == Some("a")
                && document.has_attribute(node, "href")
            {
                Some(node)
            } else {
                document
                    .nearest_ancestor(node, "a")
                    .filter(|anchor| document.has_attribute(*anchor, "href"))
            };
            if let Some(anchor) = anchor {
                rects.push((anchor, layout_box.rect));
            }
        }
        for child in &layout_box.children {
            walk(document, child, rects);
        }
    }

    let mut rects = Vec::new();
    walk(document, &layout.root, &mut rects);
    document
        .link_elements()
        .into_iter()
        .filter_map(|node| {
            let mut bounds: Option<Rect> = None;
            for (anchor, rect) in &rects {
                if *anchor != node {
                    continue;
                }
                bounds = Some(match bounds {
                    Some(current) => union_rect(current, *rect),
                    None => *rect,
                });
            }
            let rect = bounds?;
            (rect.width > 0.0 && rect.height > 0.0).then_some(BrowserHitTarget {
                node,
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            })
        })
        .collect()
}

/// Smallest rectangle covering both inputs.
fn union_rect(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    Rect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_list_dir_handles_dirs_links_and_pseudo_lines() {
        let (entries, truncated) = parse_list_dir(
            "(empty directory)\nsrc/\nREADME.md\nlink@\n[truncated: list_dir limit reached]",
        );
        assert!(truncated);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, "src");
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "README.md");
        assert!(!entries[1].is_dir);
        assert!(entries[2].is_link);
        assert_eq!(entries[2].name, "link");
    }

    #[test]
    fn safe_relative_path_rejects_escapes() {
        assert!(safe_relative_path("src/main.rs").is_ok());
        assert!(safe_relative_path("./a/./b").is_ok());
        assert!(safe_relative_path("../secret").is_err());
        assert!(safe_relative_path("C:/Windows/win.ini").is_err());
        assert!(safe_relative_path("").is_err());
        assert!(safe_relative_path("/etc/passwd").is_err());
    }

    #[test]
    fn diff_line_classification() {
        assert_eq!(
            classify_diff_line("diff --git a/x b/x"),
            DiffLineKind::Header
        );
        assert_eq!(classify_diff_line("@@ -1,2 +1,3 @@"), DiffLineKind::Hunk);
        assert_eq!(classify_diff_line("+added"), DiffLineKind::Added);
        assert_eq!(classify_diff_line("-removed"), DiffLineKind::Removed);
        assert_eq!(classify_diff_line(" context"), DiffLineKind::Context);
        assert_eq!(
            classify_diff_line("\\ No newline at end of file"),
            DiffLineKind::Meta
        );
    }
}
