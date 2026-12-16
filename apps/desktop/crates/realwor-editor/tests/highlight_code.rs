//! Integration tests for the Rust / JavaScript / TypeScript highlighters and the
//! highlight span invariants.

use realwor_editor::{highlight, HighlightSpan, Language, TokenKind};

fn kinds_in<'a>(text: &'a str, spans: &'a [HighlightSpan], kind: TokenKind) -> Vec<&'a str> {
    spans
        .iter()
        .filter(|span| span.kind == kind)
        .map(|span| span.text(text))
        .collect()
}

fn span_with<'a>(
    text: &'a str,
    spans: &'a [HighlightSpan],
    expected: &str,
) -> Option<&'a HighlightSpan> {
    spans.iter().find(|span| span.text(text) == expected)
}

/// Asserts the public contract of [`highlight`]: spans are sorted, non-empty, merged and
/// cover the whole input.
fn assert_coverage(text: &str, spans: &[HighlightSpan]) {
    let mut position = 0usize;
    let mut previous: Option<TokenKind> = None;
    for span in spans {
        assert_eq!(span.range.start, position, "gap or overlap in {text:?}");
        assert!(span.range.end > span.range.start, "empty span in {text:?}");
        assert!(text.is_char_boundary(span.range.start));
        assert!(text.is_char_boundary(span.range.end));
        assert_ne!(
            previous,
            Some(span.kind),
            "adjacent same-kind spans must be merged in {text:?}"
        );
        position = span.range.end;
        previous = Some(span.kind);
    }
    assert_eq!(position, text.len(), "spans must cover all of {text:?}");
}

#[test]
fn token_kind_and_span_helpers() {
    assert_eq!(TokenKind::Keyword.name(), "keyword");
    assert_eq!(TokenKind::CodeBlock.name(), "code-block");
    assert_eq!(TokenKind::ListMarker.name(), "list-marker");
    assert!(TokenKind::Comment.is_comment());
    assert!(TokenKind::Comment.is_trivia());
    assert!(TokenKind::Whitespace.is_trivia());
    assert!(!TokenKind::String.is_trivia());
    assert!(!TokenKind::String.is_comment());

    let text = "let x = 1;";
    let spans = highlight(text, Language::Rust);
    let first = spans.first().unwrap();
    assert_eq!(first.text(text), "let");
    assert_eq!(first.len(), 3);
    assert!(!first.is_empty());
    assert_eq!(*first, HighlightSpan::new(TokenKind::Keyword, 0..3));

    assert!(highlight("", Language::Rust).is_empty());
    assert!(highlight("", Language::Markdown).is_empty());
    let plain = highlight("abc", Language::PlainText);
    assert_eq!(plain, vec![HighlightSpan::new(TokenKind::Text, 0..3)]);
}

#[test]
fn rust_keywords_types_functions_and_numbers() {
    let src =
        "pub fn sum(xs: &[i32]) -> i64 { let mut total = 0x1f; total += 1_000; total as i64 }";
    let spans = highlight(src, Language::Rust);

    for keyword in ["pub", "fn", "let", "mut", "as"] {
        assert_eq!(
            span_with(src, &spans, keyword).unwrap().kind,
            TokenKind::Keyword,
            "keyword {keyword}"
        );
    }
    for ty in ["i32", "i64"] {
        assert_eq!(
            span_with(src, &spans, ty).unwrap().kind,
            TokenKind::Type,
            "type {ty}"
        );
    }
    assert_eq!(
        span_with(src, &spans, "sum").unwrap().kind,
        TokenKind::Function
    );
    assert_eq!(
        span_with(src, &spans, "xs").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "total").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec!["0x1f", "1_000"]
    );
    assert_eq!(
        span_with(src, &spans, "->").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "+=").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "=").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "&").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, ":").unwrap().kind,
        TokenKind::Punctuation
    );

    assert_coverage(src, &spans);
}

#[test]
fn rust_booleans_and_self_type() {
    let src = "let ok = true; let no = false; let nothing = None; let this: Self = Self;";
    let spans = highlight(src, Language::Rust);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Boolean),
        vec!["true", "false"]
    );
    assert_eq!(
        span_with(src, &spans, "None").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "Self").unwrap().kind,
        TokenKind::Type
    );
    let selfs: Vec<TokenKind> = spans
        .iter()
        .filter(|span| span.text(src) == "Self")
        .map(|span| span.kind)
        .collect();
    assert_eq!(selfs, vec![TokenKind::Type, TokenKind::Type]);
    assert_coverage(src, &spans);
}

