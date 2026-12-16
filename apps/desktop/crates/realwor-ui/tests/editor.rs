//! Headless integration tests for the `realwor-editor` core wired into the
//! desktop shell's editor model (`EditorBuffer` over `EditorDocument`).
//!
//! No window or GPU is involved: these drive `AppState` and the document/search
//! APIs directly (the rendered egui view is covered by `tests/editor_view.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use realwor_editor::{highlight, Language, LineEnding, Selection, TokenKind};
use realwor_ui::state::{AppState, TabKind, UiAction};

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
            "realwor-ui-editor-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test workspace");
        Self { path }
    }

    fn write(&self, relative: &str, content: &str) {
        let full = self.path.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(full, content).expect("write test file");
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path.join(relative)).expect("read test file")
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

// ---------------------------------------------------------------------------
// Document-backed editing, undo/redo, auto-indent
// ---------------------------------------------------------------------------

#[test]
fn editor_buffer_edits_the_document_with_undo_redo_auto_indent_and_utf8() {
    let workspace = TestWorkspace::new("typing");
    workspace.write("src/main.rs", "fn main() {\n}\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("src/main.rs");

    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.language(), Language::Rust);
        assert_eq!(buffer.document.text(), "fn main() {\n}\n");
        assert_eq!(buffer.text, buffer.document.text());
        assert!(!buffer.is_dirty());
        assert!(!buffer.document.can_undo());
        assert_eq!(buffer.path, "src/main.rs");
        // The opened file defines the workspace-relative path on the document too.
        assert_eq!(buffer.document.path(), Some(Path::new("src/main.rs")));
    }

    // Enter at the end of the opening-brace line auto-indents with four spaces
    // and is recorded as one undo step, following the document's LF line ending.
    let brace_end = "fn main() {".len();
    let cursor = state
        .editor_mut(tab)
        .unwrap()
        .newline_at(brace_end)
        .expect("newline at the brace line");
    assert_eq!(cursor, brace_end + 5);
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "fn main() {\n    \n}\n");
        assert_eq!(buffer.text, buffer.document.text());
        assert!(buffer.is_dirty());
        assert_eq!(buffer.document.undo_len(), 1);
        assert_eq!(buffer.document.line_ending(), LineEnding::Lf);
    }

    // Typing multibyte UTF-8 goes through the document's byte-offset API.
    state
        .editor_mut(tab)
        .unwrap()
        .insert_text(cursor, "let 名 = 1;")
        .expect("insert utf-8");
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "fn main() {\n    let 名 = 1;\n}\n");
        assert_eq!(buffer.text, buffer.document.text());
        assert_eq!(buffer.document.undo_len(), 2);
        let head = buffer.document.selection().head;
        assert_eq!(buffer.document.line_col(head).unwrap().line, 1);
        assert_eq!(buffer.document.line_col(head).unwrap().column, 14);
    }

    // Undo the typing, then the auto-indented newline: back to the clean load state.
    assert!(state.editor_mut(tab).unwrap().undo());
    assert_eq!(
        state.editor(tab).unwrap().document.text(),
        "fn main() {\n    \n}\n"
    );
    assert!(state.editor_mut(tab).unwrap().undo());
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "fn main() {\n}\n");
        assert_eq!(buffer.text, "fn main() {\n}\n");
        assert!(!buffer.is_dirty());
        assert!(!buffer.document.can_undo());
        assert!(!state.editor_mut(tab).unwrap().undo());
    }

    // Redo both steps and check the selection was restored to the edit position.
    assert!(state.editor_mut(tab).unwrap().redo());
    assert_eq!(
        state.editor(tab).unwrap().document.text(),
        "fn main() {\n    \n}\n"
    );
    assert!(state.editor_mut(tab).unwrap().redo());
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "fn main() {\n    let 名 = 1;\n}\n");
        assert_eq!(
            buffer.document.selection().head,
            cursor + "let 名 = 1;".len()
        );
    }
    assert!(!state.editor_mut(tab).unwrap().redo());
}

