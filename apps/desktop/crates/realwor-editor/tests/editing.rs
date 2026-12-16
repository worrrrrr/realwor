//! Integration tests for editing helpers: auto-indent, bracket matching, comment
//! toggling and their document wrappers.

use realwor_editor::{
    auto_indent_newline, edit::toggle_line_comments, matching_bracket, EditorDocument, IndentStyle,
    Language, LineEnding,
};

#[test]
fn auto_indent_copies_indentation_and_indents_after_openers() {
    // Plain line: copy the leading four spaces.
    let plan =
        auto_indent_newline("    let x = 1;", 14, IndentStyle::Spaces(4), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n    ");
    assert_eq!(plan.cursor, 19);

    // Line ending in an opening bracket gets one extra indentation unit.
    let plan =
        auto_indent_newline("    if ready {", 14, IndentStyle::Spaces(2), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n      ");
    assert_eq!(plan.cursor, 21);

    // Tabs style.
    let plan = auto_indent_newline("\tif x {", 7, IndentStyle::Tabs, LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n\t\t");
    assert_eq!(plan.cursor, 10);

    // Each of `{`, `[` and `(` opens an extra level.
    for opener in ["{", "[", "("] {
        let source = format!("f {opener}");
        let plan = auto_indent_newline(
            &source,
            source.len(),
            IndentStyle::Spaces(4),
            LineEnding::Lf,
        )
        .unwrap();
        assert_eq!(plan.text, "\n    ", "opener {opener}");
    }

    // Trailing spaces after the opener are ignored.
    let plan =
        auto_indent_newline("fn f() {   ", 11, IndentStyle::Spaces(4), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n    ");
    assert_eq!(plan.cursor, 16);

    // Spaces(0) disables the extra indentation but still copies the existing indentation.
    let plan = auto_indent_newline("if x {", 6, IndentStyle::Spaces(0), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n");
    let plan = auto_indent_newline("  if x {", 8, IndentStyle::Spaces(0), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n  ");

    // Empty input.
    let plan = auto_indent_newline("", 0, IndentStyle::default(), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n");
    assert_eq!(plan.cursor, 1);
}

#[test]
fn auto_indent_uses_line_ending_and_handles_mid_line_cursors() {
    // CRLF line ending, line ends with '['.
    let source = "a\r\n  b = [";
    assert_eq!(source.len(), 10);
    let plan = auto_indent_newline(source, 10, IndentStyle::Spaces(4), LineEnding::CrLf).unwrap();
    assert_eq!(plan.text, "\r\n      ");
    assert_eq!(plan.cursor, 18);

    // A mid-line cursor copies the line's leading indentation only.
    let plan = auto_indent_newline("  foo bar", 5, IndentStyle::Spaces(4), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n  ");
    assert_eq!(plan.cursor, 8);

    // A cursor inside the leading indentation copies only the whitespace before it.
    let plan = auto_indent_newline("    foo", 2, IndentStyle::Spaces(4), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n  ");
    assert_eq!(plan.cursor, 5);

    // A mid-line cursor directly after an opener triggers extra indentation.
    let plan =
        auto_indent_newline("call(|arg)", 5, IndentStyle::Spaces(4), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n    ");
    assert_eq!(plan.cursor, 10);

    // The lexer-independent rule also fires inside a string/comment (documented limitation).
    let source = "let s = \"{";
    let plan =
        auto_indent_newline(source, source.len(), IndentStyle::Spaces(2), LineEnding::Lf).unwrap();
    assert_eq!(plan.text, "\n  ");

    // Invalid offsets are reported, never panicked on.
    assert!(auto_indent_newline("abc", 4, IndentStyle::default(), LineEnding::Lf).is_err());
    assert!(auto_indent_newline("a\r\nb", 2, IndentStyle::default(), LineEnding::Lf).is_err());
    assert!(auto_indent_newline("é", 1, IndentStyle::default(), LineEnding::Lf).is_err());
}

#[test]
fn newline_at_inserts_with_document_settings_and_is_undoable() {
    let original = "fn main() {\n    let x = 1;\n}";
    let mut doc = EditorDocument::with_path(original, "main.rs");
    assert_eq!(doc.line_ending(), LineEnding::Lf);

    let cursor = doc.newline_at(26).unwrap(); // end of "    let x = 1;"
    assert_eq!(doc.text(), "fn main() {\n    let x = 1;\n    \n}");
    assert_eq!(cursor, 31);
    assert_eq!(&doc.text()[cursor..], "\n}");
    assert!(doc.is_dirty());
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), original);

    // The indent style applies to the extra indentation unit: an opener at the end of a
    // line gets a tab, while an ordinary line still copies its existing (space) indent.
    doc.set_indent_style(IndentStyle::Tabs);
    let cursor = doc.newline_at(11).unwrap(); // just after "fn main() {"
    assert_eq!(doc.text(), "fn main() {\n\t\n    let x = 1;\n}");
    assert_eq!(cursor, 13);
    assert!(doc.undo());
    let cursor = doc.newline_at(26).unwrap();
    assert_eq!(doc.text(), "fn main() {\n    let x = 1;\n    \n}");
    assert_eq!(cursor, 31);
    assert!(doc.undo());

    // Opening bracket at end of line: extra indentation.
    let mut doc = EditorDocument::new("fn f() {\n}");
    let cursor = doc.newline_at(8).unwrap();
    assert_eq!(doc.text(), "fn f() {\n    \n}");
    assert_eq!(cursor, 13);
    assert_eq!(&doc.text()[cursor..], "\n}");
    assert!(doc.undo());

    // Invalid offset.
    assert!(doc.newline_at(99).is_err());
    assert_eq!(doc.undo_len(), 0);
}

#[test]
fn newline_at_respects_crlf_documents() {
    let mut doc = EditorDocument::new("fn f() {\r\n    x\r\n}");
    assert_eq!(doc.line_ending(), LineEnding::CrLf);
    let cursor = doc.newline_at(15).unwrap(); // after "x", before CRLF
    assert_eq!(doc.text(), "fn f() {\r\n    x\r\n    \r\n}");
    assert_eq!(cursor, 21);
    assert_eq!(&doc.text()[cursor..], "\r\n}");
    assert_eq!(doc.text().matches("\r\n").count(), 3);

    // Enter at the end of an opener line uses CRLF plus the indentation unit.
    let mut doc = EditorDocument::new("fn f() {\r\n}");
    let cursor = doc.newline_at(8).unwrap();
    assert_eq!(doc.text(), "fn f() {\r\n    \r\n}");
    assert_eq!(cursor, 14);
    assert!(doc.undo());
    assert_eq!(doc.text(), "fn f() {\r\n}");
}

#[test]
fn matching_bracket_forward_and_backward() {
    let text = "fn f(a: [u8; 2]) -> (i32, i32) { let x = { 1 }; x }";
    let open_paren = text.find('(').unwrap();
    let close_paren = matching_bracket(text, open_paren).unwrap();
    assert_eq!(&text[open_paren..=close_paren], "(a: [u8; 2])");
    assert_eq!(matching_bracket(text, close_paren), Some(open_paren));

    let open_bracket = text.find('[').unwrap();
    let close_bracket = matching_bracket(text, open_bracket).unwrap();
    assert_eq!(&text[open_bracket..=close_bracket], "[u8; 2]");
    assert_eq!(matching_bracket(text, close_bracket), Some(open_bracket));

    let open_brace = text.find('{').unwrap();
    let close_brace = matching_bracket(text, open_brace).unwrap();
    assert_eq!(&text[open_brace..=close_brace], "{ let x = { 1 }; x }");
    assert_eq!(matching_bracket(text, close_brace), Some(open_brace));

    // Nested braces: the inner pair matches itself, not the outer one.
    let inner_open = text.rfind('{').unwrap();
    let inner_close = text[inner_open..].find('}').unwrap() + inner_open;
    assert_eq!(matching_bracket(text, inner_open), Some(inner_close));
    assert_eq!(matching_bracket(text, inner_close), Some(inner_open));

    // Unicode content around the brackets does not disturb byte offsets.
    assert_eq!(matching_bracket("(é😀)", 0), Some(7));
    let open = "let s = \"é\"; (x)".find('(').unwrap();
    let text = "let s = \"é\"; (x)";
    assert_eq!(matching_bracket(text, open), Some(text.len() - 1));
}

#[test]
fn matching_bracket_edge_cases() {
    // Not a bracket / invalid offsets.
    assert_eq!(matching_bracket("abc", 1), None);
    assert_eq!(matching_bracket("(x)", 99), None);
    assert_eq!(matching_bracket("(é)", 2), None); // inside 'é'
    assert_eq!(matching_bracket("(é)", 1), None); // 'é' is not a bracket

    // Unbalanced input.
    assert_eq!(matching_bracket("(", 0), None);
    assert_eq!(matching_bracket(")", 0), None);
    assert_eq!(matching_bracket("((x)", 0), None);
    assert_eq!(matching_bracket("((x)", 1), Some(3));
    assert_eq!(matching_bracket("(x))", 2), Some(0));
    assert_eq!(matching_bracket("(x))", 3), None);
    assert_eq!(matching_bracket("(]", 0), None);
    // Same-type nesting only: '(' pairs with the first ')' even across '[' ']'.
    assert_eq!(matching_bracket("([)]", 0), Some(2));
    assert_eq!(matching_bracket("([)]", 3), Some(1));
    assert_eq!(matching_bracket("{[()]}", 0), Some(5));
    assert_eq!(matching_bracket("{[()]}", 1), Some(4));
    assert_eq!(matching_bracket("{[()]}", 2), Some(3));

    // Document wrapper.
    let doc = EditorDocument::with_language("fn f() { (1) }", Language::Rust);
    let open = doc.text().find('{').unwrap();
    assert_eq!(doc.matching_bracket(open), doc.text().rfind('}'));
}

#[test]
fn toggle_rust_comments_on_a_multi_line_selection() {
    let text = "fn main() {\n    let a = 1;\n    let b = 2;\n}\n";
    let start = text.find("    let a").unwrap();
    let end = text.find("    let b").unwrap() + "    let b = 2;".len();
    let edit = toggle_line_comments(text, start..end, Language::Rust).unwrap();
    assert!(edit.commented);
    assert_eq!(edit.range, start..end);
    assert_eq!(edit.replacement, "    // let a = 1;\n    // let b = 2;");

    let mut out = text.to_owned();
    out.replace_range(edit.range.clone(), &edit.replacement);
    assert_eq!(
        out,
        "fn main() {\n    // let a = 1;\n    // let b = 2;\n}\n"
    );

    // Toggling the same range again removes the prefixes.
    let second = toggle_line_comments(&out, edit.range.clone(), Language::Rust).unwrap();
    assert!(!second.commented);
    assert_eq!(second.replacement, "    let a = 1;\n    let b = 2;");
    let mut restored = out.clone();
    restored.replace_range(second.range.clone(), &second.replacement);
    assert_eq!(restored, text);
}

#[test]
fn toggle_toml_comments_preserves_crlf_and_handles_mixed_state() {
    let text = "[a]\r\nx = 1\r\n# already\r\ny = 2\r\n";
    let start = text.find("x = 1").unwrap();
    let end = text.find("y = 2").unwrap() + 5;
    let edit = toggle_line_comments(text, start..end, Language::Toml).unwrap();
    assert!(edit.commented);
    assert_eq!(edit.range, start..end);
    // Mixed selection: every non-blank line is commented, including the already
    // commented one.
    assert_eq!(edit.replacement, "# x = 1\r\n# # already\r\n# y = 2");
    let mut out = text.to_owned();
    out.replace_range(edit.range.clone(), &edit.replacement);
    assert_eq!(out, "[a]\r\n# x = 1\r\n# # already\r\n# y = 2\r\n");

    let second = toggle_line_comments(&out, edit.range.clone(), Language::Toml).unwrap();
    assert!(!second.commented);
    assert_eq!(second.replacement, "x = 1\r\n# already\r\ny = 2");
    let mut restored = out.clone();
    restored.replace_range(second.range.clone(), &second.replacement);
    assert_eq!(restored, text);
}

#[test]
fn toggle_comments_skips_blank_lines_and_preserves_indentation() {
    let text = "  // keep\n\n   \n    code();\n";
    let edit = toggle_line_comments(text, 0..text.len(), Language::JavaScript).unwrap();
    assert!(edit.commented);
    assert_eq!(edit.range, 0..text.len() - 1); // final newline is not part of the range
    assert_eq!(edit.replacement, "  // // keep\n\n   \n    // code();");

    let mut out = text.to_owned();
    out.replace_range(edit.range.clone(), &edit.replacement);
    assert_eq!(out, "  // // keep\n\n   \n    // code();\n");

    // Toggling the same lines again restores the original content.
    let second =
        toggle_line_comments(&out, 0..edit.replacement.len(), Language::JavaScript).unwrap();
    assert!(!second.commented);
    assert_eq!(second.replacement, "  // keep\n\n   \n    code();");
    let mut restored = out.clone();
    restored.replace_range(second.range.clone(), &second.replacement);
    assert_eq!(restored, text);
}

#[test]
fn toggle_comments_uncomments_without_space() {
    let edit = toggle_line_comments("//foo\n", 0..5, Language::Rust).unwrap();
    assert!(!edit.commented);
    assert_eq!(edit.replacement, "foo");
    assert_eq!(edit.range, 0..5);

    let edit = toggle_line_comments("#nospace", 0..8, Language::Toml).unwrap();
    assert!(!edit.commented);
    assert_eq!(edit.replacement, "nospace");

    // A doc comment loses exactly one prefix.
    let edit = toggle_line_comments("/// doc\n", 0..7, Language::Rust).unwrap();
    assert!(!edit.commented);
    assert_eq!(edit.replacement, "/ doc");
}

#[test]
fn toggle_comments_selection_boundaries_and_caret() {
    let text = "aa\nbb\ncc\n"; // lines: "aa" 0..2, "bb" 3..5, "cc" 6..8
                               // A range ending at column 0 of the next line does not include that next line.
    let edit = toggle_line_comments(text, 0..3, Language::Rust).unwrap();
    assert_eq!(edit.range, 0..2);
    assert_eq!(edit.replacement, "// aa");

    // A range ending just before the newline behaves the same.
    let edit = toggle_line_comments(text, 0..2, Language::Rust).unwrap();
    assert_eq!(edit.range, 0..2);
    assert_eq!(edit.replacement, "// aa");

    // A range including the newline of the second line covers lines 0 and 1.
    let edit = toggle_line_comments(text, 0..6, Language::Rust).unwrap();
    assert_eq!(edit.range, 0..5);
    assert_eq!(edit.replacement, "// aa\n// bb");

    // An empty range acts on the caret's line only.
    let edit = toggle_line_comments(text, 4..4, Language::Rust).unwrap();
    assert_eq!(edit.range, 3..5);
    assert_eq!(edit.replacement, "// bb");
    let edit = toggle_line_comments(text, 5..5, Language::Rust).unwrap();
    assert_eq!(edit.range, 3..5);
    assert_eq!(edit.replacement, "// bb");
}

#[test]
fn toggle_comments_rejects_unsupported_and_invalid_input() {
    // No line-comment syntax modelled for these languages.
    assert!(toggle_line_comments("{}", 0..2, Language::Json).is_none());
    assert!(toggle_line_comments("# h", 0..3, Language::Markdown).is_none());
    assert!(toggle_line_comments("x", 0..1, Language::PlainText).is_none());

    // Blank-only ranges.
    assert!(toggle_line_comments("  \n\t\n", 0..4, Language::Rust).is_none());
    assert!(toggle_line_comments("", 0..0, Language::Rust).is_none());

    // Invalid ranges.
    assert!(
        toggle_line_comments("abc", std::ops::Range { start: 2, end: 1 }, Language::Rust).is_none()
    );
    assert!(toggle_line_comments("é", 0..1, Language::Rust).is_none());
    assert!(toggle_line_comments("abc", 0..99, Language::Rust).is_none());
    assert!(toggle_line_comments("a\r\nb", 2..3, Language::Rust).is_none());

    // Leading blank lines inside the range are kept as-is while the content line is
    // commented.
    let edit = toggle_line_comments("\n\ncode", 1..6, Language::Rust).unwrap();
    assert_eq!(edit.range, 1..6);
    assert_eq!(edit.replacement, "\n// code");
    assert!(edit.commented);

    // A range that only covers blank lines is rejected, even if the next line has text.
    assert!(toggle_line_comments("\n\ncode", 0..2, Language::Rust).is_none());
}

#[test]
fn document_toggle_comment_is_undoable() {
    let original = "fn main() {\n    let x = 1;\n}\n";
    let mut doc = EditorDocument::with_path(original, "main.rs");
    let range = 12..26;
    assert_eq!(&original[range.clone()], "    let x = 1;");

    assert_eq!(doc.toggle_comment(range.clone()), Some(true));
    assert_eq!(doc.text(), "fn main() {\n    // let x = 1;\n}\n");
    assert_eq!(doc.undo_len(), 1);
    assert!(doc.undo());
    assert_eq!(doc.text(), original);
    assert_eq!(doc.undo_len(), 0);
    assert_eq!(doc.redo_len(), 1);

    // Toggling again is a new edit and clears redo.
    assert_eq!(doc.toggle_comment(range.clone()), Some(true));
    assert_eq!(doc.redo_len(), 0);
    assert_eq!(doc.undo_len(), 1);
    // Toggling a second time removes the comment; the selection may still cover the
    // original range inside the (now longer) line.
    assert_eq!(doc.toggle_comment(range.clone()), Some(false));
    assert_eq!(doc.text(), original);
    assert_eq!(doc.undo_len(), 2);

    // Languages without line comments return None and record no history.
    let mut json = EditorDocument::with_language("{\"a\": 1}", Language::Json);
    assert_eq!(json.toggle_comment(0..3), None);
    assert_eq!(json.undo_len(), 0);
    assert_eq!(json.text(), "{\"a\": 1}");

    // Invalid range returns None.
    assert_eq!(
        doc.toggle_comment(std::ops::Range { start: 5, end: 2 }),
        None
    );
    assert_eq!(doc.undo_len(), 2);
}