#[test]
fn rust_number_forms_do_not_swallow_ranges_or_methods() {
    let src = "let a = 0b1010; let b = 0o17; let c = 1.5e-3; let d = 1_000u32; let range = 1..=2; let n = 1.foo();";
    let spans = highlight(src, Language::Rust);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec!["0b1010", "0o17", "1.5e-3", "1_000u32", "1", "2", "1"]
    );
    // The range operator is not part of the numbers.
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "=" && span.kind == TokenKind::Operator));
    // `1.foo` leaves a separate punctuation dot and a function identifier.
    assert_eq!(
        span_with(src, &spans, "foo").unwrap().kind,
        TokenKind::Function
    );
    assert_coverage(src, &spans);
}

#[test]
fn rust_strings_escapes_raw_strings_and_byte_strings() {
    let src = r##"let s = "a\"b\\c"; let ch = '\''; let raw = r#"x"y"#; let byte = b"ok";"##;
    let spans = highlight(src, Language::Rust);
    let expected = vec![r#""a\"b\\c""#, r"'\''", r##"r#"x"y"#"##, r#"b"ok""#];
    assert_eq!(kinds_in(src, &spans, TokenKind::String), expected);
    assert_eq!(
        span_with(src, &spans, "let").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "raw").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "byte").unwrap().kind,
        TokenKind::Identifier
    );
    // Escaped quotes and backslashes do not terminate the string early: the remainder of
    // the line is still tokenized as code.
    assert!(spans
        .iter()
        .any(|span| span.text(src) == ";" && span.kind == TokenKind::Punctuation));
    assert_coverage(src, &spans);

    // An unterminated string runs to the end of the input without panicking.
    let broken = "let s = \"never closed";
    let spans = highlight(broken, Language::Rust);
    assert_eq!(
        kinds_in(broken, &spans, TokenKind::String),
        vec!["\"never closed"]
    );
    assert_coverage(broken, &spans);
}

#[test]
fn rust_char_literals_versus_lifetimes_and_labels() {
    let src = "fn f<'a>(x: &'a str) -> char { 'outer: loop { break 'outer; } 'x' }";
    let spans = highlight(src, Language::Rust);
    // Only `'x'` is a char literal; the lifetimes and labels are punctuation + identifier.
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["'x'"]);
    assert!(span_with(src, &spans, "'a").is_none());
    let punctuation = kinds_in(src, &spans, TokenKind::Punctuation);
    assert!(punctuation.contains(&"'"));
    assert_eq!(
        span_with(src, &spans, "a").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "outer").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "loop").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "break").unwrap().kind,
        TokenKind::Keyword
    );
    // `'a str` makes `str` a primitive type, not an identifier.
    assert_eq!(span_with(src, &spans, "str").unwrap().kind, TokenKind::Type);
    assert_eq!(
        span_with(src, &spans, "char").unwrap().kind,
        TokenKind::Type
    );
    // `f` is followed by `<`, not `(`, so it is not classified as a function.
    assert_eq!(
        span_with(src, &spans, "f").unwrap().kind,
        TokenKind::Identifier
    );
    assert_coverage(src, &spans);
}

#[test]
fn rust_line_and_nested_block_comments() {
    let src = "// line\n/* outer /* inner */ still */ let x = 1; /// doc";
    let spans = highlight(src, Language::Rust);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Comment),
        vec!["// line", "/* outer /* inner */ still */", "/// doc"]
    );
    // Code after the nested block comment is still tokenized.
    assert_eq!(
        span_with(src, &spans, "let").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "x").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(span_with(src, &spans, "1").unwrap().kind, TokenKind::Number);
    assert_coverage(src, &spans);

    // Unterminated block comment runs to the end.
    let broken = "let a = 1; /* never closed /* still open";
    let spans = highlight(broken, Language::Rust);
    assert_eq!(
        kinds_in(broken, &spans, TokenKind::Comment),
        vec!["/* never closed /* still open"]
    );
    assert_coverage(broken, &spans);
}

