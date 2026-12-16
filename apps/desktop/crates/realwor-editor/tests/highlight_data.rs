//! Integration tests for the JSON, TOML and Markdown highlighters.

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

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

#[test]
fn json_keys_values_and_literals() {
    let src = r#"{"name": "realwor", "count": 42, "ok": true, "missing": null, "items": [1, -2.5e3, false]}"#;
    let spans = highlight(src, Language::Json);

    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec![
            "\"name\"",
            "\"count\"",
            "\"ok\"",
            "\"missing\"",
            "\"items\""
        ]
    );
    assert_eq!(
        span_with(src, &spans, "\"realwor\"").unwrap().kind,
        TokenKind::String
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec!["42", "1", "-2.5e3"]
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Boolean),
        vec!["true", "false"]
    );
    assert_eq!(
        span_with(src, &spans, "null").unwrap().kind,
        TokenKind::Null
    );
    // Structural punctuation (adjacent punctuation may be merged into one span).
    let punctuation: String = spans
        .iter()
        .filter(|span| span.kind == TokenKind::Punctuation)
        .map(|span| span.text(src))
        .collect();
    for token in ['{', '}', '[', ']', ':', ','] {
        assert!(punctuation.contains(token), "missing punctuation {token}");
    }
    assert_coverage(src, &spans);
}

#[test]
fn json_strings_with_escapes_and_unicode() {
    let src = r#"{"path": "C:\\temp\\\"quoted\\\"", "emoji": "😀", "nl": "a\nb"}"#;
    let spans = highlight(src, Language::Json);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec!["\"path\"", "\"emoji\"", "\"nl\""]
    );
    let strings = kinds_in(src, &spans, TokenKind::String);
    assert_eq!(strings.len(), 3);
    // The whole escaped literal (including its escaped quotes and backslashes) is one
    // String token.
    assert_eq!(strings[0], r#""C:\\temp\\\"quoted\\\"""#);
    assert_eq!(strings[1], "\"😀\"");
    assert_eq!(strings[2], "\"a\\nb\"");
    // The escaped quote did not end the string: the keys after it are still recognized.
    assert_eq!(span_with(src, &spans, "null"), None);
    assert_coverage(src, &spans);
}

#[test]
fn json_numbers_follow_the_json_grammar() {
    let src = "{\"a\": 0, \"b\": 10, \"c\": -3.25, \"d\": 1e10, \"e\": 2E-3, \"f\": [0.5]}";
    let spans = highlight(src, Language::Json);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec!["0", "10", "-3.25", "1e10", "2E-3", "0.5"]
    );
    assert_coverage(src, &spans);

    // Malformed numbers degrade to plain-text characters instead of being highlighted.
    let broken = "{\"a\": -x, \"b\": 1., \"c\": 1e}";
    let spans = highlight(broken, Language::Json);
    assert!(kinds_in(broken, &spans, TokenKind::Number).is_empty());
    assert!(spans.iter().any(|span| span.kind == TokenKind::Text));
    assert_coverage(broken, &spans);

    // `truex` is not the literal `true`.
    let broken = "{\"a\": truex}";
    let spans = highlight(broken, Language::Json);
    assert!(kinds_in(broken, &spans, TokenKind::Boolean).is_empty());
    assert_coverage(broken, &spans);
}

#[test]
fn json_unterminated_strings_and_stray_characters() {
    let src = "{\"a\": \"oops}";
    let spans = highlight(src, Language::Json);
    assert_eq!(
        span_with(src, &spans, "\"a\"").unwrap().kind,
        TokenKind::Property
    );
    assert_eq!(
        span_with(src, &spans, "\"oops}").unwrap().kind,
        TokenKind::String
    );
    assert_coverage(src, &spans);

    // Unknown literal words and random characters become text and remain covered.
    let src = "{\"a\": nope, \"b\": @}";
    let spans = highlight(src, Language::Json);
    assert!(kinds_in(src, &spans, TokenKind::Property).contains(&"\"a\""));
    assert_eq!(
        span_with(src, &spans, "\"b\"").unwrap().kind,
        TokenKind::Property
    );
    assert_coverage(src, &spans);

    // An empty object and an empty array.
    for src in ["{}", "[]", "{}"] {
        let spans = highlight(src, Language::Json);
        assert!(spans.iter().all(|span| span.kind == TokenKind::Punctuation));
        assert_coverage(src, &spans);
    }
}

// ---------------------------------------------------------------------------
// TOML
// ---------------------------------------------------------------------------

