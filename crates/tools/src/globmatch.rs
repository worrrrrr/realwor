//! Small, dependency-free glob matching used by the `glob` and `grep` tools.

pub(crate) fn expand_braces(pattern: &str) -> Vec<String> {
    let mut results = vec![pattern.to_string()];
    for _ in 0..8 {
        let mut next = Vec::new();
        let mut changed = false;
        for current in results {
            if let Some((start, end, options)) = find_brace(&current) {
                changed = true;
                for option in options {
                    next.push(format!(
                        "{}{}{}",
                        &current[..start],
                        option,
                        &current[end + 1..]
                    ));
                    if next.len() >= 64 {
                        break;
                    }
                }
            } else {
                next.push(current);
            }
            if next.len() >= 64 {
                break;
            }
        }
        results = next;
        if !changed {
            break;
        }
    }
    results.truncate(64);
    results
}

fn find_brace(pattern: &str) -> Option<(usize, usize, Vec<String>)> {
    let start = pattern.find('{')?;
    let mut depth = 0usize;
    let mut options = Vec::new();
    let mut option_start = start + 1;
    let mut end = None;
    for (offset, character) in pattern[start..].char_indices() {
        let index = start + offset;
        match character {
            '{' => depth += 1,
            '}' => {
                if depth == 1 {
                    options.push(pattern[option_start..index].to_string());
                    end = Some(index);
                    break;
                }
                depth = depth.saturating_sub(1);
            }
            ',' if depth == 1 => {
                options.push(pattern[option_start..index].to_string());
                option_start = index + 1;
            }
            _ => {}
        }
    }
    let end = end?;
    if options.len() <= 1 {
        return None;
    }
    Some((start, end, options))
}

/// Match a path against a glob. A pattern without `/` matches the basename at
/// any depth; `**` matches zero or more path segments; braces are expanded.
pub(crate) fn glob_matches(pattern: &str, path: &str) -> bool {
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("./").trim_end_matches('/');
    let path_segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for expanded in expand_braces(pattern.trim().replace('\\', "/").as_str()) {
        let pattern = expanded.trim_start_matches("./").trim_end_matches('/');
        if pattern.is_empty() {
            continue;
        }
        if !pattern.contains('/') {
            if let Some(name) = path_segments.last() {
                if segment_matches(pattern, name) {
                    return true;
                }
            }
            continue;
        }
        let pattern_segments: Vec<&str> =
            pattern.split('/').filter(|part| !part.is_empty()).collect();
        if match_segments(&pattern_segments, &path_segments) {
            return true;
        }
    }
    false
}

fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    if pattern.is_empty() {
        return path.is_empty();
    }
    if pattern[0] == "**" {
        if match_segments(&pattern[1..], path) {
            return true;
        }
        if !path.is_empty() && match_segments(pattern, &path[1..]) {
            return true;
        }
        return false;
    }
    if path.is_empty() {
        return false;
    }
    segment_matches(pattern[0], path[0]) && match_segments(&pattern[1..], &path[1..])
}

pub(crate) fn segment_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut table = vec![vec![false; text.len() + 1]; pattern.len() + 1];
    table[0][0] = true;
    let mut index = 0usize;
    while index < pattern.len() {
        let character = pattern[index];
        if character == '*' {
            for position in 0..=text.len() {
                if table[index][position] {
                    table[index + 1][position] = true;
                    if position < text.len() {
                        // Consume one character and remain on the star.
                        table[index][position + 1] = true;
                    }
                }
            }
            index += 1;
            continue;
        }
        if character == '[' {
            if let Some(end) = closing_bracket(&pattern, index) {
                for position in 0..text.len() {
                    if table[index][position]
                        && matches_class(&pattern[index + 1..end], text[position])
                    {
                        table[end + 1][position + 1] = true;
                    }
                }
                index = end + 1;
                continue;
            }
        }
        if character == '\\' && index + 1 < pattern.len() {
            for position in 0..text.len() {
                if table[index][position] && pattern[index + 1] == text[position] {
                    table[index + 2][position + 1] = true;
                }
            }
            index += 2;
            continue;
        }
        if character == '?' {
            for position in 0..text.len() {
                if table[index][position] {
                    table[index + 1][position + 1] = true;
                }
            }
            index += 1;
            continue;
        }
        for position in 0..text.len() {
            if table[index][position] && character == text[position] {
                table[index + 1][position + 1] = true;
            }
        }
        index += 1;
    }
    table[pattern.len()][text.len()]
}

fn closing_bracket(pattern: &[char], start: usize) -> Option<usize> {
    let mut index = start + 1;
    if index < pattern.len() && (pattern[index] == '!' || pattern[index] == '^') {
        index += 1;
    }
    if index < pattern.len() && pattern[index] == ']' {
        index += 1;
    }
    while index < pattern.len() {
        if pattern[index] == ']' {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn matches_class(class: &[char], character: char) -> bool {
    if class.is_empty() {
        return false;
    }
    let mut index = 0;
    let negated = class[0] == '!' || class[0] == '^';
    if negated {
        index += 1;
    }
    let mut matched = false;
    while index < class.len() {
        let current = class[index];
        if index + 2 < class.len() && class[index + 1] == '-' {
            let end = class[index + 2];
            if current <= character && character <= end {
                matched = true;
            }
            index += 3;
        } else {
            if current == character {
                matched = true;
            }
            index += 1;
        }
    }
    if negated {
        !matched
    } else {
        matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nested_and_root_patterns() {
        assert!(glob_matches("**/*.rs", "src/lib.rs"));
        assert!(glob_matches("**/*.rs", "lib.rs"));
        assert!(glob_matches("src/**/*.rs", "src/lib.rs"));
        assert!(glob_matches("src/**/*.rs", "src/deep/lib.rs"));
        assert!(!glob_matches("src/*.rs", "src/deep/lib.rs"));
        assert!(glob_matches("*.md", "docs/README.md"));
        assert!(glob_matches("src/*.rs", "src/main.rs"));
    }

    #[test]
    fn supports_braces_questions_and_classes() {
        assert!(glob_matches("*.{js,ts}", "src/index.ts"));
        assert!(glob_matches("file?.txt", "file1.txt"));
        assert!(!glob_matches("file?.txt", "file10.txt"));
        assert!(glob_matches("[a-c].txt", "b.txt"));
        assert!(!glob_matches("[!a-c].txt", "b.txt"));
        assert!(glob_matches("[!a-c].txt", "d.txt"));
        assert_eq!(expand_braces("*.{js,{ts,tsx}}").len(), 3);
    }
}
