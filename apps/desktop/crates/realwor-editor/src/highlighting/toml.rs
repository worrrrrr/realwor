//! Tokenizer for TOML.
//!
//! The lexer tracks just enough structure to distinguish keys from values: at the start
//! of a top-level line and inside inline tables it expects a key, after `=` it expects a
//! value, and a small container stack decides whether `,` starts a new key (inline table)
//! or continues a value (array). Strings, comments and numbers are then scanned by their
//! own rules. It is lexical only and never validates the document.

use super::{line_comment_end, push_span, scan_quoted, HighlightSpan, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    Array,
    InlineTable,
}

fn is_bare_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// Scans a TOML string starting at `pos` (which must be `"` or `'`).
///
/// Supports single-line basic strings with escapes, single-line literal strings, and the
/// triple-quoted multi-line forms of both. An unterminated single-line string stops before
/// the line break; unterminated multi-line strings run to the end of the input.
fn scan_toml_string(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if bytes[pos] == b'"' {
        if text[pos..].starts_with("\"\"\"") {
            let mut i = pos + 3;
            while i < len {
                if bytes[i] == b'\\' {
                    i += 1;
                    if i < len {
                        let ch = text[i..].chars().next().expect("i is a char boundary");
                        i += ch.len_utf8();
                    }
                    continue;
                }
                if text[i..].starts_with("\"\"\"") {
                    return i + 3;
                }
                let ch = text[i..].chars().next().expect("i is a char boundary");
                i += ch.len_utf8();
            }
            return len;
        }
        return scan_quoted(text, pos, b'"', false);
    }
    // Literal strings have no escapes.
    if text[pos..].starts_with("'''") {
        return match text[pos + 3..].find("'''") {
            Some(relative) => pos + 3 + relative + 3,
            None => len,
        };
    }
    let mut i = pos + 1;
    while i < len {
        let byte = bytes[i];
        if byte == b'\'' {
            return i + 1;
        }
        if byte == b'\n' || (byte == b'\r' && i + 1 < len && bytes[i + 1] == b'\n') {
            return i;
        }
        let ch = text[i..].chars().next().expect("i is a char boundary");
        i += ch.len_utf8();
    }
    len
}

