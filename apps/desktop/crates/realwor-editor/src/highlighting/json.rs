//! Tokenizer for standard JSON (RFC 8259). Comments and trailing commas are not part of
//! JSON and are not recognized.

use super::{push_span, scan_quoted, scan_whitespace, HighlightSpan, TokenKind};

/// Whether `text[end..]` does not continue an identifier-like word. Used so that `truex`
/// is not highlighted as `true` followed by text.
fn word_ends_at(text: &str, end: usize) -> bool {
    match text[end..].chars().next() {
        Some(ch) => !(ch.is_alphanumeric() || ch == '_'),
        None => true,
    }
}

/// Validates and scans a JSON number starting at `pos`. Returns `None` when the characters
/// at `pos` do not form a complete JSON number.
fn scan_json_number(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = pos;
    if i < len && bytes[i] == b'-' {
        i += 1;
    }
    if i >= len || !bytes[i].is_ascii_digit() {
        return None;
    }
    if bytes[i] == b'0' {
        i += 1;
    } else {
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < len && bytes[i] == b'.' {
        i += 1;
        if i >= len || !bytes[i].is_ascii_digit() {
            return None;
        }
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut lookahead = i + 1;
        if lookahead < len && (bytes[lookahead] == b'+' || bytes[lookahead] == b'-') {
            lookahead += 1;
        }
        if lookahead >= len || !bytes[lookahead].is_ascii_digit() {
            return None;
        }
        i = lookahead;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    Some(i)
}

/// Tokenizes JSON text.
pub(super) fn lex_json(text: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    while pos < text.len() {
        let start = pos;
        let rest = &text[pos..];
        let ch = rest.chars().next().expect("pos is on a char boundary");

        if ch.is_whitespace() {
            pos = scan_whitespace(text, pos);
            push_span(&mut spans, TokenKind::Whitespace, start..pos);
            continue;
        }
        if ch == '"' {
            pos = scan_quoted(text, pos, b'"', false);
            // A string followed (after optional whitespace) by ':' is an object key.
            let mut lookahead = pos;
            while let Some(next) = text[lookahead..].chars().next() {
                if next.is_whitespace() {
                    lookahead += next.len_utf8();
                } else {
                    break;
                }
            }
            let kind = if text[lookahead..].starts_with(':') {
                TokenKind::Property
            } else {
                TokenKind::String
            };
            push_span(&mut spans, kind, start..pos);
            continue;
        }
        if ch == '-' || ch.is_ascii_digit() {
            if let Some(end) = scan_json_number(text, pos) {
                pos = end;
                push_span(&mut spans, TokenKind::Number, start..pos);
                continue;
            }
            // Malformed number: emit the stray character as plain text.
            pos += ch.len_utf8();
            push_span(&mut spans, TokenKind::Text, start..pos);
            continue;
        }
        let literal = if rest.starts_with("true") && word_ends_at(text, start + 4) {
            Some((4usize, TokenKind::Boolean))
        } else if rest.starts_with("false") && word_ends_at(text, start + 5) {
            Some((5usize, TokenKind::Boolean))
        } else if rest.starts_with("null") && word_ends_at(text, start + 4) {
            Some((4usize, TokenKind::Null))
        } else {
            None
        };
        if let Some((length, kind)) = literal {
            pos = start + length;
            push_span(&mut spans, kind, start..pos);
            continue;
        }
        if matches!(ch, '{' | '}' | '[' | ']' | ':' | ',') {
            pos += 1;
            push_span(&mut spans, TokenKind::Punctuation, start..pos);
            continue;
        }
        pos += ch.len_utf8();
        push_span(&mut spans, TokenKind::Text, start..pos);
    }
    spans
}
