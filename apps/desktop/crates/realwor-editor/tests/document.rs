//! Integration tests for `EditorDocument`: metadata, dirty state, undo/redo, grouping,
//! history bounds and selections.

use std::path::Path;

use realwor_editor::{
    content_hash, EditError, EditorDocument, Language, LineEnding, Position, Selection,
    DEFAULT_HISTORY_LIMIT,
};

#[test]
fn new_document_defaults() {
    let doc = EditorDocument::new("abc");
    assert_eq!(doc.text(), "abc");
    assert_eq!(doc.len(), 3);
    assert!(!doc.is_empty());
    assert_eq!(doc.line_count(), 1);
    assert_eq!(doc.line(0), Some("abc"));
    assert_eq!(doc.line(1), None);
    assert!(!doc.is_dirty());
    assert_eq!(doc.revision(), 0);
    assert_eq!(doc.saved_revision(), 0);
    assert_eq!(doc.language(), Language::PlainText);
    assert_eq!(doc.path(), None);
    assert_eq!(doc.selection(), Selection::caret(0));
    assert_eq!(doc.selections(), &[Selection::caret(0)]);
    assert!(!doc.can_undo());
    assert!(!doc.can_redo());
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 0);
    assert!(!doc.is_edit_group_active());
    assert_eq!(doc.history_limit(), DEFAULT_HISTORY_LIMIT);
    assert_eq!(doc.buffer().text(), "abc");
    assert_eq!(doc.indent_style(), realwor_editor::IndentStyle::Spaces(4));

    let default = EditorDocument::default();
    assert_eq!(default.text(), "");
    assert!(default.is_empty());
    assert_eq!(default.line_count(), 1);

    let with_path = EditorDocument::with_path("x", "notes.md");
    assert_eq!(with_path.language(), Language::Markdown);
    assert_eq!(with_path.path(), Some(Path::new("notes.md")));

    let with_language = EditorDocument::with_language("{}", Language::Json);
    assert_eq!(with_language.language(), Language::Json);
    assert_eq!(with_language.path(), None);

    let from_str: EditorDocument = "hi".into();
    assert_eq!(from_str.text(), "hi");
    let from_string: EditorDocument = String::from("yo").into();
    assert_eq!(from_string.text(), "yo");
}

#[test]
fn conversion_between_offsets_and_positions() {
    let mut doc = EditorDocument::new("ab\ncd");
    assert_eq!(doc.line_count(), 2);
    assert_eq!(doc.line(1), Some("cd"));
    assert_eq!(doc.line_col(3).unwrap(), Position::new(1, 0));
    assert_eq!(doc.offset_of(Position::new(1, 1)).unwrap(), 4);
    assert_eq!(doc.line_col(5).unwrap(), Position::new(1, 2));
    assert_eq!(doc.line_ending(), LineEnding::Lf);
    assert_eq!(
        doc.line_col(6).unwrap_err(),
        EditError::OutOfBounds { offset: 6, len: 5 }
    );
    doc.insert(2, "X").unwrap();
    assert_eq!(doc.text(), "abX\ncd");
    assert_eq!(doc.offset_of(Position::new(1, 0)).unwrap(), 4);
}

#[test]
fn language_and_path_updates() {
    let mut doc = EditorDocument::with_path("fn main() {}", "src/main.rs");
    assert_eq!(doc.language(), Language::Rust);
    assert_eq!(doc.path(), Some(Path::new("src/main.rs")));

    doc.set_path("README.md");
    assert_eq!(doc.language(), Language::Markdown);
    assert_eq!(doc.path(), Some(Path::new("README.md")));

    doc.set_language(Language::Toml);
    assert_eq!(doc.language(), Language::Toml);
    assert_eq!(doc.path(), Some(Path::new("README.md")));

    doc.clear_path();
    assert_eq!(doc.path(), None);
    assert_eq!(doc.language(), Language::Toml); // language is not changed by clear_path

    doc.set_path("LICENSE");
    assert_eq!(doc.language(), Language::PlainText);
    assert_eq!(doc.path(), Some(Path::new("LICENSE")));

    // Unknown extension switches highlighting back to plain text.
    let mut doc = EditorDocument::with_path("x", "a.ts");
    assert_eq!(doc.language(), Language::TypeScript);
    doc.set_path("a.unknown");
    assert_eq!(doc.language(), Language::PlainText);
}

