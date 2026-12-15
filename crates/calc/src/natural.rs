//! Lightweight natural-language normalisation: Unicode symbols, spoken
//! operators, courtesy prefixes and thousands separators.

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn remove_thousands_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == ','
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && i + 3 < chars.len()
            && chars[i + 1..i + 4].iter().all(|c| c.is_ascii_digit())
            && (i + 4 == chars.len() || !chars[i + 4].is_ascii_digit())
        {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Lowercase, map Unicode symbols to ASCII tokens, remove thousands commas and
/// trim trailing punctuation.
pub fn basic_normalize(input: &str) -> String {
    let lowered = input.trim().to_lowercase();
    let mut out = String::with_capacity(lowered.len() + 8);
    let chars: Vec<char> = lowered.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '×' | '·' | '⋅' => out.push('*'),
            '÷' => out.push('/'),
            '−' | '–' | '—' => out.push('-'),
            'π' => out.push_str("pi"),
            '√' => out.push_str("sqrt "),
            '²' => out.push_str("^2"),
            '³' => out.push_str("^3"),
            '½' => out.push_str("(1/2)"),
            '¼' => out.push_str("(1/4)"),
            '¾' => out.push_str("(3/4)"),
            '⅓' => out.push_str("(1/3)"),
            '⅔' => out.push_str("(2/3)"),
            '∞' => out.push_str("inf"),
            '→' => out.push_str(" to "),
            '∫' => out.push_str("integral "),
            '-' if i + 1 < chars.len() && chars[i + 1] == '>' => {
                out.push_str(" to ");
                i += 1;
            }
            _ => out.push(c),
        }
        i += 1;
    }
    let mut out = remove_thousands_commas(&collapse_whitespace(&out));
    while let Some(last) = out.chars().last() {
        // '!' is deliberately kept because it is also the factorial operator.
        if matches!(last, '?' | '.') {
            out.pop();
        } else {
            break;
        }
    }
    out.trim().to_string()
}

/// Strip courtesy phrases such as "what is", "please calculate", etc.
pub fn strip_request_prefixes(text: &str) -> String {
    const PREFIXES: &[&str] = &[
        "please ",
        "can you ",
        "could you ",
        "what is the ",
        "what is ",
        "what's the ",
        "what's ",
        "whats the ",
        "whats ",
        "how much is ",
        "how many is ",
        "calculate ",
        "compute ",
        "evaluate ",
        "tell me ",
        "give me ",
        "show me ",
        "find the value of ",
        "find the ",
        "find ",
        "the value of ",
        "value of ",
    ];
    let mut current = text.trim().to_string();
    loop {
        let mut changed = false;
        for prefix in PREFIXES {
            if let Some(rest) = current.strip_prefix(prefix) {
                current = rest.trim_start().to_string();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    current
}

fn replace_phrase(text: &str, phrase: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(phrase) {
        let before_ok = pos == 0
            || !rest[..pos]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric());
        let after = &rest[pos + phrase.len()..];
        let after_ok = !after.chars().next().is_some_and(|c| c.is_alphanumeric());
        out.push_str(&rest[..pos]);
        if before_ok && after_ok {
            out.push_str(replacement);
            rest = after;
        } else {
            out.push_str(&rest[pos..pos + phrase.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Replace spoken arithmetic words and percentages with operators.
pub fn normalize_ops(text: &str) -> String {
    let mut out = text.to_string();
    let replacements: &[(&str, &str)] = &[
        ("to the power of", "^"),
        ("square root of", "sqrt"),
        ("cube root of", "cbrt"),
        ("multiplied by", " * "),
        ("divided by", " / "),
        ("plus", " + "),
        ("minus", " - "),
        ("times", " * "),
        ("squared", "^2"),
        ("cubed", "^3"),
        ("percent", "%"),
    ];
    for (phrase, replacement) in replacements {
        out = replace_phrase(&out, phrase, replacement);
    }
    // Keep powers compact: "x ^ 2" → "x^2".
    out = out.replace(" ^", "^").replace("^ ", "^");
    collapse_whitespace(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_and_operators() {
        assert_eq!(basic_normalize("What is 2 × 3?"), "what is 2 * 3");
        assert_eq!(basic_normalize("π + √9"), "pi + sqrt 9");
        assert_eq!(basic_normalize("10 → 20"), "10 to 20");
        assert_eq!(
            normalize_ops("what is 5 plus 2 times 3"),
            "what is 5 + 2 * 3"
        );
        assert_eq!(normalize_ops("15 percent of 250"), "15 % of 250");
        assert_eq!(normalize_ops("x squared plus 1"), "x^2 + 1");
    }

    #[test]
    fn spaces_and_scope() {
        assert_eq!(normalize_ops("sometimes plus"), "sometimes +");
        assert_eq!(basic_normalize("2 × 3"), "2 * 3");
    }

    #[test]
    fn thousands_commas_but_not_lists() {
        assert_eq!(basic_normalize("1,000 + 2,500"), "1000 + 2500");
        assert_eq!(basic_normalize("mean of 1, 2, 3"), "mean of 1, 2, 3");
        assert_eq!(basic_normalize("mean of 1,2,3"), "mean of 1,2,3");
        assert_eq!(basic_normalize("1,234,567"), "1234567");
    }

    #[test]
    fn prefixes_and_trailing_punctuation() {
        assert_eq!(strip_request_prefixes("what is 2 + 3"), "2 + 3");
        assert_eq!(
            strip_request_prefixes("please calculate the value of 2 + 3"),
            "2 + 3"
        );
        assert_eq!(basic_normalize("  Hello?  "), "hello");
    }
}
