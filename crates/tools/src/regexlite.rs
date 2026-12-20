//! A compact regular-expression engine for line-oriented grep.
//!
//! Supported syntax: literals, `.`, `^`, `$`, character classes (`[a-z]`,
//! `[^...]`), `\d \w \s` and their negations, grouping with `( )`,
//! alternation with `|`, and the quantifiers `* + ? {m} {m,} {m,n}`.
//! Matching is backtracking, bounded by a per-line step budget.

use agent_core::{AppError, Result};

#[derive(Debug, Clone)]
pub(crate) struct RegexLite {
    root: Node,
    ignore_case: bool,
}

#[derive(Debug, Clone)]
enum Node {
    Empty,
    Literal(char),
    Any,
    Class {
        negated: bool,
        items: Vec<ClassItem>,
    },
    Start,
    End,
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
    },
}

#[derive(Debug, Clone)]
enum ClassItem {
    Char(char),
    Range(char, char),
    Digit,
    Word,
    Space,
    NotDigit,
    NotWord,
    NotSpace,
}

impl RegexLite {
    #[cfg(test)]
    pub(crate) fn compile(pattern: &str) -> Result<Self> {
        Self::compile_with(pattern, false)
    }

    pub(crate) fn compile_with(pattern: &str, ignore_case: bool) -> Result<Self> {
        let mut parser = Parser::new(pattern);
        let root = parser.parse_alt()?;
        if parser.pos < parser.chars.len() {
            return Err(AppError::tool(format!(
                "invalid regular expression: unexpected '{}'",
                parser.chars[parser.pos]
            )));
        }
        Ok(RegexLite { root, ignore_case })
    }

    pub(crate) fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let mut budget = 200_000usize;
        for start in 0..=chars.len() {
            let mut positions = Vec::new();
            match_node(
                &self.root,
                &chars,
                start,
                &mut positions,
                self.ignore_case,
                &mut budget,
            );
            if !positions.is_empty() {
                return true;
            }
            if budget == 0 {
                break;
            }
        }
        false
    }
}

fn match_node(
    node: &Node,
    chars: &[char],
    pos: usize,
    out: &mut Vec<usize>,
    ignore_case: bool,
    budget: &mut usize,
) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    match node {
        Node::Empty => out.push(pos),
        Node::Literal(expected) => {
            if let Some(character) = chars.get(pos) {
                if chars_equal(*character, *expected, ignore_case) {
                    out.push(pos + 1);
                }
            }
        }
        Node::Any => {
            if pos < chars.len() {
                out.push(pos + 1);
            }
        }
        Node::Class { negated, items } => {
            if let Some(character) = chars.get(pos) {
                let matched = items
                    .iter()
                    .any(|item| class_item_matches(item, *character, ignore_case));
                if matched != *negated {
                    out.push(pos + 1);
                }
            }
        }
        Node::Start => {
            if pos == 0 {
                out.push(pos);
            }
        }
        Node::End => {
            if pos == chars.len() {
                out.push(pos);
            }
        }
        Node::Seq(parts) => {
            let mut current = vec![pos];
            for part in parts {
                let mut next = Vec::new();
                for current_pos in &current {
                    match_node(part, chars, *current_pos, &mut next, ignore_case, budget);
                }
                if next.is_empty() {
                    return;
                }
                next.sort_unstable();
                next.dedup();
                current = next;
            }
            out.extend(current);
        }
        Node::Alt(branches) => {
            for branch in branches {
                match_node(branch, chars, pos, out, ignore_case, budget);
            }
        }
        Node::Repeat { node, min, max } => {
            let mut current = vec![pos];
            if *min == 0 {
                out.push(pos);
            }
            let limit = max.unwrap_or(chars.len().saturating_add(1));
            for count in 1..=limit {
                let mut next = Vec::new();
                for current_pos in &current {
                    match_node(node, chars, *current_pos, &mut next, ignore_case, budget);
                }
                next.sort_unstable();
                next.dedup();
                if next.is_empty() {
                    break;
                }
                if count >= *min {
                    out.extend(next.iter().copied());
                }
                if next == current {
                    break;
                }
                current = next;
                if out.len() > 4096 || *budget == 0 {
                    break;
                }
            }
        }
    }
}

fn chars_equal(left: char, right: char, ignore_case: bool) -> bool {
    if left == right {
        return true;
    }
    if !ignore_case {
        return false;
    }
    left.to_lowercase().eq(right.to_lowercase())
}