#[test]
fn dirty_state_tracks_content_not_revision() {
    let mut doc = EditorDocument::new("hello");
    let initial_hash = doc.content_hash();
    assert_eq!(content_hash("hello"), initial_hash);
    assert_eq!(content_hash("hello"), content_hash("hello"));
    assert_ne!(content_hash("hello"), content_hash("hello!"));
    assert_eq!(content_hash(""), 0xcbf2_9ce4_8422_2325);
    assert!(!doc.is_dirty());

    doc.insert(5, " world").unwrap();
    assert!(doc.is_dirty());
    assert_eq!(doc.revision(), 1);
    assert_eq!(doc.undo_len(), 1);

    // Undoing back to the saved content makes the document clean again.
    assert!(doc.undo());
    assert!(!doc.is_dirty());
    assert_eq!(doc.text(), "hello");
    assert_eq!(doc.content_hash(), initial_hash);
    assert_eq!(doc.revision(), 2);
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 1);

    assert!(doc.redo());
    assert!(doc.is_dirty());
    assert_eq!(doc.text(), "hello world");

    doc.mark_saved();
    assert!(!doc.is_dirty());
    assert_eq!(doc.saved_revision(), doc.revision());
    assert_eq!(doc.saved_revision(), 3);

    // A new edit after saving dirties the document; undoing it cleans it again even
    // though the revision differs from the saved revision.
    doc.delete(0..6).unwrap();
    assert!(doc.is_dirty());
    assert_eq!(doc.text(), "world");
    assert!(doc.undo());
    assert!(!doc.is_dirty());
    assert_eq!(doc.text(), "hello world");
    assert_eq!(doc.saved_revision(), 3);
    assert_ne!(doc.revision(), doc.saved_revision());
}

#[test]
fn undo_redo_restore_text_and_selections() {
    let mut doc = EditorDocument::new("abc");
    doc.set_selection(Selection::new(1, 2)).unwrap();

    doc.insert(1, "X").unwrap();
    assert_eq!(doc.text(), "aXbc");
    assert_eq!(doc.selection(), Selection::new(2, 3));

    doc.set_selection(Selection::caret(4)).unwrap();
    doc.delete(1..2).unwrap();
    assert_eq!(doc.text(), "abc");
    assert_eq!(doc.selection(), Selection::caret(3));

    // Undo the deletion: text and the selection before the deletion come back.
    assert!(doc.undo());
    assert_eq!(doc.text(), "aXbc");
    assert_eq!(doc.selection(), Selection::caret(4));

    // Undo the insertion: the selection before the insertion comes back.
    assert!(doc.undo());
    assert_eq!(doc.text(), "abc");
    assert_eq!(doc.selection(), Selection::new(1, 2));
    assert!(!doc.can_undo());
    assert_eq!(doc.redo_len(), 2);

    // Redo the insertion: the selection after it comes back.
    assert!(doc.redo());
    assert_eq!(doc.text(), "aXbc");
    assert_eq!(doc.selection(), Selection::new(2, 3));
    assert_eq!(doc.undo_len(), 1);
    assert_eq!(doc.redo_len(), 1);
}

#[test]
fn grouped_edits_commit_as_one_undo_step() {
    let mut doc = EditorDocument::new("one");
    doc.begin_edit_group();
    assert!(doc.is_edit_group_active());
    doc.insert(3, " two").unwrap();
    doc.insert(0, "zero ").unwrap();
    doc.delete(0..0).unwrap(); // no-op inside a group
    assert_eq!(doc.undo_len(), 1); // the pending group counts as one step
    doc.end_edit_group();
    assert!(!doc.is_edit_group_active());

    assert_eq!(doc.text(), "zero one two");
    assert_eq!(doc.undo_len(), 1);
    assert_eq!(doc.revision(), 2);
    assert!(doc.undo());
    assert_eq!(doc.text(), "one");
    assert!(!doc.can_undo());
    assert!(doc.redo());
    assert_eq!(doc.text(), "zero one two");
    assert!(!doc.redo());
    assert_eq!(doc.undo_len(), 1);

    // Nested groups commit only when the outermost group ends.
    doc.begin_edit_group();
    doc.begin_edit_group();
    doc.insert(0, "A").unwrap();
    doc.end_edit_group(); // still inside the outer group
    assert!(doc.is_edit_group_active());
    assert_eq!(doc.undo_len(), 2); // committed group + pending group
    doc.end_edit_group();
    assert!(!doc.is_edit_group_active());
    assert_eq!(doc.undo_len(), 2);
    assert_eq!(doc.text(), "Azero one two");
    assert!(doc.undo());
    assert_eq!(doc.text(), "zero one two");
    assert!(doc.undo());
    assert_eq!(doc.text(), "one");
}

