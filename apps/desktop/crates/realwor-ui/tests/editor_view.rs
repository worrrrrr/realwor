//! Headless view tests for the Editor tab: the real `RealworApp` is driven
//! through egui_kittest/AccessKit with no window or GPU. They render a
//! syntax-highlighted Rust file and exercise the real event path for typing,
//! undo/redo (buttons and Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z), the find/replace bar,
//! Save through the panel button and the unsaved-changes close prompt.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_editor::{Language, TokenKind};
use realwor_ui::state::UiAction;
use realwor_ui::RealworApp;

static VIEW_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

const ORIGINAL: &str = "fn main() {\n    let answer = 41;\n}\n";
const TYPED: &str = "// note\n";

struct TestWorkspace {
    path: PathBuf,
}

impl TestWorkspace {
    fn new(name: &str) -> Self {
        let counter = VIEW_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "realwor-ui-editor-view-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create view test workspace");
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
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn harness(workspace: &TestWorkspace) -> Harness<'static, RealworApp> {
    let path = workspace.path.clone();
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_max_steps(120)
        .allow_missing_glyphs()
        .build_eframe(move |cc| RealworApp::new(cc, path))
}

/// Queue text exactly as the keyboard layer does (an `Event::Text`).
fn push_text(harness: &mut Harness<'static, RealworApp>, text: &str) {
    harness
        .input_mut()
        .events
        .push(egui::Event::Text(text.to_owned()));
}

fn open_editor(harness: &mut Harness<'static, RealworApp>, path: &str) -> realwor_ui::state::TabId {
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::OpenEditor(path.to_owned()));
    harness.run();
    harness
        .state()
        .state()
        .active_tab()
        .expect("editor tab should be active")
        .id
}

/// Focus the editor input, put the document caret at the start and type `text`.
fn type_at_start(
    harness: &mut Harness<'static, RealworApp>,
    tab: realwor_ui::state::TabId,
    text: &str,
) {
    harness.get_by_role(Role::MultilineTextInput).focus();
    harness.run();
    let placed = harness
        .state_mut()
        .state_mut()
        .editor_mut(tab)
        .expect("editor buffer")
        .select_range(0..0);
    assert!(placed, "caret placement at offset 0 should be valid");
    push_text(harness, text);
    harness.run();
}