#[test]
fn legacy_text_mirror_assignments_are_folded_into_the_document_not_lost() {
    let workspace = TestWorkspace::new("mirror");
    workspace.write("notes.txt", "one\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");

    // Existing callers/tests assign to `EditorBuffer::text` directly.
    state.editor_mut(tab).unwrap().text = "two\n".to_owned();
    assert!(state.editor(tab).unwrap().is_dirty());

    // Undo first folds the mirror into the document as one edit, then undoes it.
    assert!(state.editor_mut(tab).unwrap().undo());
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "one\n");
        assert_eq!(buffer.text, "one\n");
        assert!(!buffer.is_dirty());
    }

    // Save folds a direct assignment into the document and writes through write_file.
    state.editor_mut(tab).unwrap().text = "three\n".to_owned();
    state.save_editor(tab).expect("save should succeed");
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(workspace.read("notes.txt"), "three\n");
        assert_eq!(buffer.document.text(), "three\n");
        assert_eq!(buffer.text, "three\n");
        assert!(!buffer.is_dirty());
        assert!(buffer.status.as_deref().unwrap_or("").contains("Saved"));
    }

    // History survives a save: undo returns to the previously loaded text and
    // marks the buffer dirty because it now differs from what was saved.
    assert!(state.editor_mut(tab).unwrap().undo());
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "one\n");
        assert!(buffer.is_dirty());
    }
    assert!(state.editor_mut(tab).unwrap().redo());
    assert!(!state.editor(tab).unwrap().is_dirty());
}

#[test]
fn crlf_files_keep_their_line_endings_on_auto_indent_and_save() {
    let workspace = TestWorkspace::new("crlf");
    workspace.write("crlf.txt", "a\r\nb\r\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("crlf.txt");
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.line_ending(), LineEnding::CrLf);
        assert_eq!(buffer.document.text(), "a\r\nb\r\n");
    }
    // Enter at offset 1 (after 'a', before the CRLF) inserts the document's CRLF.
    state.editor_mut(tab).unwrap().newline_at(1).unwrap();
    assert_eq!(state.editor(tab).unwrap().document.text(), "a\r\n\r\nb\r\n");
    state.save_editor(tab).expect("save crlf file");
    assert_eq!(workspace.read("crlf.txt"), "a\r\n\r\nb\r\n");
    assert!(!state.editor(tab).unwrap().is_dirty());
}

// ---------------------------------------------------------------------------
// Literal search / replace
// ---------------------------------------------------------------------------