#[test]
fn empty_groups_and_undo_while_grouping() {
    let mut doc = EditorDocument::new("x");
    doc.begin_edit_group();
    doc.end_edit_group();
    assert_eq!(doc.undo_len(), 0);
    assert!(!doc.can_undo());

    // An unmatched end_edit_group is ignored.
    doc.end_edit_group();
    assert!(!doc.is_edit_group_active());

    // undo() commits a pending group first, then undoes it as a whole.
    doc.begin_edit_group();
    doc.insert(0, "a").unwrap();
    doc.insert(0, "b").unwrap();
    assert_eq!(doc.text(), "bax");
    assert!(doc.undo());
    assert!(!doc.is_edit_group_active());
    assert_eq!(doc.text(), "x");
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 1);
    assert!(doc.redo());
    assert_eq!(doc.text(), "bax");

    // redo() with a pending non-empty group commits that group, clearing redo.
    doc.undo(); // back to "x"; redo has the group
    assert_eq!(doc.text(), "x");
    assert_eq!(doc.redo_len(), 1);
    doc.begin_edit_group();
    doc.insert(0, "c").unwrap();
    assert_eq!(doc.redo_len(), 0); // committing the pending group will clear redo
    assert!(!doc.redo());
    assert_eq!(doc.text(), "cx");
    assert_eq!(doc.undo_len(), 1); // group was committed by the failed redo
    assert!(doc.undo());
    assert_eq!(doc.text(), "x");

    // A pending group with no edits does not block redo.
    doc.insert(0, "d").unwrap(); // "dx"
    doc.undo(); // "x", redo available
    assert_eq!(doc.redo_len(), 1);
    doc.begin_edit_group();
    assert_eq!(doc.redo_len(), 1);
    assert!(doc.redo());
    assert_eq!(doc.text(), "dx");
}

#[test]
fn redo_is_cleared_by_a_new_edit() {
    let mut doc = EditorDocument::new("");
    doc.insert(0, "a").unwrap();
    doc.insert(1, "b").unwrap();
    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(doc.text(), "");
    assert_eq!(doc.redo_len(), 2);
    assert!(doc.can_redo());

    doc.insert(0, "x").unwrap();
    assert_eq!(doc.redo_len(), 0);
    assert!(!doc.can_redo());
    assert!(!doc.redo());
    assert_eq!(doc.text(), "x");
    assert_eq!(doc.undo_len(), 1);

    // An empty group does not clear redo.
    let mut doc = EditorDocument::new("ab");
    doc.insert(2, "c").unwrap();
    assert!(doc.undo());
    assert_eq!(doc.redo_len(), 1);
    doc.begin_edit_group();
    doc.end_edit_group();
    assert_eq!(doc.redo_len(), 1);
    assert!(doc.redo());
    assert_eq!(doc.text(), "abc");
}