#[test]
fn toml_tables_keys_and_strings() {
    let src = "# config\n[server]\nhost = \"localhost\"\nport = 8080\n[database.primary]\nurl = 'postgres://localhost/db'\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(kinds_in(src, &spans, TokenKind::Comment), vec!["# config"]);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec!["server", "host", "port", "database", "primary", "url"]
    );
    assert_eq!(
        span_with(src, &spans, "\"localhost\"").unwrap().kind,
        TokenKind::String
    );
    assert_eq!(
        span_with(src, &spans, "'postgres://localhost/db'")
            .unwrap()
            .kind,
        TokenKind::String
    );
    assert_eq!(
        span_with(src, &spans, "8080").unwrap().kind,
        TokenKind::Number
    );
    assert_eq!(
        span_with(src, &spans, "[").unwrap().kind,
        TokenKind::Punctuation
    );
    assert_eq!(
        span_with(src, &spans, "]").unwrap().kind,
        TokenKind::Punctuation
    );
    assert_eq!(
        span_with(src, &spans, "=").unwrap().kind,
        TokenKind::Punctuation
    );
    assert_coverage(src, &spans);
}

#[test]
fn toml_values_numbers_booleans_arrays_and_inline_tables() {
    let src = "enabled = true\nratio = 1_000.5\ncreated = 1979-05-27T07:32:00Z\nlimits = [1, 2, 3]\npoint = { x = 10, y = -2 }\nspecial = inf\nempty = {}\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec!["enabled", "ratio", "created", "limits", "point", "x", "y", "special", "empty"]
    );
    assert_eq!(kinds_in(src, &spans, TokenKind::Boolean), vec!["true"]);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec![
            "1_000.5",
            "1979-05-27T07:32:00Z",
            "1",
            "2",
            "3",
            "10",
            "-2",
            "inf"
        ]
    );
    assert_coverage(src, &spans);

    // Nested containers and inline tables inside arrays.
    let src = "data = [{ name = \"a\", tags = [1, 2] }, { name = \"b\", tags = [] }]\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec!["data", "name", "tags", "name", "tags"]
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::String),
        vec!["\"a\"", "\"b\""]
    );
    assert_eq!(kinds_in(src, &spans, TokenKind::Number), vec!["1", "2"]);
    assert_coverage(src, &spans);

    // `nan` and signed infinity.
    let src = "a = nan\nb = +inf\nc = -inf\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Number),
        vec!["nan", "+inf", "-inf"]
    );
    assert_coverage(src, &spans);
}

#[test]
fn toml_multiline_strings_and_comments() {
    let src = "desc = \"\"\"\nline one\nline two\n\"\"\"\nraw = '''\nno \\escapes\n'''\n# trailing comment\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::String),
        vec![
            "\"\"\"\nline one\nline two\n\"\"\"",
            "'''\nno \\escapes\n'''"
        ]
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Comment),
        vec!["# trailing comment"]
    );
    assert_eq!(
        span_with(src, &spans, "desc").unwrap().kind,
        TokenKind::Property
    );
    assert_eq!(
        span_with(src, &spans, "raw").unwrap().kind,
        TokenKind::Property
    );
    assert_coverage(src, &spans);

    // `#` inside a string is not a comment.
    let src = "url = \"http://example.com/#frag\" # real comment";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::String),
        vec!["\"http://example.com/#frag\""]
    );
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Comment),
        vec!["# real comment"]
    );
    assert_coverage(src, &spans);
}

#[test]
fn toml_quoted_dotted_keys_and_array_of_tables() {
    let src =
        "dotted.key-name = 1\n[fruit.\"apple pie\"]\n\"quoted\" = 2\n[[products]]\nname = \"x\"\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Property),
        vec![
            "dotted",
            "key-name",
            "fruit",
            "\"apple pie\"",
            "\"quoted\"",
            "products",
            "name"
        ]
    );
    assert_eq!(span_with(src, &spans, "1").unwrap().kind, TokenKind::Number);
    assert_eq!(span_with(src, &spans, "2").unwrap().kind, TokenKind::Number);
    assert_eq!(
        span_with(src, &spans, "\"x\"").unwrap().kind,
        TokenKind::String
    );
    // `[[` was consumed as one punctuation token.
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "[[" && span.kind == TokenKind::Punctuation));
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "]]" && span.kind == TokenKind::Punctuation));
    assert_coverage(src, &spans);
}