#[test]
fn javascript_keywords_strings_comments_and_functions() {
    let src = "const add = (a, b) => a + b; // sum\nlet s = \"hi\\n\"; let t = 'x'; console.log(add(1, 2));";
    let spans = highlight(src, Language::JavaScript);

    for keyword in ["const", "let"] {
        assert_eq!(
            span_with(src, &spans, keyword).unwrap().kind,
            TokenKind::Keyword,
            "keyword {keyword}"
        );
    }
    assert_eq!(
        span_with(src, &spans, "=>").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "// sum").unwrap().kind,
        TokenKind::Comment
    );
    assert_eq!(
        span_with(src, &spans, "console").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "log").unwrap().kind,
        TokenKind::Function
    );
    assert_eq!(
        span_with(src, &spans, "a").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(src, &spans, "b").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(kinds_in(src, &spans, TokenKind::Number), vec!["1", "2"]);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::String),
        vec!["\"hi\\n\"", "'x'"]
    );

    // The same identifier is an Identifier when defined and a Function when called.
    let add_kinds: Vec<TokenKind> = spans
        .iter()
        .filter(|span| span.text(src) == "add")
        .map(|span| span.kind)
        .collect();
    assert_eq!(add_kinds, vec![TokenKind::Identifier, TokenKind::Function]);
    assert_coverage(src, &spans);
}

#[test]
fn javascript_block_comments_are_not_nested_but_rust_ones_are() {
    let src = "/* a /* b */ let x = 1;";
    let js = highlight(src, Language::JavaScript);
    assert_eq!(kinds_in(src, &js, TokenKind::Comment), vec!["/* a /* b */"]);
    assert_eq!(span_with(src, &js, "let").unwrap().kind, TokenKind::Keyword);
    assert_eq!(
        span_with(src, &js, "x").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(span_with(src, &js, "1").unwrap().kind, TokenKind::Number);
    assert_coverage(src, &js);

    // Rust nests, so the whole input is one comment.
    let rust = highlight(src, Language::Rust);
    assert_eq!(kinds_in(src, &rust, TokenKind::Comment), vec![src]);
    assert_coverage(src, &rust);
}

#[test]
fn javascript_literals_booleans_and_null() {
    let src = "if (x === null || x === undefined) return true; else return false;";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(
        span_with(src, &spans, "if").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "return").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "else").unwrap().kind,
        TokenKind::Keyword
    );
    assert_eq!(
        span_with(src, &spans, "null").unwrap().kind,
        TokenKind::Null
    );
    assert_eq!(
        span_with(src, &spans, "undefined").unwrap().kind,
        TokenKind::Constant
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Boolean),
        vec!["true", "false"]
    );
    assert_eq!(
        span_with(src, &spans, "===").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "||").unwrap().kind,
        TokenKind::Operator
    );
    assert_coverage(src, &spans);
}

#[test]
fn javascript_templates_regex_and_division() {
    // Template literal spanning a line break.
    let src = "const t = `line1\nline2`;";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::String),
        vec!["`line1\nline2`"]
    );
    assert_coverage(src, &spans);

    // A regex in expression position (after `=`) is a regex, not division.
    let src = "const re = /ab+c/gi;";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["/ab+c/gi"]);
    assert_coverage(src, &spans);

    // After a value, `/` is division.
    let src = "const q = total / count / 2;";
    let spans = highlight(src, Language::JavaScript);
    assert!(kinds_in(src, &spans, TokenKind::String).is_empty());
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Operator),
        vec!["=", "/", "/"]
    );
    assert_coverage(src, &spans);

    // After the `return` keyword a regex is allowed again.
    let src = "return /ab/.test(s);";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["/ab/"]);
    assert_eq!(
        span_with(src, &spans, "test").unwrap().kind,
        TokenKind::Function
    );
    assert_coverage(src, &spans);

    // Escaped slashes inside a regex do not end it.
    let src = "const re = /a\\/b/;";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["/a\\/b/"]);
    assert_coverage(src, &spans);

    // A slash inside a character class does not end the regex either.
    let src = "const re = /[a-z/]+/;";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["/[a-z/]+/"]);
    assert_coverage(src, &spans);

    // Division with no regex-looking operand.
    let src = "const x = a / b; const y = 10 / 2;";
    let spans = highlight(src, Language::JavaScript);
    assert!(kinds_in(src, &spans, TokenKind::String).is_empty());
    assert_eq!(kinds_in(src, &spans, TokenKind::Number), vec!["10", "2"]);
    assert_coverage(src, &spans);
}