#[test]
fn history_limit_bounds_and_trims_history() {
    let mut doc = EditorDocument::new("");
    doc.set_history_limit(3);
    assert_eq!(doc.history_limit(), 3);
    for ch in ["a", "b", "c", "d", "e"] {
        doc.insert(doc.len(), ch).unwrap();
    }
    assert_eq!(doc.text(), "abcde");
    assert_eq!(doc.undo_len(), 3);
    assert!(doc.undo());
    assert!(doc.undo());
    assert!(doc.undo());
    assert!(!doc.undo());
    assert_eq!(doc.text(), "ab");
    assert_eq!(doc.redo_len(), 3);

    // A new edit after undoing clears redo.
    doc.insert(2, "X").unwrap();
    assert_eq!(doc.text(), "abX");
    assert_eq!(doc.redo_len(), 0);
    assert!(!doc.redo());

    // Zero disables recording and clears all existing history.
    doc.set_history_limit(0);
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 0);
    doc.insert(0, "Z").unwrap();
    assert_eq!(doc.text(), "ZabX");
    assert!(!doc.can_undo());
    assert!(!doc.undo());
    assert!(!doc.can_redo());

    // Raising the limit allows new history to accumulate again.
    doc.set_history_limit(10);
    doc.insert(0, "Y").unwrap();
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "ZabX");

    // Lowering the limit trims the oldest entries.
    let mut doc = EditorDocument::new("");
    for ch in ["x", "y", "z"] {
        doc.insert(doc.len(), ch).unwrap();
    }
    assert_eq!(doc.undo_len(), 3);
    doc.set_history_limit(1);
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "xy");
    assert!(!doc.undo());

    // Redo is bounded too.
    let mut doc = EditorDocument::new("");
    for ch in ["1", "2", "3"] {
        doc.insert(doc.len(), ch).unwrap();
    }
    doc.undo();
    doc.undo();
    assert_eq!(doc.redo_len(), 2);
    doc.set_history_limit(1);
    assert_eq!(doc.redo_len(), 1); // only the most recent redo step survives
    assert!(doc.redo());
    assert_eq!(doc.text(), "12");
    assert!(doc.can_undo());
    assert!(!doc.redo());
    assert!(doc.undo());
    assert_eq!(doc.text(), "1");
}

#[test]
fn pending_group_counts_against_the_history_limit() {
    let mut doc = EditorDocument::new("");
    doc.set_history_limit(2);
    doc.insert(0, "a").unwrap();
    doc.insert(1, "b").unwrap();
    doc.insert(2, "c").unwrap(); // history now holds two steps: "b" and "c"
    assert_eq!(doc.undo_len(), 2);

    doc.begin_edit_group();
    doc.insert(3, "d").unwrap();
    // The pending group is one step, but committing it will drop the oldest entry.
    assert_eq!(doc.undo_len(), 2);
    doc.end_edit_group();
    assert_eq!(doc.undo_len(), 2);
    assert_eq!(doc.text(), "abcd");

    assert!(doc.undo()); // undo the "d" group
    assert_eq!(doc.text(), "abc");
    assert!(doc.undo()); // undo "c"
    assert_eq!(doc.text(), "ab");
    assert!(!doc.undo()); // the "b" step was dropped when the group was committed
    assert_eq!(doc.redo_len(), 2);
}

#[test]
fn no_op_edits_do_not_touch_revision_or_history() {
    let mut doc = EditorDocument::new("abc");
    assert!(doc.insert(1, "").is_ok());
    assert_eq!(doc.delete(1..1).unwrap(), "");
    assert_eq!(doc.replace(1..2, "b").unwrap(), "b");
    assert_eq!(doc.replace(3..3, "").unwrap(), "");
    assert_eq!(doc.revision(), 0);
    assert_eq!(doc.undo_len(), 0);
    assert!(!doc.is_dirty());
    assert!(!doc.can_undo());

    // Invalid edits do not bump the revision either.
    assert!(doc.insert(99, "x").is_err());
    assert!(doc.delete(std::ops::Range { start: 2, end: 1 }).is_err());
    assert!(doc.replace(0..99, "x").is_err());
    assert_eq!(doc.revision(), 0);
    assert_eq!(doc.text(), "abc");

    doc.insert(3, "!").unwrap();
    assert_eq!(doc.revision(), 1);
    assert!(doc.undo());
    assert_eq!(doc.revision(), 2);
    assert_eq!(doc.text(), "abc");
}