/// Tokenizes TOML text.
pub(super) fn lex_toml(text: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    let mut stack: Vec<Container> = Vec::new();
    // Whether the next token at the current position starts a key (true) or a value
    // (false). Top-level lines always start with a key; inline tables start with a key
    // after `{` and after each `,`.
    let mut expect_key = true;
    // Whether only whitespace has been seen since the start of the current line.
    let mut at_line_start = true;

    while pos < text.len() {
        let start = pos;
        let ch = text[pos..]
            .chars()
            .next()
            .expect("pos is on a char boundary");

        if ch.is_whitespace() {
            let mut saw_newline = false;
            while pos < text.len() {
                let current = text[pos..]
                    .chars()
                    .next()
                    .expect("pos is on a char boundary");
                if !current.is_whitespace() {
                    break;
                }
                if current == '\n' {
                    saw_newline = true;
                }
                pos += current.len_utf8();
            }
            if saw_newline {
                if stack.is_empty() {
                    // A new top-level line always begins with a key or a table header.
                    expect_key = true;
                }
                at_line_start = true;
            }
            push_span(&mut spans, TokenKind::Whitespace, start..pos);
            continue;
        }

        let was_line_start = at_line_start;
        at_line_start = false;

        if ch == '#' {
            pos = line_comment_end(text, pos);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }

        if expect_key {
            // Table header: '[' or '[[' at the start of a top-level line.
            if ch == '[' && was_line_start && stack.is_empty() {
                let double = text[pos..].starts_with("[[");
                pos += if double { 2 } else { 1 };
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
                // Dotted key inside the brackets.
                while pos < text.len() {
                    let part_start = pos;
                    let current = text[pos..]
                        .chars()
                        .next()
                        .expect("pos is on a char boundary");
                    if current == ']' {
                        pos += 1;
                        if double && text[pos..].starts_with(']') {
                            pos += 1;
                        }
                        push_span(&mut spans, TokenKind::Punctuation, part_start..pos);
                        break;
                    }
                    if current == '.' {
                        pos += 1;
                        push_span(&mut spans, TokenKind::Punctuation, part_start..pos);
                        continue;
                    }
                    if current == '"' || current == '\'' {
                        pos = scan_toml_string(text, pos);
                        push_span(&mut spans, TokenKind::Property, part_start..pos);
                        continue;
                    }
                    if current.is_ascii_alphanumeric() || current == '_' || current == '-' {
                        while pos < text.len() && is_bare_key_byte(text.as_bytes()[pos]) {
                            pos += 1;
                        }
                        push_span(&mut spans, TokenKind::Property, part_start..pos);
                        continue;
                    }
                    if current == ' ' || current == '\t' {
                        while pos < text.len() && matches!(text.as_bytes()[pos], b' ' | b'\t') {
                            pos += 1;
                        }
                        push_span(&mut spans, TokenKind::Whitespace, part_start..pos);
                        continue;
                    }
                    // Newline, comment or anything unexpected ends header scanning; the
                    // main loop handles the rest.
                    break;
                }
                continue;
            }

            // Key position (top-level key or inline-table key).
            match ch {
                '=' => {
                    pos += 1;
                    push_span(&mut spans, TokenKind::Punctuation, start..pos);
                    expect_key = false;
                }
                '.' => {
                    pos += 1;
                    push_span(&mut spans, TokenKind::Punctuation, start..pos);
                }
                '"' | '\'' => {
                    pos = scan_toml_string(text, pos);
                    push_span(&mut spans, TokenKind::Property, start..pos);
                }
                ']' | '}' => {
                    // Closing a container while expecting a key: `{}` or `{a = 1,}`.
                    if ch == '}' && matches!(stack.last(), Some(Container::InlineTable)) {
                        stack.pop();
                    }
                    if ch == ']' && matches!(stack.last(), Some(Container::Array)) {
                        stack.pop();
                    }
                    pos += 1;
                    push_span(&mut spans, TokenKind::Punctuation, start..pos);
                    expect_key = false;
                }
                _ if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' => {
                    while pos < text.len() && is_bare_key_byte(text.as_bytes()[pos]) {
                        pos += 1;
                    }
                    push_span(&mut spans, TokenKind::Property, start..pos);
                }
                _ => {
                    pos += ch.len_utf8();
                    push_span(&mut spans, TokenKind::Text, start..pos);
                }
            }
            continue;
        }

        // Value position.
        match ch {
            '"' | '\'' => {
                pos = scan_toml_string(text, pos);
                push_span(&mut spans, TokenKind::String, start..pos);
            }
            '[' => {
                pos += 1;
                stack.push(Container::Array);
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            ']' => {
                pos += 1;
                if matches!(stack.last(), Some(Container::Array)) {
                    stack.pop();
                }
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            '{' => {
                pos += 1;
                stack.push(Container::InlineTable);
                expect_key = true;
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            '}' => {
                pos += 1;
                if matches!(stack.last(), Some(Container::InlineTable)) {
                    stack.pop();
                }
                expect_key = false;
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            ',' => {
                pos += 1;
                // Inside an inline table a comma introduces the next key; inside an array
                // it separates values.
                expect_key = matches!(stack.last(), Some(Container::InlineTable));
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            '=' => {
                pos += 1;
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            '.' => {
                pos += 1;
                push_span(&mut spans, TokenKind::Punctuation, start..pos);
            }
            _ if ch.is_ascii_digit() || ch == '+' || ch == '-' => {
                // Permissive numeric/date-time token: digits, letters (hex, exponent, date
                // markers T/Z), underscores and `+ - . :`. It stops at whitespace,
                // delimiters or a comment.
                while pos < text.len() {
                    let current = text[pos..]
                        .chars()
                        .next()
                        .expect("pos is on a char boundary");
                    if current.is_ascii_alphanumeric()
                        || matches!(current, '_' | '+' | '-' | '.' | ':')
                    {
                        pos += current.len_utf8();
                    } else {
                        break;
                    }
                }
                push_span(&mut spans, TokenKind::Number, start..pos);
            }
            _ if ch.is_ascii_alphabetic() || ch == '_' => {
                while pos < text.len() {
                    let byte = text.as_bytes()[pos];
                    if byte.is_ascii_alphanumeric() || byte == b'_' {
                        pos += 1;
                    } else {
                        break;
                    }
                }
                let word = &text[start..pos];
                let kind = if word == "true" || word == "false" {
                    TokenKind::Boolean
                } else if word == "inf" || word == "nan" {
                    TokenKind::Number
                } else {
                    TokenKind::Text
                };
                push_span(&mut spans, kind, start..pos);
            }
            _ => {
                pos += ch.len_utf8();
                push_span(&mut spans, TokenKind::Text, start..pos);
            }
        }
    }
    spans
}