#[test]
fn editor_search_is_literal_with_case_and_whole_word_options_and_replace_all_undo() {
    let workspace = TestWorkspace::new("search");
    workspace.write("notes.txt", "Foo foo foo food\nfoo\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");

    {
        let buffer = state.editor_mut(tab).unwrap();
        buffer.search.open = true;
        buffer.search.query = "foo".to_owned();
        buffer.search.case_sensitive = false;
        buffer.search.whole_word = false;
        buffer.refresh_search();
        // "Foo", three "foo" prefixes (including inside "food") and the last "foo".
        assert_eq!(buffer.search.match_count(), 5);
        assert_eq!(buffer.text, "Foo foo foo food\nfoo\n");

        // Next wraps from the caret and selects the match in the document.
        let first = buffer.search_next().expect("first match");
        assert_eq!(first.range(), 0..3);
        assert_eq!(buffer.search.current, Some(0..3));
        assert_eq!(buffer.search.current_index(), Some(0));
        assert_eq!(buffer.document.selection(), Selection::new(0, 3));
        assert_eq!(buffer.text, "Foo foo foo food\nfoo\n");

        let second = buffer.search_next().expect("second match");
        assert_eq!(second.range(), 4..7);
        assert_eq!(buffer.document.selection(), Selection::new(4, 7));

        let previous = buffer.search_previous().expect("previous match");
        assert_eq!(previous.range(), 0..3);

        // Whole-word matching excludes "food".
        buffer.search.whole_word = true;
        buffer.refresh_search();
        assert_eq!(buffer.search.match_count(), 4);
        assert_eq!(
            buffer.search.current,
            Some(0..3),
            "Foo is still a whole-word match"
        );
    }
    {
        let buffer = state.editor_mut(tab).unwrap();
        // 0..3 ("Foo") is a whole-word match even with whole-word on; the cache
        // keeps it current, and the count is four ("Foo", two "foo", last "foo").
        assert_eq!(buffer.search.current, Some(0..3));
        assert_eq!(buffer.search.match_count(), 4);

        // Case-sensitive matching drops "Foo" and keeps "foo" inside "food".
        buffer.search.case_sensitive = true;
        buffer.search.whole_word = false;
        buffer.refresh_search();
        assert_eq!(buffer.search.match_count(), 4);
        assert_eq!(buffer.search.current, None, "0..3 (Foo) is not a match now");

        // Patterns are literal, never regex: "f.o" matches nothing.
        buffer.search.query = "f.o".to_owned();
        buffer.refresh_search();
        assert_eq!(buffer.search.match_count(), 0);
        assert!(buffer.search_next().is_none());

        // Restore a literal query and verify single replace advances to the next match.
        buffer.search.query = "foo".to_owned();
        buffer.search.replacement = "bar".to_owned();
        buffer.refresh_search();
        let first = buffer.search_next().expect("first foo");
        assert_eq!(first.range(), 4..7);
        let replaced = buffer.replace_search_match().expect("replace current");
        assert_eq!(replaced, 4..7);
        assert_eq!(buffer.document.text(), "Foo bar foo food\nfoo\n");
        assert_eq!(buffer.text, buffer.document.text());
        assert!(buffer.is_dirty());
        // The following match ("foo" at 8..11) is selected after the replacement.
        assert_eq!(buffer.search.current, Some(8..11));
        assert_eq!(buffer.document.selection(), Selection::new(8, 11));

        // Replace-all replaces the remaining three matches as one undo step.
        buffer.search.replacement = "x".to_owned();
        let count = buffer.replace_all_search();
        assert_eq!(count, 3);
        assert_eq!(buffer.document.text(), "Foo bar x xd\nx\n");
        assert_eq!(buffer.search.match_count(), 0);
        assert_eq!(
            buffer.search.status.as_deref(),
            Some("Replaced 3 match(es)")
        );

        // One undo restores the whole replace-all.
        assert!(buffer.undo());
        assert_eq!(buffer.document.text(), "Foo bar foo food\nfoo\n");
        assert!(buffer.is_dirty());
        // The single replace is the next undo step.
        assert!(buffer.undo());
        assert_eq!(buffer.document.text(), "Foo foo foo food\nfoo\n");
        assert!(!buffer.is_dirty());

        // Redo re-applies both steps; replace-all is still one step.
        assert!(buffer.redo());
        assert_eq!(buffer.document.text(), "Foo bar foo food\nfoo\n");
        assert!(buffer.redo());
        assert_eq!(buffer.document.text(), "Foo bar x xd\nx\n");
    }
    // Searching again after edits recomputes rather than reusing stale offsets.
    {
        let buffer = state.editor_mut(tab).unwrap();
        buffer.search.query = "x".to_owned();
        buffer.search.replacement = String::new();
        buffer.refresh_search();
        assert_eq!(buffer.search.match_count(), 3);
        let first = buffer.search_next().expect("x match");
        assert_eq!(&buffer.document.text()[first.range()], "x");
    }
}

#[test]
fn editor_search_on_utf8_text_uses_byte_offsets_and_replaces_cleanly() {
    let workspace = TestWorkspace::new("search-utf8");
    workspace.write("notes.txt", "héllo 名 world 名\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");
    {
        let buffer = state.editor_mut(tab).unwrap();
        buffer.search.open = true;
        buffer.search.query = "名".to_owned();
        buffer.refresh_search();
        assert_eq!(buffer.search.match_count(), 2);
        let first = buffer.search_next().expect("first 名");
        assert_eq!(&buffer.document.text()[first.range()], "名");
        assert_eq!(
            buffer.document.selection(),
            Selection::new(first.start, first.end)
        );
        buffer.search.replacement = "值".to_owned();
        let count = buffer.replace_all_search();
        assert_eq!(count, 2);
        assert_eq!(buffer.document.text(), "héllo 值 world 值\n");
        assert_eq!(buffer.text, buffer.document.text());
        assert!(buffer.undo());
        assert_eq!(buffer.document.text(), "héllo 名 world 名\n");
        assert!(!buffer.is_dirty());
    }
}

#[test]
fn editor_select_range_validates_offsets_and_moves_the_document_selection() {
    let workspace = TestWorkspace::new("select");
    workspace.write("notes.txt", "héllo\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");
    {
        let buffer = state.editor_mut(tab).unwrap();
        assert!(buffer.select_range(1..3));
        assert_eq!(buffer.document.selection(), Selection::new(1, 3));
        assert!(!buffer.select_range(0..100));
        // Offset 2 is inside the two-byte 'é' and must be rejected.
        assert!(!buffer.select_range(2..3));
        assert_eq!(buffer.document.selection(), Selection::new(1, 3));
        assert!(!buffer.is_dirty(), "selection changes are not edits");
    }
}

