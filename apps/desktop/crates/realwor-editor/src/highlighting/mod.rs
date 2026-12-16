//! Deterministic syntax highlighting without tree-sitter or any external dependency.
//!
//! [`highlight`] turns text into a list of non-overlapping [`HighlightSpan`]s. The spans
//! are **contiguous and cover the entire input**: every byte belongs to exactly one span
//! (adjacent spans of the same kind are merged), so a UI can render
//! `spans` in order over a default style without computing gaps. An empty input yields
//! no spans.
//!
//! The tokenizers are hand-written, single-pass scanners. They are deterministic and
//! designed for editor-speed highlighting of valid code; on malformed input they never
//! panic, they simply degrade (for example an unterminated string or comment runs to the
//! end of its line or the file). Tokenization is lexical: there is no parsing, no semantic
//! analysis and no cross-line state other than Markdown fenced code blocks.
//!
//! # Supported languages and what is highlighted
//!
//! | Language | Highlights |
//! |---|---|
//! | [`Language::Rust`] | Keywords, primitive types and `Self` (as [`TokenKind::Type`]), `true`/`false`, numbers (decimal, hex, octal, binary, floats, type suffixes), normal/byte/C strings with escapes, raw strings (`r"..."`, `r#"..."#`, `br#"..."#`), char/byte-char literals, lifetimes (as punctuation + identifier), line comments and nested block comments, identifiers, function names before `(`, punctuation and operators. |
//! | [`Language::JavaScript`], [`Language::TypeScript`] | Keywords, TypeScript type keywords, `true`/`false`/`null`, `undefined`/`NaN`/`Infinity` (as constant), numbers (including hex/octal/binary, exponents and `n` suffixes), single/double-quoted strings, template literals and regex literals (as [`TokenKind::String`] when the regex heuristic recognizes a literal), line/block comments and shebangs, identifiers, function names before `(`, punctuation and operators. |
//! | [`Language::Json`] | Object keys (as [`TokenKind::Property`]), string values, numbers, `true`/`false`, `null`, punctuation; other characters become plain text. |
//! | [`Language::Toml`] | Table headers and keys (as [`TokenKind::Property`]), bare/dotted/quoted keys, basic and literal strings (single- and multi-line), numbers and date/time tokens, `true`/`false`, `inf`/`nan`, arrays, inline tables, comments, punctuation. |
//! | [`Language::Markdown`] | ATX headings, fenced code blocks (as [`TokenKind::CodeBlock`]), blockquote markers, list markers, inline code, strong/emphasis, inline links and images, escapes; everything else is plain text. |
//! | [`Language::PlainText`] | One [`TokenKind::Text`] span. |
//!
//! # Known limitations
//!
//! * **JavaScript/TypeScript**: regex-vs-division is decided by a context heuristic
//!   (regex literals are allowed after operators, opening brackets, `,`, `;`, `:` and most
//!   keywords, and disallowed after values and `)`/`]`). Template literal `${...}`
//!   interpolations are highlighted as part of the string, not as code. JSX/TSX tags,
//!   TypeScript generics and type annotations get only generic token treatment. JSX files
//!   should be treated as best-effort.
//! * **Rust**: doc comments are ordinary comments, attributes/macros are generic tokens,
//!   and no distinction is made between a function declaration and a call. Generic
//!   turbofish types are not identified.
//! * **JSON**: comments and trailing commas are not supported (the tokenizer is for
//!   standard JSON). Numbers are validated against the JSON grammar; malformed ones fall
//!   back to plain text.
//! * **TOML**: tokenization is lexical only; date/time literals are grouped into a single
//!   [`TokenKind::Number`] token but not validated, and malformed constructs are tolerated
//!   rather than diagnosed. Inline tables with a newline are not treated specially.
//! * **Markdown**: a simplified subset. ATX headings only (no setext), fenced code blocks
//!   only (no indented blocks), no nested block parsing (a heading inside a blockquote is
//!   plain inline text), no reference links or autolinks, no HTML, no tables, no task-list
//!   checkbox highlight. Emphasis uses simple same-line delimiter matching rather than
//!   full CommonMark flanking rules; content inside a heading or strong/emphasis span is
//!   not highlighted further.
//! * Tokenization runs from the start of the document; there is no incremental or
//!   line-range API yet.

use std::ops::Range;

use crate::language::Language;