#[test]
fn selections_are_validated_and_adjusted() {
    let mut doc = EditorDocument::new("héllo"); // 6 bytes
    assert_eq!(
        doc.set_selection(Selection::caret(2)).unwrap_err(),
        EditError::NotCharBoundary { offset: 2 }
    );
    assert_eq!(
        doc.set_selections(Vec::new()).unwrap_err(),
        EditError::EmptySelections
    );
    assert_eq!(
        doc.set_selection(Selection::caret(7)).unwrap_err(),
        EditError::OutOfBounds { offset: 7, len: 6 }
    );
    assert_eq!(doc.selection(), Selection::caret(0)); // unchanged after errors

    // CRLF pairs cannot be split by a selection.
    let mut crlf = EditorDocument::new("a\r\nb");
    assert_eq!(
        crlf.set_selection(Selection::caret(2)).unwrap_err(),
        EditError::SplitsLineBreak { offset: 2 }
    );

    doc.set_selections([Selection::caret(0), Selection::new(1, 6)])
        .unwrap();
    assert_eq!(doc.selections().len(), 2);
    assert_eq!(doc.selection(), Selection::caret(0));
    doc.add_selection(Selection::caret(6)).unwrap();
    assert_eq!(doc.selections().len(), 3);
    assert_eq!(
        doc.add_selection(Selection::caret(99)).unwrap_err(),
        EditError::OutOfBounds { offset: 99, len: 6 }
    );
    assert_eq!(doc.selections().len(), 3);

    // Multiple selections are adjusted by inserts and deletes.
    let mut doc = EditorDocument::new("abcd");
    doc.set_selections([Selection::caret(0), Selection::caret(4)])
        .unwrap();
    doc.insert(2, "XY").unwrap();
    assert_eq!(doc.text(), "abXYcd");
    assert_eq!(
        doc.selections(),
        &[Selection::caret(0), Selection::caret(6)]
    );
    doc.delete(1..4).unwrap();
    assert_eq!(doc.text(), "acd");
    assert_eq!(
        doc.selections(),
        &[Selection::caret(0), Selection::caret(3)]
    );

    // A selection covering a replaced range collapses to the end of the replacement.
    let mut doc = EditorDocument::new("abcdef");
    doc.set_selection(Selection::new(1, 4)).unwrap();
    doc.replace(1..4, "XY").unwrap();
    assert_eq!(doc.text(), "aXYef");
    assert_eq!(doc.selection(), Selection::caret(3));
}

#[test]
fn selection_transform_helpers() {
    let reversed = Selection::new(5, 2);
    assert_eq!(reversed.start(), 2);
    assert_eq!(reversed.end(), 5);
    assert_eq!(reversed.range(), 2..5);
    assert!(reversed.is_reversed());
    assert!(!reversed.is_empty());
    assert!(!Selection::caret(3).is_reversed());
    assert!(Selection::caret(3).is_empty());
    assert_eq!(reversed.normalized(), Selection::new(2, 5));

    // Insertion.
    assert_eq!(Selection::caret(2).after_insert(2, 3), Selection::caret(5));
    assert_eq!(Selection::caret(1).after_insert(2, 3), Selection::caret(1));
    assert_eq!(
        Selection::new(1, 5).after_insert(3, 2),
        Selection::new(1, 7)
    );

    // Deletion.
    assert_eq!(Selection::caret(4).after_delete(2..4), Selection::caret(2));
    assert_eq!(Selection::caret(7).after_delete(2..4), Selection::caret(5));
    assert_eq!(
        Selection::new(1, 6).after_delete(2..4),
        Selection::new(1, 4)
    );
    assert_eq!(Selection::new(2, 4).after_delete(2..4), Selection::caret(2));

    // Replacement = delete + insert at the range start.
    assert_eq!(
        Selection::caret(3).after_replace(2..5, 1),
        Selection::caret(3)
    );
    assert_eq!(
        Selection::caret(2).after_replace(2..5, 1),
        Selection::caret(3)
    );
    assert_eq!(
        Selection::caret(7).after_replace(2..5, 1),
        Selection::caret(5)
    );
    assert_eq!(
        Selection::new(1, 7).after_replace(2..5, 2),
        Selection::new(1, 6)
    );
    // A caret at the range start also ends up after the replacement.
    assert_eq!(
        Selection::new(2, 4).after_replace(2..5, 2),
        Selection::caret(4)
    );
}