#[test]
fn toml_unterminated_and_malformed_input_stays_covered() {
    let cases = [
        "a = \"oops\nnext = 1\n",
        "a = '''open\n",
        "[unclosed\n",
        "a = [1, 2\nb = 3\n",
        "a = { x = 1\n",
        "# just a comment",
        "= no key\n",
        "a = 1 = 2\n",
    ];
    for src in cases {
        let spans = highlight(src, Language::Toml);
        assert_coverage(src, &spans);
    }

    // An unterminated single-line string stops at the line break, so the next line is
    // tokenized as a new key/value pair.
    let src = "a = \"oops\nnext = 1\n";
    let spans = highlight(src, Language::Toml);
    assert_eq!(kinds_in(src, &spans, TokenKind::String), vec!["\"oops"]);
    assert!(kinds_in(src, &spans, TokenKind::Property).contains(&"next"));
    assert_eq!(span_with(src, &spans, "1").unwrap().kind, TokenKind::Number);
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

#[test]
fn markdown_atx_headings() {
    let src = "# Title\n\n### Sub heading ###\ntext # not a heading\n#hashtag\n####### too many\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Heading),
        vec!["# Title", "### Sub heading ###"]
    );
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "#hashtag" && span.kind == TokenKind::Text));
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "####### too many" && span.kind == TokenKind::Text));
    assert!(spans.iter().any(
        |span| span.text(src).contains("text # not a heading") && span.kind == TokenKind::Text
    ));
    assert_coverage(src, &spans);

    // Up to three leading spaces are allowed before the hashes.
    let src = "   ## Indented\n    ## Not a heading\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Heading),
        vec!["   ## Indented"]
    );
    assert_coverage(src, &spans);
}

#[test]
fn markdown_inline_emphasis_code_and_underscores() {
    let src =
        "Some **bold** and *italic* and `code` text with foo_bar_baz and a * not emphasis * end.\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(kinds_in(src, &spans, TokenKind::Strong), vec!["**bold**"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Emphasis), vec!["*italic*"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Code), vec!["`code`"]);
    assert!(spans
        .iter()
        .any(|span| span.text(src).contains("foo_bar_baz") && span.kind == TokenKind::Text));
    assert!(
        spans
            .iter()
            .all(|span| !(span.kind == TokenKind::Emphasis
                && span.text(src).contains("not emphasis")))
    );
    assert_coverage(src, &spans);

    // Underscore emphasis requires non-word boundaries.
    let src = "_yes_ and __strong__ but foo_bar_baz and _ not_\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(kinds_in(src, &spans, TokenKind::Emphasis), vec!["_yes_"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Strong), vec!["__strong__"]);
    assert_coverage(src, &spans);

    // Code spans with matching multi-backtick delimiters, plus an unmatched backtick.
    let src = "Use ``code with ` tick`` and `x` and a lone ` end.\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Code),
        vec!["``code with ` tick``", "`x`"]
    );
    assert!(spans
        .iter()
        .any(|span| span.text(src).contains("a lone ` end") && span.kind == TokenKind::Text));
    assert_coverage(src, &spans);
}

#[test]
fn markdown_links_images_and_escapes() {
    let src = "See [the docs](https://example.com/a_(b)) and ![logo](img/logo.png \"Title\").\nEscaped \\*stars\\* and \\[not a link\\](x).\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::Link),
        vec![
            "[the docs](https://example.com/a_(b))",
            "![logo](img/logo.png \"Title\")"
        ]
    );
    assert!(kinds_in(src, &spans, TokenKind::Emphasis).is_empty());
    assert!(spans
        .iter()
        .all(|span| { !(span.kind == TokenKind::Link && span.text(src).contains("not a link")) }));
    assert!(
        spans
            .iter()
            .any(|span| span.text(src).contains("Escaped \\*stars\\*")
                && span.kind == TokenKind::Text)
    );
    // The paragraph newline is whitespace.
    assert!(spans.iter().any(|span| span.kind == TokenKind::Whitespace));
    assert_coverage(src, &spans);

    // Incomplete links remain plain text.
    for src in ["[label](", "[label]", "![alt](", "[outer [inner]](url)"] {
        let spans = highlight(src, Language::Markdown);
        assert_coverage(src, &spans);
        if src != "[outer [inner]](url)" {
            assert!(kinds_in(src, &spans, TokenKind::Link).is_empty(), "{src}");
        }
    }
}