mod code;
mod json;
mod markdown;
mod toml;

/// The kind of a highlighted span. A UI maps each kind to a colour/style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// A language keyword (control flow, declarations, modifiers, ...).
    Keyword,
    /// A type name known to the tokenizer (Rust primitives and `Self`; TypeScript type
    /// keywords).
    Type,
    /// An identifier immediately followed by `(`, which usually denotes a function call
    /// or definition.
    Function,
    /// Any other identifier.
    Identifier,
    /// A built-in named constant such as JavaScript's `undefined`, `NaN` or `Infinity`.
    Constant,
    /// A numeric (or, in TOML, date/time) literal.
    Number,
    /// A string, character, template, regex or TOML string literal.
    String,
    /// A line or block comment.
    Comment,
    /// A structural punctuation character (`( ) [ ] { } ; , . :` in code; `,`, `=`, etc.
    /// in data formats; brackets in Markdown).
    Punctuation,
    /// An operator or operator run (`+`, `->`, `&&`, `=`, ...).
    Operator,
    /// `true` or `false`.
    Boolean,
    /// `null` (JSON and JavaScript/TypeScript).
    Null,
    /// An object/table key (JSON keys, TOML keys).
    Property,
    /// Whitespace, including line terminators.
    Whitespace,
    /// Plain, unstyled text: Markdown prose, unknown characters, unclassifiable input.
    Text,
    /// A Markdown ATX heading line (including its `#` markers).
    Heading,
    /// A Markdown emphasis span (including delimiters).
    Emphasis,
    /// A Markdown strong span (including delimiters).
    Strong,
    /// A Markdown inline code span (including backticks).
    Code,
    /// A Markdown fenced code block (fence lines, info string and content).
    CodeBlock,
    /// A Markdown inline link or image (the whole `[text](url)` / `![alt](url)`).
    Link,
    /// A Markdown list marker (`-`, `*`, `+`, `1.`, `1)`).
    ListMarker,
    /// A Markdown blockquote marker (`>`, including one following space).
    Quote,
}

impl TokenKind {
    /// A stable, lowercase name for diagnostics and style-map keys.
    pub const fn name(self) -> &'static str {
        match self {
            TokenKind::Keyword => "keyword",
            TokenKind::Type => "type",
            TokenKind::Function => "function",
            TokenKind::Identifier => "identifier",
            TokenKind::Constant => "constant",
            TokenKind::Number => "number",
            TokenKind::String => "string",
            TokenKind::Comment => "comment",
            TokenKind::Punctuation => "punctuation",
            TokenKind::Operator => "operator",
            TokenKind::Boolean => "boolean",
            TokenKind::Null => "null",
            TokenKind::Property => "property",
            TokenKind::Whitespace => "whitespace",
            TokenKind::Text => "text",
            TokenKind::Heading => "heading",
            TokenKind::Emphasis => "emphasis",
            TokenKind::Strong => "strong",
            TokenKind::Code => "code",
            TokenKind::CodeBlock => "code-block",
            TokenKind::Link => "link",
            TokenKind::ListMarker => "list-marker",
            TokenKind::Quote => "quote",
        }
    }

    /// Whether this is a comment span.
    pub const fn is_comment(self) -> bool {
        matches!(self, TokenKind::Comment)
    }

    /// Whether this is whitespace or a comment (typically skipped when styling).
    pub const fn is_trivia(self) -> bool {
        matches!(self, TokenKind::Whitespace | TokenKind::Comment)
    }
}

/// A highlighted range: a kind and a half-open byte range into the source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// The kind of token.
    pub kind: TokenKind,
    /// Byte range into the original text. Never empty.
    pub range: Range<usize>,
}

impl HighlightSpan {
    /// Creates a span.
    pub fn new(kind: TokenKind, range: Range<usize>) -> Self {
        HighlightSpan { kind, range }
    }

    /// The source text covered by this span.
    ///
    /// # Panics
    ///
    /// Panics if `range` is not a valid range of `source`; spans returned by
    /// [`highlight`] always are.
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.range.clone()]
    }

    /// Length of the span in bytes.
    pub fn len(&self) -> usize {
        self.range.end.saturating_sub(self.range.start)
    }

    /// Whether the span is empty. Spans returned by [`highlight`] are never empty.
    pub fn is_empty(&self) -> bool {
        self.range.start >= self.range.end
    }
}

