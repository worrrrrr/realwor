//! Tokenizer for a simplified Markdown subset.
//!
//! Supported block constructs: ATX headings, fenced code blocks, blockquotes, list
//! markers and blank lines. Supported inline constructs: code spans, strong/emphasis with
//! same-line delimiter matching, inline links/images and backslash escapes. Everything
//! else is plain text. See the module-level docs in `highlighting/mod.rs` for the list of
//! known limitations (no setext headings, indented code blocks, reference links,
//! autolinks, HTML or nested block parsing).

use super::{push_span, HighlightSpan, TokenKind};

/// Counts a run of `byte` starting at `pos`, not reading past `end`.
fn count_byte_run(text: &str, pos: usize, end: usize, byte: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = pos;
    while i < end && bytes[i] == byte {
        i += 1;
    }
    i - pos
}

/// Number of leading spaces, capped at 4 (enough to distinguish 0-3 from "too many").
fn leading_spaces(content: &str) -> usize {
    let mut count = 0usize;
    for byte in content.bytes() {
        if byte == b' ' && count < 4 {
            count += 1;
        } else {
            break;
        }
    }
    count
}

/// Whether `content` is an ATX heading line: up to three spaces, one to six `#`, then a
/// space, tab or end of line.
fn is_atx_heading(content: &str) -> bool {
    let bytes = content.as_bytes();
    let indent = leading_spaces(content);
    if indent > 3 {
        return false;
    }
    let mut i = indent;
    while i < bytes.len() && bytes[i] == b'#' {
        i += 1;
    }
    let hashes = i - indent;
    if hashes == 0 || hashes > 6 {
        return false;
    }
    i == bytes.len() || matches!(bytes[i], b' ' | b'\t')
}

/// Recognizes a fenced code block opener. Returns the fence marker byte and its run
/// length. Backtick fences may not contain a backtick in the info string.
fn opening_fence(content: &str) -> Option<(u8, usize)> {
    let bytes = content.as_bytes();
    let indent = leading_spaces(content);
    if indent > 3 || indent >= bytes.len() {
        return None;
    }
    let marker = bytes[indent];
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let mut i = indent;
    while i < bytes.len() && bytes[i] == marker {
        i += 1;
    }
    let run = i - indent;
    if run < 3 {
        return None;
    }
    if marker == b'`' && content[i..].contains('`') {
        return None;
    }
    Some((marker, run))
}

/// Whether `content` closes a fence of `marker` with at least `min_len` marker
/// characters: up to three spaces, the marker run, then only spaces/tabs.
fn closes_fence(content: &str, marker: u8, min_len: usize) -> bool {
    let bytes = content.as_bytes();
    let indent = leading_spaces(content);
    if indent > 3 {
        return false;
    }
    let mut i = indent;
    while i < bytes.len() && bytes[i] == marker {
        i += 1;
    }
    if i - indent < min_len {
        return false;
    }
    content[i..]
        .bytes()
        .all(|byte| byte == b' ' || byte == b'\t')
}

/// Recognizes a list marker at `pos`: `-`, `+` or `*`, or digits followed by `.` or `)`,
/// followed by a space, tab or end of line. Returns the marker's end offset.
fn scan_list_marker(text: &str, pos: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if pos >= end {
        return None;
    }
    let byte = bytes[pos];
    if matches!(byte, b'-' | b'+' | b'*') {
        let after = pos + 1;
        return if after == end || matches!(bytes[after], b' ' | b'\t') {
            Some(after)
        } else {
            None
        };
    }
    if byte.is_ascii_digit() {
        let mut i = pos;
        let mut digits = 0usize;
        while i < end && bytes[i].is_ascii_digit() && digits < 9 {
            i += 1;
            digits += 1;
        }
        if i < end && matches!(bytes[i], b'.' | b')') {
            let after = i + 1;
            if after == end || matches!(bytes[after], b' ' | b'\t') {
                return Some(after);
            }
        }
    }
    None
}

/// Finds the start of a run of exactly `run` backticks at or after `from`, skipping over
/// longer runs.
fn find_closing_backticks(text: &str, from: usize, end: usize, run: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < end {
        if bytes[i] == b'`' {
            let length = count_byte_run(text, i, end, b'`');
            if length == run {
                return Some(i);
            }
            i += length;
        } else {
            let ch = text[i..end].chars().next().expect("i is a char boundary");
            i += ch.len_utf8();
        }
    }
    None
}