#[test]
fn markdown_lists_blockquotes_and_fenced_code() {
    let src = "- item one\n  - nested **bold**\n1. ordered\n> quoted *text*\n\n```rust\nfn main() {}\n```\nafter\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::ListMarker),
        vec!["-", "-", "1."]
    );
    assert_eq!(kinds_in(src, &spans, TokenKind::Quote), vec!["> "]);
    // All fence lines and their terminators form one merged CodeBlock span.
    assert_eq!(
        kinds_in(src, &spans, TokenKind::CodeBlock),
        vec!["```rust\nfn main() {}\n```\n"]
    );
    assert_eq!(kinds_in(src, &spans, TokenKind::Strong), vec!["**bold**"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Emphasis), vec!["*text*"]);
    assert!(spans
        .iter()
        .any(|span| span.text(src) == "after" && span.kind == TokenKind::Text));
    assert_coverage(src, &spans);

    // Tilde fences, nested fence characters and an unclosed fence.
    let src = "~~~ python\n```js\nprint(1)\n```\n~~~\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::CodeBlock),
        vec!["~~~ python\n```js\nprint(1)\n```\n~~~\n"]
    );
    assert_coverage(src, &spans);

    let src = "```\nno closing fence\nstill code";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(kinds_in(src, &spans, TokenKind::CodeBlock), vec![src]);
    assert_coverage(src, &spans);

    // A backtick fence with a backtick in its info string is not a code fence.
    let src = "``` a`b\nplain\n";
    let spans = highlight(src, Language::Markdown);
    assert!(kinds_in(src, &spans, TokenKind::CodeBlock).is_empty());
    assert_coverage(src, &spans);

    // Nested blockquotes: adjacent markers merge into one Quote span.
    let src = "> > deep *quote*\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(kinds_in(src, &spans, TokenKind::Quote), vec!["> > "]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Emphasis), vec!["*quote*"]);
    assert_coverage(src, &spans);
}

#[test]
fn markdown_task_items_and_ordered_markers() {
    let src = "- [ ] todo\n- [x] done\n3) third\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::ListMarker),
        vec!["-", "-", "3)"]
    );
    assert_coverage(src, &spans);

    // Digits without a following space are ordinary text, not list markers.
    let src = "1.5 is a number\n";
    let spans = highlight(src, Language::Markdown);
    assert!(kinds_in(src, &spans, TokenKind::ListMarker).is_empty());
    assert_coverage(src, &spans);
}

#[test]
fn markdown_crlf_and_unicode_are_covered() {
    let src = "# 标题\r\n\r\n> 引用 *强调*\r\n- 列表 `代码`\r\n```\r\n代码\r\n```\r\n";
    let spans = highlight(src, Language::Markdown);
    assert_eq!(kinds_in(src, &spans, TokenKind::Heading), vec!["# 标题"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Emphasis), vec!["*强调*"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Code), vec!["`代码`"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::ListMarker), vec!["-"]);
    assert_eq!(kinds_in(src, &spans, TokenKind::Quote), vec!["> "]);
    assert_eq!(
        kinds_in(src, &spans, TokenKind::CodeBlock),
        vec!["```\r\n代码\r\n```\r\n"]
    );
    assert_coverage(src, &spans);

    // A lone CR is content, not a line terminator.
    let src = "text\rmore\n";
    let spans = highlight(src, Language::Markdown);
    assert_coverage(src, &spans);
}

#[test]
fn markdown_emphasis_edge_cases_do_not_panic() {
    let cases = [
        "**open and *also open",
        "****",
        "*",
        "**",
        "_",
        "__",
        "a*b*c",
        "**a** and ***b***",
        "escaped \\\\*not* and \\`not code\\`",
        "line with trailing spaces   \nnext",
        "> - quote list\n",
        "#",
        "###### six\n",
        "```\n```\n",
        "",
    ];
    for src in cases {
        let spans = highlight(src, Language::Markdown);
        assert_coverage(src, &spans);
    }
}

#[test]
fn all_languages_partition_their_input() {
    let samples: &[(&str, Language)] = &[
        ("# just a comment\n", Language::Toml),
        ("[t]\na = 1\n", Language::Toml),
        ("{\"é\": [1, true, null]}\n", Language::Json),
        ("plain é😀 text\n", Language::PlainText),
        ("", Language::PlainText),
        ("", Language::Json),
        ("", Language::Toml),
        ("", Language::Markdown),
        ("", Language::Rust),
    ];
    for (sample, language) in samples {
        let spans = highlight(sample, *language);
        assert_coverage(sample, &spans);
        let joined: String = spans.iter().map(|span| span.text(sample)).collect();
        assert_eq!(joined, *sample);
    }
}