fn class_item_matches(item: &ClassItem, character: char, ignore_case: bool) -> bool {
    let variants = if ignore_case {
        let mut variants = vec![character];
        variants.extend(character.to_lowercase());
        variants.extend(character.to_uppercase());
        variants.sort_unstable();
        variants.dedup();
        variants
    } else {
        vec![character]
    };
    match item {
        ClassItem::Char(expected) => variants.iter().any(|c| {
            *c == *expected || (ignore_case && c.to_lowercase().eq(expected.to_lowercase()))
        }),
        ClassItem::Range(start, end) => variants
            .iter()
            .any(|candidate| *candidate >= *start && *candidate <= *end),
        ClassItem::Digit => variants.iter().any(|c| c.is_ascii_digit()),
        ClassItem::NotDigit => variants.iter().all(|c| !c.is_ascii_digit()),
        ClassItem::Word => variants.iter().any(|c| c.is_alphanumeric() || *c == '_'),
        ClassItem::NotWord => variants.iter().all(|c| !(c.is_alphanumeric() || *c == '_')),
        ClassItem::Space => variants.iter().any(|c| c.is_whitespace()),
        ClassItem::NotSpace => variants.iter().all(|c| !c.is_whitespace()),
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn new(pattern: &str) -> Self {
        Parser {
            chars: pattern.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let character = self.peek();
        if character.is_some() {
            self.pos += 1;
        }
        character
    }

    fn parse_alt(&mut self) -> Result<Node> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.next();
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Node::Empty))
        } else {
            Ok(Node::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<Node> {
        let mut parts = Vec::new();
        while let Some(character) = self.peek() {
            if character == ')' || character == '|' {
                break;
            }
            parts.push(self.parse_repeat()?);
        }
        match parts.len() {
            0 => Ok(Node::Empty),
            1 => Ok(parts.pop().unwrap_or(Node::Empty)),
            _ => Ok(Node::Seq(parts)),
        }
    }

    fn parse_repeat(&mut self) -> Result<Node> {
        let atom = self.parse_atom()?;
        let (min, max) = match self.peek() {
            Some('*') => {
                self.next();
                (0, None)
            }
            Some('+') => {
                self.next();
                (1, None)
            }
            Some('?') => {
                self.next();
                (0, Some(1))
            }
            Some('{') => match self.try_parse_braces() {
                Some(bounds) => bounds,
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        // Lazy / possessive markers do not change whether a match exists.
        if matches!(self.peek(), Some('?') | Some('+')) {
            self.next();
        }
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
        })
    }

    fn try_parse_braces(&mut self) -> Option<(usize, Option<usize>)> {
        let start = self.pos;
        self.pos += 1; // {
        let min = self.parse_number()?;
        match self.peek() {
            Some('}') => {
                self.next();
                Some((min, Some(min)))
            }
            Some(',') => {
                self.next();
                if self.peek() == Some('}') {
                    self.next();
                    Some((min, None))
                } else {
                    let max = self.parse_number()?;
                    if self.peek() == Some('}') {
                        self.next();
                        if max < min {
                            self.pos = start;
                            return None;
                        }
                        Some((min, Some(max)))
                    } else {
                        self.pos = start;
                        None
                    }
                }
            }
            _ => {
                self.pos = start;
                None
            }
        }
    }

    fn parse_number(&mut self) -> Option<usize> {
        let start = self.pos;
        while matches!(self.peek(), Some(character) if character.is_ascii_digit()) {
            self.next();
        }
        if self.pos == start {
            return None;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        text.parse::<usize>().ok().filter(|value| *value <= 10_000)
    }

    fn parse_atom(&mut self) -> Result<Node> {
        let Some(character) = self.next() else {
            return Ok(Node::Empty);
        };
        match character {
            '(' => {
                if self.peek() == Some('?') {
                    self.next();
                    if self.peek() == Some(':') {
                        self.next();
                    } else {
                        return Err(AppError::tool(
                            "invalid regular expression: unsupported group extension",
                        ));
                    }
                }
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(AppError::tool("invalid regular expression: missing ')'"));
                }
                Ok(inner)
            }
            '[' => self.parse_class(),
            '.' => Ok(Node::Any),
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '\\' => self.parse_escape(),
            '*' | '+' | '?' => Err(AppError::tool(format!(
                "invalid regular expression: quantifier '{character}' has nothing to repeat"
            ))),
            other => Ok(Node::Literal(other)),
        }
    }

    fn parse_escape(&mut self) -> Result<Node> {
        let Some(escaped) = self.next() else {
            return Err(AppError::tool(
                "invalid regular expression: trailing backslash",
            ));
        };
        Ok(match escaped {
            'd' => Node::Class {
                negated: false,
                items: vec![ClassItem::Digit],
            },
            'D' => Node::Class {
                negated: false,
                items: vec![ClassItem::NotDigit],
            },
            'w' => Node::Class {
                negated: false,
                items: vec![ClassItem::Word],
            },
            'W' => Node::Class {
                negated: false,
                items: vec![ClassItem::NotWord],
            },
            's' => Node::Class {
                negated: false,
                items: vec![ClassItem::Space],
            },
            'S' => Node::Class {
                negated: false,
                items: vec![ClassItem::NotSpace],
            },
            'n' => Node::Literal('\n'),
            'r' => Node::Literal('\r'),
            't' => Node::Literal('\t'),
            other => Node::Literal(other),
        })
    }

    fn parse_class(&mut self) -> Result<Node> {
        let negated = match self.peek() {
            Some('^') => {
                self.next();
                true
            }
            _ => false,
        };
        let mut items = Vec::new();
        while let Some(character) = self.peek() {
            if character == ']' {
                self.next();
                if items.is_empty() {
                    return Err(AppError::tool(
                        "invalid regular expression: empty character class",
                    ));
                }
                return Ok(Node::Class { negated, items });
            }
            let first = if character == '\\' {
                self.next();
                match self.parse_escape()? {
                    Node::Class {
                        negated: escape_negated,
                        items: escaped_items,
                    } => {
                        if escape_negated {
                            return Err(AppError::tool(
                                "invalid regular expression: negated escape inside a negative character class is not supported",
                            ));
                        }
                        items.extend(escaped_items);
                        continue;
                    }
                    Node::Literal(value) => value,
                    _ => {
                        return Err(AppError::tool(
                            "invalid regular expression: bad escape in character class",
                        ))
                    }
                }
            } else {
                self.next();
                character
            };
            if self.peek() == Some('-') {
                let saved = self.pos;
                self.next();
                if let Some(end) = self.peek() {
                    if end != ']' {
                        let last = self.next().unwrap_or(end);
                        if first > last {
                            return Err(AppError::tool(
                                "invalid regular expression: reversed character range",
                            ));
                        }
                        items.push(ClassItem::Range(first, last));
                        continue;
                    }
                }
                self.pos = saved;
            }
            items.push(ClassItem::Char(first));
        }
        Err(AppError::tool("invalid regular expression: missing ']'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_common_patterns() {
        let cases = [
            (r"\d+", "order 123", true),
            (r"^abc$", "abc", true),
            (r"^abc$", "xabc", false),
            (r"[a-c]+", "zzabczz", true),
            (r"[^0-9]+", "123abc", true),
            (r"(foo|bar)baz", "xxbarbazyy", true),
            (r"a{2,3}b", "aaab", true),
            (r"a{2,3}b", "ab", false),
            (r"colou?r", "color", true),
            (r"\w+\s+\w+", "hello world", true),
            (r"escaped\.dot", "escaped.dot", true),
            (r"escaped\.dot", "escapedXdot", false),
        ];
        for (pattern, text, expected) in cases {
            let regex = RegexLite::compile(pattern).unwrap_or_else(|error| {
                panic!("pattern {pattern} failed to compile: {error}");
            });
            assert_eq!(
                regex.is_match(text),
                expected,
                "pattern {pattern} on {text}"
            );
        }
    }

    #[test]
    fn supports_case_insensitive_matching() {
        let regex = RegexLite::compile_with("hello", true).unwrap();
        assert!(regex.is_match("HELLO there"));
        let regex = RegexLite::compile_with("[a-z]+", true).unwrap();
        assert!(regex.is_match("ABC"));
    }

    #[test]
    fn rejects_invalid_patterns() {
        assert!(RegexLite::compile("(").is_err());
        assert!(RegexLite::compile("[a").is_err());
        assert!(RegexLite::compile("*x").is_err());
        assert!(RegexLite::compile("a{3,2}").is_ok());
    }
}
