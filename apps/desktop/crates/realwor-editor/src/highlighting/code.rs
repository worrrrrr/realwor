//! Tokenizers for Rust and JavaScript/TypeScript.

use super::{
    is_code_operator, is_code_punctuation, is_ident_start, line_comment_end, push_span,
    scan_block_comment, scan_identifier, scan_number, scan_quoted, scan_whitespace, HighlightSpan,
    TokenKind,
};

// ---------------------------------------------------------------------------
// Rust
// ---------------------------------------------------------------------------

/// Scans a Rust char literal starting at the opening `'` (or at the `'` after a `b`
/// prefix). Returns `None` when the `'` does not start a char literal, which is how
/// lifetimes such as `'a` and labels such as `'outer` are distinguished from `'x'`.
fn scan_char_literal(text: &str, quote_pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = quote_pos + 1;
    if i >= len {
        return None;
    }
    if bytes[i] == b'\\' {
        i += 1;
        if i >= len {
            return None;
        }
        let ch = text[i..].chars().next()?;
        if ch == 'u' && i + 1 < len && bytes[i + 1] == b'{' {
            // `\u{...}` escape: skip through the closing brace.
            let close = text[i + 2..].find('}')?;
            i = i + 2 + close + 1;
        } else if ch == 'x' {
            // `\xNN`: skip exactly two characters.
            i += 1;
            for _ in 0..2 {
                let hex = text.get(i..)?.chars().next()?;
                i += hex.len_utf8();
            }
        } else {
            i += ch.len_utf8();
            // A backslash-CRLF line continuation is one escape sequence.
            if ch == '\r' && i < len && bytes[i] == b'\n' {
                i += 1;
            }
        }
    } else {
        let ch = text[i..].chars().next()?;
        if ch == '\'' || ch == '\n' || ch == '\r' {
            return None;
        }
        i += ch.len_utf8();
    }
    if i < len && bytes[i] == b'\'' {
        Some(i + 1)
    } else {
        None
    }
}

/// Recognizes and scans a Rust string-like literal (string, raw string, byte/C string,
/// char literal, byte char) starting at `pos`. Returns the end offset.
///
/// Lifetimes, labels, raw identifiers and identifiers/numbers that merely begin with
/// `r`, `b` or `c` return `None` and are left to the main loop.
fn scan_rust_literal(text: &str, pos: usize) -> Option<usize> {
    let len = text.len();
    // Raw strings: r"..." / r#"..."# / br"..." / br#"..."# / cr"..." / cr#"..."#.
    let raw_prefix = if text[pos..].starts_with("br") || text[pos..].starts_with("cr") {
        Some(2usize)
    } else if text[pos..].starts_with('r') {
        Some(1usize)
    } else {
        None
    };
    if let Some(prefix_len) = raw_prefix {
        let mut cursor = pos + prefix_len;
        let mut hashes = 0usize;
        while cursor < len && text.as_bytes()[cursor] == b'#' {
            hashes += 1;
            cursor += 1;
        }
        if cursor < len && text.as_bytes()[cursor] == b'"' {
            let content_start = cursor + 1;
            let mut closing = String::with_capacity(hashes + 1);
            closing.push('"');
            for _ in 0..hashes {
                closing.push('#');
            }
            let end = match text[content_start..].find(&closing) {
                Some(relative) => content_start + relative + closing.len(),
                None => len,
            };
            return Some(end);
        }
    }
    // Prefixed strings and byte chars.
    if text[pos..].starts_with("b\"") || text[pos..].starts_with("c\"") {
        return Some(scan_quoted(text, pos + 1, b'"', true));
    }
    if text[pos..].starts_with("b'") {
        return scan_char_literal(text, pos + 1);
    }
    // Plain string or char literal.
    if text[pos..].starts_with('"') {
        return Some(scan_quoted(text, pos, b'"', true));
    }
    if text[pos..].starts_with('\'') {
        return scan_char_literal(text, pos);
    }
    None
}

fn rust_is_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            // Reserved / weak keywords.
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
            | "try"
            | "union"
            | "gen"
    )
}

fn rust_is_primitive(word: &str) -> bool {
    matches!(
        word,
        "i8" | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
            | "bool"
            | "char"
            | "str"
    )
}