// ---------------------------------------------------------------------------
// Syntax highlighting
// ---------------------------------------------------------------------------

#[test]
fn opened_documents_detect_languages_and_the_core_highlights_their_tokens() {
    let workspace = TestWorkspace::new("highlight");
    workspace.write("src/lib.rs", "fn main() { let s = \"hi\"; // note\n}");
    workspace.write("app.ts", "const n: number = 1; // note\n");
    workspace.write("data.json", "{\"name\": \"realwor\", \"count\": 2}");
    workspace.write("Cargo.toml", "[package]\nname = \"realwor\"\n");
    workspace.write("README.md", "# Title\n\n- item\n");
    workspace.write("notes.txt", "plain text\n");
    let mut state = AppState::new(workspace.path());

    let cases = [
        ("src/lib.rs", Language::Rust),
        ("app.ts", Language::TypeScript),
        ("data.json", Language::Json),
        ("Cargo.toml", Language::Toml),
        ("README.md", Language::Markdown),
        ("notes.txt", Language::PlainText),
    ];
    for (path, language) in cases {
        let tab = state.open_editor(path);
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.language(), language, "language for {path}");
        assert!(
            buffer.cached_highlight_spans().is_none(),
            "not rendered yet"
        );
        let spans = highlight(buffer.document.text(), buffer.document.language());
        let kinds: Vec<TokenKind> = spans.iter().map(|span| span.kind).collect();
        match path {
            "src/lib.rs" => {
                assert!(kinds.contains(&TokenKind::Keyword));
                assert!(kinds.contains(&TokenKind::String));
                assert!(kinds.contains(&TokenKind::Comment));
            }
            "app.ts" => {
                assert!(kinds.contains(&TokenKind::Keyword));
                assert!(kinds.contains(&TokenKind::Number));
                assert!(kinds.contains(&TokenKind::Comment));
            }
            "data.json" => {
                assert!(kinds.contains(&TokenKind::Property));
                assert!(kinds.contains(&TokenKind::String));
                assert!(kinds.contains(&TokenKind::Number));
            }
            "Cargo.toml" => {
                assert!(kinds.contains(&TokenKind::Property));
                assert!(kinds.contains(&TokenKind::String));
            }
            "README.md" => {
                assert!(kinds.contains(&TokenKind::Heading));
                assert!(kinds.contains(&TokenKind::ListMarker));
            }
            _ => assert!(spans.iter().all(|span| span.kind == TokenKind::Text)),
        }
        // The spans cover the text exactly once (the layout job relies on this).
        let mut cursor = 0;
        for span in &spans {
            assert_eq!(span.range.start, cursor, "contiguous spans for {path}");
            cursor = span.range.end;
        }
        assert_eq!(cursor, buffer.document.text().len());
    }
}

// ---------------------------------------------------------------------------
// Saving through WriteFileTool and dirty-state honesty
// ---------------------------------------------------------------------------