/// Scans an inline link or image at `i` (`[` or `![`) and returns its end offset.
///
/// The label may contain balanced brackets and backslash escapes; the destination is
/// everything inside the following balanced parentheses (so titles with spaces and
/// balanced parentheses are accepted). Reference-style links are not recognized.
fn scan_inline_link(text: &str, i: usize, end: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let bracket = if bytes[i] == b'!' {
        if i + 1 < end && bytes[i + 1] == b'[' {
            i + 1
        } else {
            return None;
        }
    } else if bytes[i] == b'[' {
        i
    } else {
        return None;
    };

    // Label: find the matching ']'.
    let mut j = bracket + 1;
    let mut depth = 1usize;
    while j < end {
        match bytes[j] {
            b'\\' => {
                j += 1;
                if j < end {
                    let ch = text[j..end].chars().next()?;
                    j += ch.len_utf8();
                }
            }
            b'[' => {
                depth += 1;
                j += 1;
            }
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                j += 1;
            }
            _ => {
                let ch = text[j..end].chars().next()?;
                j += ch.len_utf8();
            }
        }
    }
    if depth != 0 || j + 1 >= end || bytes[j + 1] != b'(' {
        return None;
    }

    // Destination: find the matching ')'.
    let mut k = j + 2;
    let mut parens = 1usize;
    while k < end {
        match bytes[k] {
            b'\\' => {
                k += 1;
                if k < end {
                    let ch = text[k..end].chars().next()?;
                    k += ch.len_utf8();
                }
            }
            b'(' => {
                parens += 1;
                k += 1;
            }
            b')' => {
                parens -= 1;
                if parens == 0 {
                    return Some(k + 1);
                }
                k += 1;
            }
            _ => {
                let ch = text[k..end].chars().next()?;
                k += ch.len_utf8();
            }
        }
    }
    None
}

/// Finds the end of an emphasis/strong span opened at `open_pos` by `n` delimiters
/// (`delim` is `*` or `_`).
///
/// Simplified CommonMark rules: the content must be non-empty and must not start or end
/// with whitespace; the closing run must be exactly `n` delimiters (so `*a**` is not
/// parsed as emphasis); `_` delimiters may not be intra-word; escaped delimiters are
/// skipped. No nested emphasis parsing and no multi-line emphasis.
fn find_emphasis_close(
    text: &str,
    open_pos: usize,
    end: usize,
    delim: u8,
    n: usize,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let content_start = open_pos + n;
    if content_start >= end {
        return None;
    }
    let first = text[content_start..end].chars().next()?;
    if first.is_whitespace() {
        return None;
    }
    if delim == b'_' {
        if let Some(previous) = text[..open_pos].chars().next_back() {
            if previous.is_alphanumeric() || previous == '_' {
                return None;
            }
        }
    }
    let mut j = content_start + first.len_utf8();
    while j < end {
        let byte = bytes[j];
        if byte == b'\\' {
            j += 1;
            if j < end {
                let ch = text[j..end].chars().next()?;
                j += ch.len_utf8();
            }
            continue;
        }
        if byte == delim {
            let run = count_byte_run(text, j, end, delim);
            if run == n {
                let before = text[content_start..j].chars().next_back()?;
                if !before.is_whitespace() {
                    let close_end = j + n;
                    let underscore_ok = delim != b'_'
                        || match text[close_end..end].chars().next() {
                            Some(next) => !(next.is_alphanumeric() || next == '_'),
                            None => true,
                        };
                    if underscore_ok {
                        return Some(close_end);
                    }
                }
            }
            j += run;
            continue;
        }
        let ch = text[j..end].chars().next()?;
        j += ch.len_utf8();
    }
    None
}

/// Tokenizes inline Markdown in `text[start..end]` (always a single line's content) into
/// `spans`. Plain chunks become [`TokenKind::Text`].
fn lex_inline(text: &str, start: usize, end: usize, spans: &mut Vec<HighlightSpan>) {
    let bytes = text.as_bytes();
    let mut i = start;
    let mut plain_start = start;

    let flush_plain = |spans: &mut Vec<HighlightSpan>, from: usize, to: usize| {
        if from < to {
            push_span(spans, TokenKind::Text, from..to);
        }
    };

    while i < end {
        let byte = bytes[i];

        // Backslash escape: the backslash and the escaped character stay plain text.
        if byte == b'\\' {
            if i + 1 < end {
                let next = text[i + 1..end]
                    .chars()
                    .next()
                    .expect("i + 1 is a boundary");
                if next.is_ascii_punctuation() {
                    i += 1 + next.len_utf8();
                } else {
                    i += 1;
                }
            } else {
                i += 1;
            }
            continue;
        }

        // Inline code span.
        if byte == b'`' {
            let run = count_byte_run(text, i, end, b'`');
            if let Some(close_start) = find_closing_backticks(text, i + run, end, run) {
                flush_plain(spans, plain_start, i);
                push_span(spans, TokenKind::Code, i..close_start + run);
                i = close_start + run;
                plain_start = i;
                continue;
            }
            i += run;
            continue;
        }

        // Link or image.
        if byte == b'[' || (byte == b'!' && i + 1 < end && bytes[i + 1] == b'[') {
            if let Some(link_end) = scan_inline_link(text, i, end) {
                flush_plain(spans, plain_start, i);
                push_span(spans, TokenKind::Link, i..link_end);
                i = link_end;
                plain_start = i;
                continue;
            }
            let ch = text[i..end].chars().next().expect("i is a boundary");
            i += ch.len_utf8();
            continue;
        }

        // Emphasis / strong.
        if byte == b'*' || byte == b'_' {
            let run = count_byte_run(text, i, end, byte);
            let mut matched = false;
            if run >= 2 {
                if let Some(close_end) = find_emphasis_close(text, i, end, byte, 2) {
                    flush_plain(spans, plain_start, i);
                    push_span(spans, TokenKind::Strong, i..close_end);
                    i = close_end;
                    plain_start = i;
                    matched = true;
                }
            }
            if !matched {
                if let Some(close_end) = find_emphasis_close(text, i, end, byte, 1) {
                    flush_plain(spans, plain_start, i);
                    push_span(spans, TokenKind::Emphasis, i..close_end);
                    i = close_end;
                    plain_start = i;
                    matched = true;
                }
            }
            if !matched {
                i += if run >= 2 { 2 } else { 1 };
            }
            continue;
        }

        let ch = text[i..end].chars().next().expect("i is a boundary");
        i += ch.len_utf8();
    }
    flush_plain(spans, plain_start, end);
}

