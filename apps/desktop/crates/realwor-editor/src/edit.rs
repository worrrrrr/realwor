//! Editing helpers: auto-indent on newline, bracket matching and line-comment toggling.
//!
//! Everything in this module is pure: functions inspect text and return descriptions of
//! the edit to perform. The [`crate::EditorDocument`] wrappers
//! ([`EditorDocument::newline_at`](crate::EditorDocument::newline_at),
//! [`EditorDocument::matching_bracket`](crate::EditorDocument::matching_bracket) and
//! [`EditorDocument::toggle_comment`](crate::EditorDocument::toggle_comment)) record the
//! resulting edits in the document's undo history.

use std::ops::Range;

use crate::buffer::{validate_offset, validate_range, EditError, LineEnding, TextBuffer};
use crate::language::Language;

/// One level of indentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndentStyle {
    /// A single tab per level.
    Tabs,
    /// A fixed number of spaces per level. `Spaces(0)` disables extra indentation.
    Spaces(usize),
}

impl Default for IndentStyle {
    fn default() -> Self {
        IndentStyle::Spaces(4)
    }
}

/// Appends one indentation unit for `style` to `out`.
fn push_indent_unit(style: IndentStyle, out: &mut String) {
    match style {
        IndentStyle::Tabs => out.push('\t'),
        IndentStyle::Spaces(count) => {
            for _ in 0..count {
                out.push(' ');
            }
        }
    }
}

/// The text to insert when the user presses Enter, and where the caret ends up.
///
/// The insertion never includes a following closing bracket or any other "smart" behavior;
/// it consists of a line break, the current line's leading whitespace, and (when the text
/// before the caret ends with an opening `{`, `[` or `(`) one extra indentation unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewlineInsertion {
    /// Exactly what should be inserted at the caret.
    pub text: String,
    /// The caret offset after the insertion (`caret_offset + text.len()`).
    pub cursor: usize,
}

/// Plans the text inserted when Enter is pressed at `offset`.
///
/// The rule is deliberately lexical and language-independent:
///
/// 1. Take the leading whitespace (`' '` / `'\t'`) of the caret's current line as the new
///    line's indentation.
/// 2. If the non-whitespace text before the caret on that line ends with `{`, `[` or `(`,
///    append one indentation unit for `style`.
/// 3. Prefix everything with `line_ending`.
///
/// This is **not** syntax aware: a line ending in `{` inside a string literal or a comment
/// is still treated as an opener. The caret's original line is not modified.
///
/// # Errors
///
/// Returns an error when `offset` is not a valid caret position (see
/// [`validate_offset`]).
pub fn auto_indent_newline(
    text: &str,
    offset: usize,
    style: IndentStyle,
    line_ending: LineEnding,
) -> Result<NewlineInsertion, EditError> {
    validate_offset(text, offset)?;
    let bytes = text.as_bytes();
    let line_start = match text[..offset].rfind('\n') {
        Some(index) => index + 1,
        None => 0,
    };

    // Leading whitespace of the current line, capped at the caret.
    let mut indent_end = line_start;
    while indent_end < offset && matches!(bytes[indent_end], b' ' | b'\t') {
        indent_end += 1;
    }
    let indent = &text[line_start..indent_end];

    // Text before the caret with trailing spaces/tabs ignored: an opening bracket only
    // triggers extra indentation when it is the last meaningful character.
    let before = text[line_start..offset].trim_end_matches([' ', '\t']);
    let opens_block = matches!(
        before.chars().next_back(),
        Some('{') | Some('[') | Some('(')
    );

    let mut inserted = String::with_capacity(line_ending.as_str().len() + indent.len() + 4);
    inserted.push_str(line_ending.as_str());
    inserted.push_str(indent);
    if opens_block {
        push_indent_unit(style, &mut inserted);
    }
    let cursor = offset + inserted.len();
    Ok(NewlineInsertion {
        text: inserted,
        cursor,
    })
}

/// Finds the bracket matching the bracket character at `offset`.
///
/// `offset` must point at the first byte of `(`, `)`, `[`, `]`, `{` or `}`; for any other
/// character (or an invalid offset) the result is `None`. For an opening bracket the match
/// is searched forward, for a closing bracket backward, nesting only brackets of the same
/// type.
///
/// Matching is purely lexical and cheap: brackets inside strings, comments and other
/// literals are counted like any other bracket, and mismatched interleavings such as
/// `([)]` resolve to the first same-type partner. Use the tokenizer
/// ([`crate::highlighting`]) as well when language awareness is needed.
///
/// ```
/// use realwor_editor::edit::matching_bracket;
/// let text = "fn f() { (1 + 2) }";
/// let open_brace = text.find('{').unwrap();
/// let close_brace = text.rfind('}').unwrap();
/// assert_eq!(matching_bracket(text, open_brace), Some(close_brace));
/// assert_eq!(matching_bracket(text, close_brace), Some(open_brace));
/// assert_eq!(matching_bracket(text, 0), None);
/// ```
pub fn matching_bracket(text: &str, offset: usize) -> Option<usize> {
    let ch = text.get(offset..)?.chars().next()?;
    let (open, close, forward) = match ch {
        '(' => ('(', ')', true),
        '[' => ('[', ']', true),
        '{' => ('{', '}', true),
        ')' => ('(', ')', false),
        ']' => ('[', ']', false),
        '}' => ('{', '}', false),
        _ => return None,
    };
    let mut depth = 0usize;
    if forward {
        for (relative, candidate) in text[offset..].char_indices() {
            if candidate == open {
                depth += 1;
            } else if candidate == close {
                depth -= 1;
                if depth == 0 {
                    return Some(offset + relative);
                }
            }
        }
    } else {
        // The closing bracket at `offset` is the first closing bracket we have seen, so
        // the backward scan starts at depth 1 and never looks at `offset` itself.
        depth = 1;
        for (relative, candidate) in text[..offset].char_indices().rev() {
            if candidate == close {
                depth += 1;
            } else if candidate == open {
                depth -= 1;
                if depth == 0 {
                    return Some(relative);
                }
            }
        }
    }
    None
}