fn rust_word_kind(word: &str, following: &str) -> TokenKind {
    if word == "true" || word == "false" {
        return TokenKind::Boolean;
    }
    if word == "Self" {
        return TokenKind::Type;
    }
    if rust_is_keyword(word) {
        return TokenKind::Keyword;
    }
    if rust_is_primitive(word) {
        return TokenKind::Type;
    }
    if following.starts_with('(') {
        return TokenKind::Function;
    }
    TokenKind::Identifier
}

/// Tokenizes Rust source.
pub(super) fn lex_rust(text: &str) -> Vec<HighlightSpan> {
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
        if rest.starts_with("//") {
            pos = line_comment_end(text, pos);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }
        if rest.starts_with("/*") {
            pos = scan_block_comment(text, pos, true);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }
        if let Some(end) = scan_rust_literal(text, pos) {
            pos = end;
            push_span(&mut spans, TokenKind::String, start..pos);
            continue;
        }
        // Raw identifier: `r#type` is one identifier, never a keyword.
        if rest.starts_with("r#") {
            if let Some(next) = text[pos + 2..].chars().next() {
                if is_ident_start(next) {
                    let end = scan_identifier(text, pos + 2, false);
                    pos = end;
                    push_span(&mut spans, TokenKind::Identifier, start..pos);
                    continue;
                }
            }
        }
        if ch.is_ascii_digit() {
            pos = scan_number(text, pos);
            push_span(&mut spans, TokenKind::Number, start..pos);
            continue;
        }
        if is_ident_start(ch) {
            let end = scan_identifier(text, pos, false);
            let word = &text[start..end];
            let kind = rust_word_kind(word, &text[end..]);
            pos = end;
            push_span(&mut spans, kind, start..pos);
            continue;
        }
        // A `'` that did not start a char literal begins a lifetime or label.
        if ch == '\'' {
            pos += 1;
            push_span(&mut spans, TokenKind::Punctuation, start..pos);
            continue;
        }
        if is_code_punctuation(ch) {
            pos += ch.len_utf8();
            push_span(&mut spans, TokenKind::Punctuation, start..pos);
            continue;
        }
        if is_code_operator(ch) {
            let mut end = pos;
            for candidate in text[pos..].chars() {
                if is_code_operator(candidate) {
                    end += candidate.len_utf8();
                } else {
                    break;
                }
            }
            pos = end;
            push_span(&mut spans, TokenKind::Operator, start..pos);
            continue;
        }
        pos += ch.len_utf8();
        push_span(&mut spans, TokenKind::Text, start..pos);
    }
    spans
}

// ---------------------------------------------------------------------------
// JavaScript / TypeScript
// ---------------------------------------------------------------------------

fn js_is_keyword(word: &str, typescript: bool) -> bool {
    if matches!(
        word,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "export"
            | "extends"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "let"
            | "new"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
            | "async"
            | "await"
            | "static"
            | "get"
            | "set"
            | "of"
            | "from"
            | "as"
    ) {
        return true;
    }
    typescript
        && matches!(
            word,
            "interface"
                | "type"
                | "enum"
                | "implements"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "declare"
                | "namespace"
                | "abstract"
                | "is"
                | "keyof"
                | "infer"
                | "asserts"
                | "satisfies"
                | "override"
                | "module"
                | "global"
                | "using"
                | "out"
                | "accessor"
        )
}

fn js_is_type_keyword(word: &str) -> bool {
    matches!(
        word,
        "any"
            | "unknown"
            | "never"
            | "object"
            | "boolean"
            | "number"
            | "string"
            | "bigint"
            | "symbol"
    )
}

/// Classifies an identifier-like word. The second result tells the regex heuristic whether
/// a `/` may start a regex literal after this token.
fn js_word_kind(word: &str, following: &str, typescript: bool) -> (TokenKind, bool) {
    if word == "true" || word == "false" {
        return (TokenKind::Boolean, false);
    }
    if word == "null" {
        return (TokenKind::Null, false);
    }
    if matches!(word, "undefined" | "NaN" | "Infinity") {
        return (TokenKind::Constant, false);
    }
    if typescript && js_is_type_keyword(word) {
        return (TokenKind::Type, false);
    }
    if js_is_keyword(word, typescript) {
        // `this` and `super` are values, so a following `/` is division.
        return (TokenKind::Keyword, !matches!(word, "this" | "super"));
    }
    let kind = if following.starts_with('(') {
        TokenKind::Function
    } else {
        TokenKind::Identifier
    };
    (kind, false)
}