/// Tokenizes Markdown text. See the module documentation for supported constructs and
/// limitations.
pub(super) fn lex_markdown(text: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    // Active fenced code block: marker byte and minimum closing run length.
    let mut fence: Option<(u8, usize)> = None;

    while pos < text.len() {
        let line_start = pos;
        let line_end = match text[pos..].find('\n') {
            Some(relative) => pos + relative,
            None => text.len(),
        };
        // Content excludes the line terminator; a trailing lone `\r` at EOF is content.
        let content_end = if line_end < text.len()
            && line_end > line_start
            && text.as_bytes()[line_end - 1] == b'\r'
        {
            line_end - 1
        } else {
            line_end
        };
        let term_end = if line_end < text.len() {
            line_end + 1
        } else {
            text.len()
        };
        let content = &text[line_start..content_end];
        let terminator = &text[content_end..term_end];

        // Inside a fenced code block every line is CodeBlock until the closing fence.
        if let Some((marker, min_len)) = fence {
            push_span(&mut spans, TokenKind::CodeBlock, line_start..term_end);
            if closes_fence(content, marker, min_len) {
                fence = None;
            }
            pos = term_end;
            continue;
        }
        if let Some((marker, run)) = opening_fence(content) {
            fence = Some((marker, run));
            push_span(&mut spans, TokenKind::CodeBlock, line_start..term_end);
            pos = term_end;
            continue;
        }
        // Blank lines.
        if content.bytes().all(|byte| byte == b' ' || byte == b'\t') {
            push_span(&mut spans, TokenKind::Whitespace, line_start..term_end);
            pos = term_end;
            continue;
        }
        // ATX heading: the whole line content (markers included) is Heading.
        if is_atx_heading(content) {
            push_span(&mut spans, TokenKind::Heading, line_start..content_end);
            if !terminator.is_empty() {
                push_span(&mut spans, TokenKind::Whitespace, content_end..term_end);
            }
            pos = term_end;
            continue;
        }

        let bytes = text.as_bytes();
        // Blockquote prefixes (possibly nested): `>` plus one optional following space.
        let mut i = line_start;
        loop {
            let whitespace_start = i;
            while i < content_end && matches!(bytes[i], b' ' | b'\t') {
                i += 1;
            }
            if i < content_end && bytes[i] == b'>' {
                if i > whitespace_start {
                    push_span(&mut spans, TokenKind::Whitespace, whitespace_start..i);
                }
                let mut marker_end = i + 1;
                if marker_end < content_end && bytes[marker_end] == b' ' {
                    marker_end += 1;
                }
                push_span(&mut spans, TokenKind::Quote, i..marker_end);
                i = marker_end;
            } else {
                i = whitespace_start;
                break;
            }
        }

        // List marker after any blockquote prefixes.
        let mut inline_start = i;
        {
            let mut j = i;
            while j < content_end && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if let Some(marker_end) = scan_list_marker(text, j, content_end) {
                if j > i {
                    push_span(&mut spans, TokenKind::Whitespace, i..j);
                }
                push_span(&mut spans, TokenKind::ListMarker, j..marker_end);
                inline_start = marker_end;
            }
        }

        if inline_start < content_end {
            lex_inline(text, inline_start, content_end, &mut spans);
        }
        if !terminator.is_empty() {
            push_span(&mut spans, TokenKind::Whitespace, content_end..term_end);
        }
        pos = term_end;
    }
    spans
}