/// A line-comment toggle expressed as one replacement.
///
/// Apply it with [`crate::EditorDocument::replace`] (or
/// [`crate::TextBuffer::replace`]) using `range` and `replacement`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentEdit {
    /// Byte range to replace.
    pub range: Range<usize>,
    /// Replacement text for `range`.
    pub replacement: String,
    /// `true` when the edit adds comment prefixes, `false` when it removes them.
    pub commented: bool,
}

/// Index of the first non-space/tab byte in `content`.
fn first_non_indent(content: &str) -> usize {
    content.len() - content.trim_start_matches([' ', '\t']).len()
}

/// Adds `prefix` to one line, preserving the line's indentation.
fn add_comment_to_line(content: &str, prefix: &str) -> String {
    let index = first_non_indent(content);
    let mut out = String::with_capacity(content.len() + prefix.len() + 1);
    out.push_str(&content[..index]);
    out.push_str(prefix);
    out.push(' ');
    out.push_str(&content[index..]);
    out
}

/// Removes one `prefix` (plus one optional following space) from a line, preserving
/// indentation. Returns `None` when the line does not start with `prefix`.
fn strip_comment_from_line(content: &str, prefix: &str) -> Option<String> {
    let index = first_non_indent(content);
    let rest = content[index..].strip_prefix(prefix)?;
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let mut out = String::with_capacity(content.len());
    out.push_str(&content[..index]);
    out.push_str(rest);
    Some(out)
}

/// Toggles line comments on every line touched by `range`.
///
/// * An empty range acts on the line containing `range.start`.
/// * A non-empty range ending at column 0 of a following line does not include that line.
/// * Lines that are empty or contain only spaces/tabs are never modified. If every
///   non-blank line in the range is already commented, one comment prefix (and one
///   optional following space) is removed from each; otherwise a prefix and a single
///   space are inserted before the first non-whitespace character of every non-blank
///   line. Already commented lines therefore gain a second prefix in mixed selections,
///   mirroring common editor behavior; toggling again restores the original text.
/// * Existing line terminators between affected lines (LF or CRLF) are preserved.
///
/// The returned [`CommentEdit`] covers from the start of the first affected line to the
/// end of the last affected line's content (its line terminator is not part of the
/// range).
///
/// Returns `None` when the language has no line-comment prefix (JSON, Markdown, plain
/// text; see [`Language::line_comment`]), when the range is invalid, or when the range
/// contains only blank lines.
///
/// ```
/// use realwor_editor::{edit::toggle_line_comments, Language};
/// let text = "fn main() {\n    let x = 1;\n}\n";
/// let edit = toggle_line_comments(text, 12..26, Language::Rust).unwrap();
/// assert!(edit.commented);
/// assert_eq!(edit.replacement, "    // let x = 1;");
/// let mut out = text.to_owned();
/// out.replace_range(edit.range.clone(), &edit.replacement);
/// assert_eq!(out, "fn main() {\n    // let x = 1;\n}\n");
/// ```
pub fn toggle_line_comments(
    text: &str,
    range: Range<usize>,
    language: Language,
) -> Option<CommentEdit> {
    let prefix = language.line_comment()?;
    validate_range(text, &range).ok()?;

    let buffer = TextBuffer::from_text(text);
    let first_line = buffer.line_col(range.start).ok()?.line;
    let last_line = if range.end > range.start {
        let end_position = buffer.line_col(range.end).ok()?;
        if end_position.column == 0 && end_position.line > first_line {
            end_position.line - 1
        } else {
            end_position.line
        }
    } else {
        first_line
    };

    // Which lines in [first_line, last_line] have visible content?
    let mut non_blank = Vec::new();
    for line in first_line..=last_line {
        let span = buffer.line_span(line)?;
        if !text[span].trim().is_empty() {
            non_blank.push(line);
        }
    }
    if non_blank.is_empty() {
        return None;
    }

    let all_commented = non_blank.iter().all(|&line| {
        let span = buffer
            .line_span(line)
            .expect("line index came from line_count");
        let content = &text[span];
        content[first_non_indent(content)..].starts_with(prefix)
    });

    let mut replacement = String::new();
    for line in first_line..=last_line {
        let span = buffer.line_span(line)?;
        let content = &text[span.clone()];
        if content.trim().is_empty() {
            replacement.push_str(content);
        } else if all_commented {
            replacement.push_str(&strip_comment_from_line(content, prefix)?);
        } else {
            replacement.push_str(&add_comment_to_line(content, prefix));
        }
        if line < last_line {
            // Preserve the original terminator between affected lines.
            let next_start = buffer.line_start_offset(line + 1)?;
            replacement.push_str(&text[span.end..next_start]);
        }
    }

    let first_span = buffer.line_span(first_line)?;
    let last_span = buffer.line_span(last_line)?;
    Some(CommentEdit {
        range: first_span.start..last_span.end,
        replacement,
        commented: !all_commented,
    })
}