/// Tries to scan a JavaScript regex literal `/pattern/flags` starting at `pos`.
///
/// Returns `None` when no closing `/` is found before the end of the line (the caller then
/// treats the `/` as an operator). Character classes are respected, escapes are skipped,
/// and trailing flag letters are consumed.
fn scan_regex(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = pos + 1;
    let mut in_class = false;
    while i < len {
        let byte = bytes[i];
        match byte {
            b'\\' => {
                i += 1;
                if i < len {
                    let ch = text[i..].chars().next()?;
                    i += ch.len_utf8();
                }
            }
            b'[' => {
                in_class = true;
                i += 1;
            }
            b']' => {
                in_class = false;
                i += 1;
            }
            b'/' if !in_class => {
                i += 1;
                while i < len {
                    let ch = text[i..].chars().next()?;
                    if ch.is_alphabetic() {
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                return Some(i);
            }
            b'\n' | b'\r' => return None,
            _ => {
                if byte < 0x80 {
                    i += 1;
                } else {
                    let ch = text[i..].chars().next()?;
                    i += ch.len_utf8();
                }
            }
        }
    }
    None
}

/// Tokenizes JavaScript (`typescript == false`) or TypeScript (`typescript == true`).
pub(super) fn lex_js(text: &str, typescript: bool) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    // Whether a `/` at the current position may begin a regex literal rather than being a
    // division operator. Updated from the previously emitted token (context heuristic).
    let mut regex_allowed = true;
    while pos < text.len() {
        let start = pos;
        let rest = &text[pos..];
        let ch = rest.chars().next().expect("pos is on a char boundary");

        if ch.is_whitespace() {
            pos = scan_whitespace(text, pos);
            push_span(&mut spans, TokenKind::Whitespace, start..pos);
            continue;
        }
        if pos == 0 && rest.starts_with("#!") {
            pos = line_comment_end(text, pos);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }
        if rest.starts_with("//") {
            pos = line_comment_end(text, pos);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }
        if rest.starts_with("/*") {
            pos = scan_block_comment(text, pos, false);
            push_span(&mut spans, TokenKind::Comment, start..pos);
            continue;
        }
        if ch == '"' || ch == '\'' {
            pos = scan_quoted(text, pos, ch as u8, false);
            push_span(&mut spans, TokenKind::String, start..pos);
            regex_allowed = false;
            continue;
        }
        if ch == '`' {
            // Template literal. `${...}` interpolations stay part of the string token.
            pos = scan_quoted(text, pos, b'`', true);
            push_span(&mut spans, TokenKind::String, start..pos);
            regex_allowed = false;
            continue;
        }
        if ch == '/' && regex_allowed {
            if let Some(end) = scan_regex(text, pos) {
                pos = end;
                push_span(&mut spans, TokenKind::String, start..pos);
                regex_allowed = false;
                continue;
            }
        }
        if ch.is_ascii_digit()
            || (ch == '.'
                && text[pos + 1..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit()))
        {
            pos = scan_number(text, pos);
            push_span(&mut spans, TokenKind::Number, start..pos);
            regex_allowed = false;
            continue;
        }
        if is_ident_start(ch) || ch == '$' {
            let end = scan_identifier(text, pos, true);
            let word = &text[start..end];
            let (kind, next_regex_allowed) = js_word_kind(word, &text[end..], typescript);
            pos = end;
            push_span(&mut spans, kind, start..pos);
            regex_allowed = next_regex_allowed;
            continue;
        }
        if is_code_punctuation(ch) {
            pos += ch.len_utf8();
            push_span(&mut spans, TokenKind::Punctuation, start..pos);
            // After `)` and `]` a `/` is division; other punctuation leaves the door open
            // for an expression (and therefore a regex literal).
            regex_allowed = !matches!(ch, ')' | ']');
            continue;
        }
        if is_code_operator(ch) {
            let mut end = pos;
            for candidate in text[pos..].chars() {
                if is_code_operator(candidate) {
                    end += candidate.len_utf8();
                } else {
                    break;
                }
            }
            pos = end;
            push_span(&mut spans, TokenKind::Operator, start..pos);
            regex_allowed = true;
            continue;
        }
        pos += ch.len_utf8();
        push_span(&mut spans, TokenKind::Text, start..pos);
        regex_allowed = false;
    }
    spans
}