#[test]
fn save_goes_through_write_file_and_jointly_tracks_history_dirty_state_and_errors() {
    let workspace = TestWorkspace::new("save");
    workspace.write("notes.txt", "one\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");

    state
        .editor_mut(tab)
        .unwrap()
        .insert_text(0, "zero\n")
        .expect("insert");
    assert!(state.editor(tab).unwrap().is_dirty());
    assert_eq!(
        workspace.read("notes.txt"),
        "one\n",
        "not written before save"
    );

    state.save_editor(tab).expect("save should succeed");
    assert_eq!(workspace.read("notes.txt"), "zero\none\n");
    {
        let buffer = state.editor(tab).unwrap();
        assert!(!buffer.is_dirty());
        assert_eq!(buffer.document.text(), "zero\none\n");
        assert_eq!(buffer.bytes_loaded, "zero\none\n".len());
        assert!(buffer.document.can_undo(), "history survives save");
        assert!(buffer
            .status
            .as_deref()
            .unwrap_or("")
            .contains("Saved 9 bytes via write_file"));
        assert!(buffer.error.is_none());
    }
    assert!(state.status.text.contains("Saved notes.txt"));

    // Undo after save: content differs from the saved hash, so dirty; redo back
    // to the saved content makes it clean again (content-based dirty tracking).
    assert!(state.editor_mut(tab).unwrap().undo());
    assert_eq!(state.editor(tab).unwrap().document.text(), "one\n");
    assert!(state.editor(tab).unwrap().is_dirty());
    assert!(state.editor_mut(tab).unwrap().redo());
    assert_eq!(state.editor(tab).unwrap().document.text(), "zero\none\n");
    assert!(!state.editor(tab).unwrap().is_dirty());

    // A failed write must not mark the document clean or drop the edits.
    let failing = state.open_editor("blocked.txt");
    {
        let buffer = state.editor_mut(failing).unwrap();
        assert!(buffer.is_new);
        buffer.insert_text(0, "pending\n").unwrap();
    }
    // Occupy the target path with a directory so write_file fails.
    fs::create_dir_all(workspace.path().join("blocked.txt")).expect("create blocking dir");
    let error = state
        .save_editor(failing)
        .expect_err("save into a directory fails");
    assert!(!error.is_empty());
    {
        let buffer = state.editor(failing).unwrap();
        assert!(buffer.is_dirty(), "failed save keeps the unsaved edits");
        assert_eq!(buffer.document.text(), "pending\n");
        assert_eq!(buffer.text, "pending\n");
        assert!(buffer.error.is_some());
        assert_eq!(buffer.status.as_deref(), Some("Save failed"));
        assert!(buffer.is_new);
    }
    // Remove the blocker and save again: the edits were preserved.
    fs::remove_dir(workspace.path().join("blocked.txt")).expect("remove blocking dir");
    state
        .save_editor(failing)
        .expect("save succeeds after cleanup");
    assert_eq!(workspace.read("blocked.txt"), "pending\n");
    assert!(!state.editor(failing).unwrap().is_new);
    assert!(!state.editor(failing).unwrap().is_dirty());

    // New nested files and Markdown language detection still work through the tool.
    let nested = state.open_editor("docs/new.md");
    {
        let buffer = state.editor(nested).unwrap();
        assert!(buffer.is_new);
        assert_eq!(buffer.document.language(), Language::Markdown);
    }
    state
        .editor_mut(nested)
        .unwrap()
        .insert_text(0, "# New\n")
        .unwrap();
    state.save_editor(nested).expect("new file save");
    assert_eq!(workspace.read("docs/new.md"), "# New\n");
    assert!(!state.editor(nested).unwrap().is_new);
    assert!(!state.editor(nested).unwrap().is_dirty());

    // Workspace confinement is unchanged: escaping paths are read-only.
    let escaping = state.open_editor("../outside.txt");
    assert!(state.editor(escaping).unwrap().read_only);
    assert!(state.save_editor(escaping).is_err());
    let absolute = state.open_editor("C:/Windows/win.ini");
    assert!(state.editor(absolute).unwrap().read_only);
}

#[test]
fn reload_resets_document_history_and_dirty_state_but_keeps_find_inputs() {
    let workspace = TestWorkspace::new("reload");
    workspace.write("notes.txt", "first\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");
    {
        let buffer = state.editor_mut(tab).unwrap();
        buffer.search.open = true;
        buffer.search.query = "first".to_owned();
        buffer.search.replacement = "second".to_owned();
        buffer.search.case_sensitive = false;
        buffer.insert_text(0, "dirty ").unwrap();
        buffer.search_next();
    }
    assert!(state.editor(tab).unwrap().is_dirty());

    state.reload_editor(tab);
    {
        let buffer = state.editor(tab).unwrap();
        assert_eq!(buffer.document.text(), "first\n");
        assert_eq!(buffer.text, "first\n");
        assert!(!buffer.is_dirty());
        assert!(!buffer.document.can_undo());
        assert!(!buffer.document.can_redo());
        assert!(buffer.search.open);
        assert_eq!(buffer.search.query, "first");
        assert_eq!(buffer.search.replacement, "second");
        assert!(!buffer.search.case_sensitive);
        assert_eq!(
            buffer.search.current, None,
            "no stale match survives reload"
        );
    }

    // An external disk change is picked up by a reload.
    workspace.write("notes.txt", "changed on disk\n");
    state.reload_editor(tab);
    assert_eq!(
        state.editor(tab).unwrap().document.text(),
        "changed on disk\n"
    );
    assert!(!state.editor(tab).unwrap().is_dirty());
}

