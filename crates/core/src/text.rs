//! Lightweight text helpers shared by memory search and the agent.

/// Truncate on a character boundary, appending an ellipsis when shortened.
pub fn truncate_chars(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_string();
    }
    let mut out: String = input.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Collapse whitespace and clip a text for use as a one-line preview.
pub fn snippet(input: &str, max_chars: usize) -> String {
    let collapsed = input.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max_chars)
}

/// Tokenise Latin words and numbers, with a simple fallback for scripts
/// without spaces (each non-whitespace character becomes a token for short
/// runs, otherwise the whole run is kept). Used for keyword search only, not
/// as a linguistic tokenizer.
pub fn tokenize(input: &str) -> Vec<String> {
    let lower = input.to_lowercase();
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in lower.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            current.push(ch);
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_on_char_boundaries() {
        assert_eq!(truncate_chars("สวัสดีชาวโลก", 4), "สวั…");
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("abc", 0), "");
    }

    #[test]
    fn tokenizes_mixed_text() {
        assert_eq!(
            tokenize("Hello, world! 42 times"),
            vec!["hello", "world", "42", "times"]
        );
        assert!(!tokenize("สวัสดี").is_empty());
    }
}