#[test]
fn set_text_is_undoable_and_dirty_aware() {
    let mut doc = EditorDocument::new("old");
    doc.mark_saved();
    assert_eq!(doc.saved_revision(), 0);

    doc.set_text("new");
    assert_eq!(doc.text(), "new");
    assert_eq!(doc.revision(), 1);
    assert!(doc.is_dirty());
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "old");
    assert!(!doc.is_dirty());
    assert!(doc.redo());
    assert_eq!(doc.text(), "new");
    doc.mark_saved();
    assert!(!doc.is_dirty());
    assert_eq!(doc.saved_revision(), doc.revision());

    // Setting identical text is a no-op.
    let before = doc.revision();
    doc.set_text("new");
    assert_eq!(doc.revision(), before);
    assert_eq!(doc.undo_len(), 1);
}

#[test]
fn normalize_line_endings_is_one_undoable_edit() {
    let mut doc = EditorDocument::new("a\r\nb\nc\r\n");
    assert_eq!(doc.line_ending(), LineEnding::CrLf);
    assert_eq!(doc.normalize_line_endings(LineEnding::Lf), 2);
    assert_eq!(doc.text(), "a\nb\nc\n");
    assert_eq!(doc.line_ending(), LineEnding::Lf);
    assert!(doc.is_dirty());
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "a\r\nb\nc\r\n");
    assert!(!doc.is_dirty());
    assert_eq!(doc.normalize_line_endings(LineEnding::Lf), 2);
    assert_eq!(doc.normalize_line_endings(LineEnding::Lf), 0); // no-op
    assert_eq!(doc.undo_len(), 1);
    assert_eq!(doc.normalize_line_endings(LineEnding::CrLf), 3);
    assert_eq!(doc.text(), "a\r\nb\r\nc\r\n");
    assert_eq!(doc.line_ending(), LineEnding::CrLf);
}

#[test]
fn clear_history_discards_stacks_and_pending_groups() {
    let mut doc = EditorDocument::new("abc");
    assert!(!doc.undo());
    assert!(!doc.redo());
    doc.insert(3, "d").unwrap();
    doc.insert(4, "e").unwrap();
    assert!(doc.undo());
    assert_eq!(doc.text(), "abcd");
    assert_eq!(doc.redo_len(), 1);

    doc.clear_history();
    assert_eq!(doc.text(), "abcd");
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 0);
    assert!(!doc.undo());
    assert!(!doc.redo());
    // Clearing history does not change the text or the dirty state.
    assert_eq!(doc.text(), "abcd");
    assert!(doc.is_dirty());

    // clear_history abandons a pending group.
    doc.insert(0, "X").unwrap();
    assert_eq!(doc.text(), "Xabcd");
    doc.begin_edit_group();
    doc.insert(0, "Y").unwrap();
    assert_eq!(doc.text(), "YXabcd");
    doc.clear_history();
    assert_eq!(doc.text(), "YXabcd");
    assert!(!doc.is_edit_group_active());
    assert!(!doc.undo());
    assert!(!doc.can_undo());

    // History records normally again after clearing.
    doc.insert(0, "Z").unwrap();
    assert_eq!(doc.text(), "ZYXabcd");
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), "YXabcd");
}

#[test]
fn revisions_increase_on_mutations_only() {
    let mut doc = EditorDocument::new("x");
    assert_eq!(doc.revision(), 0);
    doc.set_selection(Selection::caret(1)).unwrap();
    doc.set_language(Language::Rust);
    doc.set_indent_style(realwor_editor::IndentStyle::Tabs);
    doc.set_history_limit(50);
    doc.mark_saved();
    assert_eq!(doc.revision(), 0);

    doc.begin_edit_group();
    doc.insert(1, "a").unwrap();
    doc.insert(2, "b").unwrap();
    doc.end_edit_group();
    assert_eq!(doc.revision(), 2);
    assert!(doc.undo());
    assert_eq!(doc.revision(), 3);
    assert_eq!(doc.text(), "x");
    assert!(doc.redo());
    assert_eq!(doc.revision(), 4);
    assert_eq!(doc.text(), "xab");
    assert!(doc.undo());
    assert_eq!(doc.revision(), 5);
    assert_eq!(doc.text(), "x");

    // Undo/redo with nothing to do does not bump the revision.
    assert!(!doc.undo());
    assert_eq!(doc.revision(), 5);
    assert!(doc.redo());
    assert_eq!(doc.revision(), 6);
    assert_eq!(doc.text(), "xab");
    assert_eq!(doc.undo_len(), 1);
    assert_eq!(doc.redo_len(), 0);
}