/// Highlights `text` as `language`.
///
/// The returned spans are sorted, non-overlapping, non-empty, cover every byte of `text`
/// exactly once, and adjacent spans of the same kind are merged. `highlight("", lang)`
/// returns an empty vector for every language.
///
/// ```
/// use realwor_editor::{highlight, Language, TokenKind};
///
/// let text = "let x = 42; // answer";
/// let spans = highlight(text, Language::Rust);
/// let kinds: Vec<TokenKind> = spans.iter().map(|span| span.kind).collect();
/// assert!(kinds.contains(&TokenKind::Keyword));
/// assert!(kinds.contains(&TokenKind::Comment));
/// let number = spans.iter().find(|span| span.kind == TokenKind::Number).unwrap();
/// assert_eq!(number.text(text), "42");
/// let comment = spans.iter().find(|span| span.kind == TokenKind::Comment).unwrap();
/// assert_eq!(comment.text(text), "// answer");
/// ```
pub fn highlight(text: &str, language: Language) -> Vec<HighlightSpan> {
    if text.is_empty() {
        return Vec::new();
    }
    let spans = match language {
        Language::PlainText => vec![HighlightSpan::new(TokenKind::Text, 0..text.len())],
        Language::Rust => code::lex_rust(text),
        Language::JavaScript => code::lex_js(text, false),
        Language::TypeScript => code::lex_js(text, true),
        Language::Json => json::lex_json(text),
        Language::Toml => toml::lex_toml(text),
        Language::Markdown => markdown::lex_markdown(text),
    };
    debug_assert!(
        spans_partition(text, &spans),
        "highlight spans must partition the input"
    );
    spans
}

/// Checks that `spans` exactly cover `text`, are sorted, non-empty and merged. Debug-only
/// invariant check used by [`highlight`] and the test-suite.
fn spans_partition(text: &str, spans: &[HighlightSpan]) -> bool {
    let mut position = 0usize;
    let mut previous_kind: Option<TokenKind> = None;
    for span in spans {
        if span.range.start != position || span.range.end <= span.range.start {
            return false;
        }
        if span.range.end > text.len() {
            return false;
        }
        if previous_kind == Some(span.kind) {
            return false;
        }
        if !text.is_char_boundary(span.range.start) || !text.is_char_boundary(span.range.end) {
            return false;
        }
        position = span.range.end;
        previous_kind = Some(span.kind);
    }
    position == text.len()
}

/// Appends a span, merging it with the previous span when both have the same kind and are
/// adjacent. Empty ranges are ignored.
fn push_span(spans: &mut Vec<HighlightSpan>, kind: TokenKind, range: Range<usize>) {
    if range.start >= range.end {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.kind == kind && last.range.end == range.start {
            last.range.end = range.end;
            return;
        }
    }
    spans.push(HighlightSpan::new(kind, range));
}