#[test]
fn editor_view_renders_highlighted_code_and_uses_undo_redo_find_replace_and_save() {
    let workspace = TestWorkspace::new("highlight-edit");
    workspace.write("src/main.rs", ORIGINAL);
    let mut harness = harness(&workspace);
    harness.run();

    let tab = open_editor(&mut harness, "src/main.rs");

    // --- Rendering: the panel's layouter tokenized the Rust document with the core spans. ---
    {
        let state = harness.state().state();
        let buffer = state.editor(tab).expect("editor buffer");
        assert_eq!(buffer.path, "src/main.rs");
        assert_eq!(buffer.document.language(), Language::Rust);
        assert_eq!(buffer.document.text(), ORIGINAL);
        let spans = buffer
            .cached_highlight_spans()
            .expect("the rendered editor should cache highlight spans");
        let kinds: Vec<TokenKind> = spans.iter().map(|span| span.kind).collect();
        assert!(kinds.contains(&TokenKind::Keyword), "kinds: {kinds:?}");
        assert!(kinds.contains(&TokenKind::Function), "kinds: {kinds:?}");
        assert!(kinds.contains(&TokenKind::Number), "kinds: {kinds:?}");
        assert!(kinds.contains(&TokenKind::Punctuation), "kinds: {kinds:?}");
        // Contiguous spans covering the whole text: the LayoutJob is built from them.
        let mut cursor = 0;
        for span in spans {
            assert_eq!(span.range.start, cursor);
            cursor = span.range.end;
        }
        assert_eq!(cursor, ORIGINAL.len());
    }
    // Real panel controls/status line for the highlighted editor.
    for label in [
        "Save",
        "Reload",
        "Undo",
        "Redo",
        "Find",
        "Comment",
        "Editor · main.rs",
    ] {
        harness.get_by_label(label);
    }
    // The editor input is named for accessibility (hover text) and is multiline.
    harness.get_by_label("File contents (syntax-highlighted text, editable source)");

    // --- Typing goes through the egui widget into the document. ---
    type_at_start(&mut harness, tab, TYPED);
    let typed = format!("{TYPED}{ORIGINAL}");
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(buffer.document.text(), typed);
        assert_eq!(buffer.text, typed, "the compatibility mirror is synced");
        assert!(buffer.is_dirty());
        assert!(buffer.document.can_undo());
        // The parse-relevant token spans were refreshed for the new text.
        let kinds: Vec<TokenKind> = buffer
            .cached_highlight_spans()
            .expect("re-rendered highlight spans")
            .iter()
            .map(|span| span.kind)
            .collect();
        assert!(kinds.contains(&TokenKind::Comment), "kinds: {kinds:?}");
        assert!(kinds.contains(&TokenKind::Keyword), "kinds: {kinds:?}");
    }
    assert!(harness
        .state()
        .state()
        .editor(tab)
        .unwrap()
        .document
        .text()
        .starts_with(TYPED));

    // --- Undo / Redo buttons. ---
    harness.get_by_label("Undo").click();
    harness.run();
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(buffer.document.text(), ORIGINAL);
        assert!(
            !buffer.is_dirty(),
            "undoing back to the saved text is clean"
        );
    }
    harness.get_by_label("Redo").click();
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        typed
    );

    // --- Keyboard shortcuts consume the real key events (not the widget's own undoer). ---
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        ORIGINAL
    );
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
        egui::Key::Z,
    );
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        typed
    );
    // Ctrl+Z then Ctrl+Y.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        ORIGINAL
    );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        typed
    );
    // Now undo once more so the text is the original before searching.
    harness.get_by_label("Undo").click();
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        ORIGINAL
    );

    // --- Ctrl+F opens the find bar and focuses its field; type the literal query. ---
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    harness.get_by_label("Find text (literal, not regex)");
    push_text(&mut harness, "answer");
    harness.run();
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert!(buffer.search.open);
        assert_eq!(buffer.search.query, "answer");
        assert_eq!(buffer.search.match_count(), 1);
    }

    // Enter in the focused find field advances to the next match.
    harness.input_mut().events.push(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();
    let answer_start = ORIGINAL.find("answer").expect("answer in fixture");
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(
            buffer.document.selection().range(),
            answer_start..answer_start + "answer".len(),
            "Enter in the find field should select the match"
        );
    }

    // Next selects the match in the document and the footer shows the caret position.
    harness.get_by_label("Next").click();
    harness.run();
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(
            buffer.search.current,
            Some(answer_start..answer_start + "answer".len())
        );
        assert_eq!(
            buffer.document.selection().range(),
            answer_start..answer_start + "answer".len()
        );
        assert_eq!(buffer.search.current_index(), Some(0));
    }
    // The caret sits at the end of the selected match ("answer" ends at column
    // 14 in zero-based terms → Ln 2, Col 15 in the footer).
    harness.get_by_label("Ln 2, Col 15");
    // Previous wraps back to the only match.
    harness.get_by_label("Prev").click();
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().search.current,
        Some(answer_start..answer_start + "answer".len())
    );

    // Type the replacement into its field, then Replace all.
    harness.get_by_label("Replacement text (literal)").click();
    harness.run();
    push_text(&mut harness, "result");
    harness.run();
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(buffer.search.replacement, "result");
    }
    harness.get_by_label("Replace all").click();
    harness.run();
    let replaced = ORIGINAL.replace("answer", "result");
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(buffer.document.text(), replaced);
        assert_eq!(buffer.text, replaced);
        assert!(buffer.is_dirty());
        assert_eq!(buffer.search.match_count(), 0);
        assert_eq!(
            buffer.search.status.as_deref(),
            Some("Replaced 1 match(es)")
        );
    }
    assert_eq!(
        workspace.read("src/main.rs"),
        ORIGINAL,
        "Replace all edits the buffer, not the file"
    );

    // Replace-all is one undo step, and redo re-applies it.
    harness.get_by_label("Undo").click();
    harness.run();
    {
        let buffer = harness.state().state().editor(tab).unwrap();
        assert_eq!(buffer.document.text(), ORIGINAL);
        assert!(!buffer.is_dirty());
    }
    harness.get_by_label("Redo").click();
    harness.run();
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        replaced
    );

    // Save through the panel button → UiAction::EditorSave → WriteFileTool.
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(workspace.read("src/main.rs"), replaced);
    {
        let state = harness.state().state();
        let buffer = state.editor(tab).unwrap();
        assert!(!buffer.is_dirty());
        assert!(buffer.status.as_deref().unwrap_or("").contains("Saved"));
        assert!(state.status.text.contains("Saved src/main.rs"));
    }
    harness.get_by_label("clean");
}