#[test]
fn javascript_leading_dot_numbers_and_bigint() {
    let src = "const x = .5 + 1n + 0xFF; const s = 1..toString();";
    let spans = highlight(src, Language::JavaScript);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec![".5", "1n", "0xFF", "1"]
    );
    assert_eq!(
        span_with(src, &spans, "toString").unwrap().kind,
        TokenKind::Function
    );
    assert_coverage(src, &spans);
}

#[test]
fn typescript_keywords_and_type_keywords() {
    let src = "interface User { readonly id: number; name?: string; }\nfunction greet(user: User): boolean { return user.name !== undefined; }";
    let spans = highlight(src, Language::TypeScript);
    for keyword in ["interface", "readonly", "function", "return"] {
        assert_eq!(
            span_with(src, &spans, keyword).unwrap().kind,
            TokenKind::Keyword,
            "keyword {keyword}"
        );
    }
    for ty in ["number", "string", "boolean"] {
        assert_eq!(
            span_with(src, &spans, ty).unwrap().kind,
            TokenKind::Type,
            "type {ty}"
        );
    }
    assert_eq!(
        span_with(src, &spans, "greet").unwrap().kind,
        TokenKind::Function
    );
    assert_eq!(
        span_with(src, &spans, "undefined").unwrap().kind,
        TokenKind::Constant
    );
    assert_eq!(
        span_with(src, &spans, "!==").unwrap().kind,
        TokenKind::Operator
    );
    assert_eq!(
        span_with(src, &spans, "?").unwrap().kind,
        TokenKind::Operator
    );
    // `User` is a user-defined type name and stays an identifier.
    let users: Vec<TokenKind> = spans
        .iter()
        .filter(|span| span.text(src) == "User")
        .map(|span| span.kind)
        .collect();
    assert_eq!(users, vec![TokenKind::Identifier, TokenKind::Identifier]);
    assert_coverage(src, &spans);

    // The same words are ordinary identifiers in JavaScript.
    let js_src = "const number = 1; interface Foo {}";
    let js = highlight(js_src, Language::JavaScript);
    assert_eq!(
        span_with(js_src, &js, "number").unwrap().kind,
        TokenKind::Identifier
    );
    assert_eq!(
        span_with(js_src, &js, "interface").unwrap().kind,
        TokenKind::Identifier
    );
    assert_coverage(js_src, &js);
}

#[test]
fn code_highlighters_handle_unterminated_input_without_panicking() {
    let cases: &[(&str, Language)] = &[
        ("let s = \"unterminated", Language::Rust),
        ("let c = 'a", Language::Rust),
        ("/* never closed", Language::Rust),
        ("fn f() { let x = r#\"open raw string", Language::Rust),
        ("const s = 'unterminated\nnext line", Language::JavaScript),
        ("/* never closed", Language::JavaScript),
        ("const t = `open", Language::JavaScript),
        ("const r = /never closed\nnext", Language::JavaScript),
        ("const r = /[unclosed class", Language::JavaScript),
        ("let s = \"a\\", Language::Rust),
    ];
    for (source, language) in cases {
        let spans = highlight(source, *language);
        assert_coverage(source, &spans);
    }
}

#[test]
fn code_spans_cover_unicode_and_whitespace() {
    let sources: &[(&str, Language)] = &[
        ("fn main() { let s = \"é😀\"; /* c */ }\n", Language::Rust),
        ("const x = `é😀 ${y}`; // c\n", Language::JavaScript),
        ("type T = { a: number }; /* c */\n", Language::TypeScript),
        ("", Language::Rust),
        ("   \n\t\n", Language::JavaScript),
        ("const s = 'é😀';", Language::JavaScript),
    ];
    for (source, language) in sources {
        let spans = highlight(source, *language);
        assert_coverage(source, &spans);
        // Every span text slices validly and the concatenation equals the input.
        let joined: String = spans.iter().map(|span| span.text(source)).collect();
        assert_eq!(joined, *source);
    }
}