// ---------------------------------------------------------------------------
// Tab close prompt (no silent loss of unsaved edits)
// ---------------------------------------------------------------------------

#[test]
fn closing_a_dirty_editor_tab_prompts_and_only_discards_on_confirmation() {
    let workspace = TestWorkspace::new("close");
    workspace.write("notes.txt", "saved\n");
    let mut state = AppState::new(workspace.path());
    let tab = state.open_editor("notes.txt");
    state
        .editor_mut(tab)
        .unwrap()
        .insert_text(0, "dirty ")
        .expect("edit");

    // Requesting a close leaves the tab and its buffer in place and asks first.
    state.apply_action(UiAction::CloseTab(tab));
    assert_eq!(state.pending_editor_close, Some(tab));
    assert!(state.tabs.iter().any(|open| open.id == tab));
    assert!(state.editor(tab).is_some());
    assert!(state.editor(tab).unwrap().is_dirty());
    assert_eq!(
        workspace.read("notes.txt"),
        "saved\n",
        "nothing written or lost"
    );

    // Cancel keeps everything.
    state.apply_action(UiAction::EditorCloseCancel);
    assert_eq!(state.pending_editor_close, None);
    assert!(state.editor(tab).is_some());
    assert!(state.editor(tab).unwrap().is_dirty());

    // Discard closes the tab without writing.
    state.apply_action(UiAction::CloseTab(tab));
    assert_eq!(state.pending_editor_close, Some(tab));
    state.apply_action(UiAction::EditorCloseDiscard(tab));
    assert!(state.editor(tab).is_none());
    assert!(!state.tabs.iter().any(|open| open.id == tab));
    assert_eq!(workspace.read("notes.txt"), "saved\n");

    // Save and close writes through write_file first, then removes the tab.
    let tab = state.open_editor("notes.txt");
    state
        .editor_mut(tab)
        .unwrap()
        .insert_text(0, "save-me ")
        .unwrap();
    state.apply_action(UiAction::CloseTab(tab));
    assert_eq!(state.pending_editor_close, Some(tab));
    state.apply_action(UiAction::EditorSaveAndClose(tab));
    assert!(state.editor(tab).is_none());
    assert_eq!(workspace.read("notes.txt"), "save-me saved\n");

    // A clean editor tab closes immediately with no prompt (existing behaviour).
    let tab = state.open_editor("notes.txt");
    state.apply_action(UiAction::CloseTab(tab));
    assert_eq!(state.pending_editor_close, None);
    assert!(state.editor(tab).is_none());

    // Other tab kinds still close immediately (chat tab here).
    let chat = state
        .tabs
        .iter()
        .find(|tab| matches!(tab.kind, TabKind::Chat { .. }))
        .map(|tab| tab.id)
        .expect("chat tab");
    state.apply_action(UiAction::CloseTab(chat));
    assert!(!state.tabs.iter().any(|open| open.id == chat));
}

#[test]
fn opening_the_same_path_focuses_the_existing_editor_buffer_and_close_clears_it() {
    let workspace = TestWorkspace::new("tabs");
    workspace.write("a.txt", "a\n");
    let mut state = AppState::new(workspace.path());
    let first = state.open_editor("a.txt");
    state
        .editor_mut(first)
        .unwrap()
        .insert_text(0, "edited ")
        .unwrap();
    let again = state.open_editor("a.txt");
    assert_eq!(first, again);
    assert_eq!(state.editor(first).unwrap().document.text(), "edited a\n");
    assert_eq!(
        state
            .tabs
            .iter()
            .filter(|tab| matches!(tab.kind, TabKind::Editor { .. }))
            .count(),
        1
    );
    // Force-close (e.g. after the prompt's Discard) removes the buffer and history.
    state.editor_mut(first).unwrap().text = "still dirty\n".to_owned();
    state.apply_action(UiAction::EditorCloseDiscard(first));
    assert!(state.editor(first).is_none());
    let reopened = state.open_editor("a.txt");
    assert_eq!(state.editor(reopened).unwrap().document.text(), "a\n");
    assert!(!state.editor(reopened).unwrap().is_dirty());
}