#[test]
fn editor_view_prompts_before_closing_an_editor_tab_with_unsaved_changes() {
    let workspace = TestWorkspace::new("close-prompt");
    workspace.write("notes.txt", "saved\n");
    let mut harness = harness(&workspace);
    harness.run();

    let tab = open_editor(&mut harness, "notes.txt");
    type_at_start(&mut harness, tab, "dirty ");
    assert_eq!(
        harness.state().state().editor(tab).unwrap().document.text(),
        "dirty saved\n"
    );

    // The tab-close action now routes through the prompt instead of dropping edits.
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::CloseTab(tab));
    harness.run();
    harness.get_by_label("Unsaved changes");
    harness.get_by_label("Save and close");
    harness.get_by_label("Discard and close");
    {
        let state = harness.state().state();
        assert_eq!(state.pending_editor_close, Some(tab));
        assert!(state.tabs.iter().any(|open| open.id == tab));
        assert!(state.editor(tab).is_some());
        assert!(state.editor(tab).unwrap().is_dirty());
        assert_eq!(workspace.read("notes.txt"), "saved\n");
    }

    // Cancel keeps the tab and its edits.
    harness.get_by_label("Cancel").click();
    harness.run();
    {
        let state = harness.state().state();
        assert_eq!(state.pending_editor_close, None);
        assert!(state.editor(tab).is_some());
        assert_eq!(state.editor(tab).unwrap().document.text(), "dirty saved\n");
    }

    // Closing again and choosing Discard closes without writing.
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::CloseTab(tab));
    harness.run();
    harness.get_by_label("Discard and close").click();
    harness.run();
    {
        let state = harness.state().state();
        assert!(state.editor(tab).is_none());
        assert!(!state.tabs.iter().any(|open| open.id == tab));
        assert_eq!(workspace.read("notes.txt"), "saved\n");
    }

    // Reopen, edit, and choose Save and close: write_file runs before the tab closes.
    let tab = open_editor(&mut harness, "notes.txt");
    type_at_start(&mut harness, tab, "kept ");
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::CloseTab(tab));
    harness.run();
    harness.get_by_label("Save and close").click();
    harness.run();
    {
        let state = harness.state().state();
        assert!(state.editor(tab).is_none());
        assert_eq!(state.pending_editor_close, None);
        assert_eq!(workspace.read("notes.txt"), "kept saved\n");
    }

    // A clean editor tab still closes immediately with no prompt.
    let tab = open_editor(&mut harness, "notes.txt");
    harness
        .state_mut()
        .state_mut()
        .apply_action(UiAction::CloseTab(tab));
    harness.run();
    {
        let state = harness.state().state();
        assert!(state.editor(tab).is_none());
        assert_eq!(state.pending_editor_close, None);
    }
}