/// Consumes a run of whitespace characters starting at `pos` and returns its end.
fn scan_whitespace(text: &str, pos: usize) -> usize {
    let mut end = pos;
    for ch in text[pos..].chars() {
        if ch.is_whitespace() {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// End of the line comment starting at `pos`: up to (but not including) the line break.
/// For CRLF the `\r` is left for the whitespace span; a lone `\r` is treated as content.
fn line_comment_end(text: &str, pos: usize) -> usize {
    match text[pos..].find('\n') {
        Some(relative) => {
            let end = pos + relative;
            if end > pos && text.as_bytes()[end - 1] == b'\r' {
                end - 1
            } else {
                end
            }
        }
        None => text.len(),
    }
}

/// Scans a `/* ... */` comment starting at `pos`.
///
/// When `nested` is true (Rust), `/*` inside the comment increases the nesting depth.
/// Returns the end offset after the closing `*/`, or `text.len()` when unterminated.
fn scan_block_comment(text: &str, pos: usize, nested: bool) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = pos + 2;
    let mut depth = 1usize;
    while i < len {
        if nested && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            depth += 1;
            i += 2;
        } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    len
}

/// Scans a quoted literal whose opening quote is at `quote_pos`.
///
/// Backslash escapes the next character (including a line continuation `\` + CRLF).
/// `quote` is the quote byte (`"`, `'` or `` ` ``). When `allow_newline` is false the
/// literal ends before an unescaped line break (an unterminated single-line literal), so
/// the highlight does not swallow the remainder of the file. Always returns an offset
/// greater than `quote_pos`, at most `text.len()`.
fn scan_quoted(text: &str, quote_pos: usize, quote: u8, allow_newline: bool) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = quote_pos + 1;
    while i < len {
        let byte = bytes[i];
        if byte == b'\\' {
            i += 1;
            if i < len {
                let ch = text[i..].chars().next().expect("i is on a char boundary");
                i += ch.len_utf8();
                if ch == '\r' && i < len && bytes[i] == b'\n' {
                    i += 1;
                }
            }
            continue;
        }
        if byte == quote {
            return i + 1;
        }
        if !allow_newline {
            if byte == b'\n' {
                return i;
            }
            if byte == b'\r' && i + 1 < len && bytes[i + 1] == b'\n' {
                return i;
            }
        }
        if byte < 0x80 {
            i += 1;
        } else {
            let ch = text[i..].chars().next().expect("i is on a char boundary");
            i += ch.len_utf8();
        }
    }
    len
}

/// Whether `ch` can start an identifier.
fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

/// Whether `ch` can continue an identifier.
fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

/// Scans an identifier starting at `pos`. `pos` must point at a valid identifier start
/// (or `$` when `allow_dollar` is true). Always returns an offset greater than `pos`.
fn scan_identifier(text: &str, pos: usize, allow_dollar: bool) -> usize {
    let mut end = pos;
    for (offset, ch) in text[pos..].char_indices() {
        let allowed = if offset == 0 {
            is_ident_start(ch) || (allow_dollar && ch == '$')
        } else {
            is_ident_continue(ch) || (allow_dollar && ch == '$')
        };
        if !allowed {
            break;
        }
        end = pos + offset + ch.len_utf8();
    }
    end
}

/// Consumes suffix characters (letters, digits, `_`) after a numeric literal, covering
/// Rust type suffixes such as `u32`/`f64` and JavaScript BigInt's `n`.
fn consume_number_suffix(text: &str, mut i: usize) -> usize {
    while i < text.len() {
        let ch = text[i..].chars().next().expect("i is on a char boundary");
        if ch.is_alphanumeric() || ch == '_' {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    i
}

/// Scans a Rust/JavaScript-style numeric literal starting at `pos`.
///
/// Supports `0x`/`0o`/`0b` prefixes, decimal digits with `_` separators, a fractional part
/// (only when a digit follows the `.`, so `1..2` and `1.method()` are not swallowed),
/// exponents with an optional sign, and a trailing suffix consumed by
/// [`consume_number_suffix`]. A leading-dot literal such as `.5` is handled when the
/// caller invokes this with `pos` at the dot. Always advances past `pos`.
fn scan_number(text: &str, pos: usize) -> usize {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = pos;
    if i < len && bytes[i] == b'0' && i + 1 < len {
        match bytes[i + 1] {
            b'x' | b'X' => {
                i += 2;
                while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
                return consume_number_suffix(text, i);
            }
            b'o' | b'O' => {
                i += 2;
                while i < len && (matches!(bytes[i], b'0'..=b'7') || bytes[i] == b'_') {
                    i += 1;
                }
                return consume_number_suffix(text, i);
            }
            b'b' | b'B' => {
                i += 2;
                while i < len && (bytes[i] == b'0' || bytes[i] == b'1' || bytes[i] == b'_') {
                    i += 1;
                }
                return consume_number_suffix(text, i);
            }
            _ => {}
        }
    }
    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
        i += 1;
    }
    if i < len && bytes[i] == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
    }
    if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut lookahead = i + 1;
        if lookahead < len && (bytes[lookahead] == b'+' || bytes[lookahead] == b'-') {
            lookahead += 1;
        }
        if lookahead < len && bytes[lookahead].is_ascii_digit() {
            i = lookahead + 1;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
    }
    consume_number_suffix(text, i)
}

/// Whether `ch` is structural punctuation in code-style languages.
fn is_code_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '(' | ')' | '[' | ']' | '{' | '}' | ';' | ',' | '.' | ':'
    )
}

/// Whether `ch` is part of an operator run in code-style languages.
fn is_code_operator(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-'
            | '*'
            | '/'
            | '%'
            | '='
            | '!'
            | '<'
            | '>'
            | '&'
            | '|'
            | '^'
            | '~'
            | '?'
            | '@'
            | '#'
            | '$'
    )
}
