//! Hand-written CSS parsing and selector matching foundation.
//!
//! Supported in this milestone:
//! - rule blocks, declaration lists, `!important`, comments
//! - selector lists with type/universal/class/id compounds
//! - descendant and child combinators
//! - at-rules are skipped as opaque blocks
//!
//! Not yet implemented: attribute/pseudo selectors, sibling combinators,
//! custom properties, media matching, full CSS value grammar, cascade layers
//! and shorthand expansion.

use crate::dom::{Document, NodeId};

/// A parsed stylesheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stylesheet {
    pub rules: Vec<StyleRule>,
}

/// A selector list and its declaration block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

/// A single CSS declaration (value is kept as source text in this milestone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub property: String,
    pub value: String,
    pub important: bool,
}

/// Combinators supported by the current selector matcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
}

/// A selector represented as compounds joined by combinators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    pub compounds: Vec<CompoundSelector>,
    pub combinators: Vec<Combinator>,
}

/// One compound selector such as `div#app.box`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompoundSelector {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

impl Stylesheet {
    /// Parse a stylesheet, skipping invalid selectors/declarations instead of
    /// aborting the whole sheet. This mirrors browser error recovery at a
    /// coarse level.
    pub fn parse(input: &str) -> Self {
        let cleaned = strip_comments(input);
        let mut rules = Vec::new();
        let mut cursor = 0;
        while cursor < cleaned.len() {
            cursor = skip_whitespace(&cleaned, cursor);
            if cursor >= cleaned.len() {
                break;
            }
            if cleaned[cursor..].starts_with('@') {
                cursor = skip_at_rule(&cleaned, cursor);
                continue;
            }
            let Some(open_rel) = cleaned[cursor..].find('{') else {
                break;
            };
            let open = cursor + open_rel;
            let selector_text = cleaned[cursor..open].trim();
            let Some(close) = find_matching_brace(&cleaned, open) else {
                break;
            };
            let body = &cleaned[open + 1..close];
            let selectors: Vec<Selector> = selector_text
                .split(',')
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .filter_map(|text| Selector::parse(text).ok())
                .collect();
            let declarations = parse_declarations(body);
            if !selectors.is_empty() && !declarations.is_empty() {
                rules.push(StyleRule {
                    selectors,
                    declarations,
                });
            }
            cursor = close + 1;
        }
        Self { rules }
    }
}

impl Selector {
    /// Parse one selector. Unsupported syntax returns `Err(())` and is skipped
    /// by [`Stylesheet::parse`] until the selector engine grows.
    pub fn parse(input: &str) -> Result<Self, ()> {
        let input = input.trim();
        if input.is_empty() {
            return Err(());
        }
        let bytes = input.as_bytes();
        let mut compounds = Vec::new();
        let mut combinators = Vec::new();
        let mut cursor = 0;

        loop {
            let start = cursor;
            while cursor < bytes.len()
                && !bytes[cursor].is_ascii_whitespace()
                && bytes[cursor] != b'>'
            {
                cursor += 1;
            }
            let compound_text = &input[start..cursor];
            if compound_text.is_empty() {
                return Err(());
            }
            compounds.push(CompoundSelector::parse(compound_text)?);

            let had_space = cursor < bytes.len() && bytes[cursor].is_ascii_whitespace();
            cursor = skip_whitespace_bytes(input, cursor);
            if cursor >= bytes.len() {
                break;
            }
            if bytes[cursor] == b'>' {
                cursor += 1;
                cursor = skip_whitespace_bytes(input, cursor);
                if cursor >= bytes.len() {
                    return Err(());
                }
                combinators.push(Combinator::Child);
            } else if had_space {
                combinators.push(Combinator::Descendant);
            } else {
                return Err(());
            }
        }

        if compounds.len() != combinators.len() + 1 {
            return Err(());
        }
        Ok(Self {
            compounds,
            combinators,
        })
    }

    /// Specificity as (ids, classes, types) for the supported selectors.
    pub fn specificity(&self) -> (u32, u32, u32) {
        let mut ids = 0;
        let mut classes = 0;
        let mut types = 0;
        for compound in &self.compounds {
            if compound.id.is_some() {
                ids += 1;
            }
            classes += compound.classes.len() as u32;
            if compound.tag.is_some() {
                types += 1;
            }
        }
        (ids, classes, types)
    }

    /// Match this selector against a DOM node.
    pub fn matches(&self, document: &Document, node: NodeId) -> bool {
        let last = self.compounds.len() - 1;
        if !compound_matches(document, node, &self.compounds[last]) {
            return false;
        }
        let mut current = node;
        for index in (0..last).rev() {
            let combinator = self.combinators[index];
            match combinator {
                Combinator::Child => {
                    let Some(parent) = document.parent(current) else {
                        return false;
                    };
                    if !compound_matches(document, parent, &self.compounds[index]) {
                        return false;
                    }
                    current = parent;
                }
                Combinator::Descendant => {
                    let mut parent = document.parent(current);
                    let mut found = None;
                    while let Some(ancestor) = parent {
                        if compound_matches(document, ancestor, &self.compounds[index]) {
                            found = Some(ancestor);
                            break;
                        }
                        parent = document.parent(ancestor);
                    }
                    let Some(ancestor) = found else {
                        return false;
                    };
                    current = ancestor;
                }
            }
        }
        true
    }
}

impl CompoundSelector {
    fn parse(input: &str) -> Result<Self, ()> {
        let mut chars = input.char_indices();
        let mut tag = None;
        let mut id = None;
        let mut classes = Vec::new();

        let first = chars.next().map(|(_, ch)| ch).ok_or(())?;
        let mut rest_start = None;
        if first == '*' {
            rest_start = Some(1);
        } else if first == '.' || first == '#' {
            rest_start = Some(0);
        } else if first.is_ascii_alphabetic() || first == '-' || first == '_' {
            let mut end = first.len_utf8();
            for (offset, ch) in chars {
                if ch == '.' || ch == '#' {
                    rest_start = Some(offset);
                    break;
                }
                if !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
                    return Err(());
                }
                end = offset + ch.len_utf8();
            }
            if rest_start.is_none() {
                rest_start = Some(input.len());
            }
            tag = Some(input[..end].to_ascii_lowercase());
            let _ = end;
        } else {
            return Err(());
        }

        let mut cursor = rest_start.unwrap_or(input.len());
        while cursor < input.len() {
            let marker = input[cursor..].chars().next().ok_or(())?;
            if marker != '.' && marker != '#' {
                return Err(());
            }
            cursor += marker.len_utf8();
            let start = cursor;
            while let Some(ch) = input[cursor..].chars().next() {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    cursor += ch.len_utf8();
                } else {
                    break;
                }
            }
            if start == cursor {
                return Err(());
            }
            let value = input[start..cursor].to_string();
            if marker == '#' {
                if id.is_some() {
                    return Err(());
                }
                id = Some(value);
            } else {
                classes.push(value);
            }
        }

        Ok(Self { tag, id, classes })
    }
}

impl Declaration {
    pub fn parse(input: &str) -> Option<Self> {
        let (property_part, value_part) = split_first_top_level(input, ':')?;
        let property = property_part.trim().to_ascii_lowercase();
        if property.is_empty()
            || !property
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            return None;
        }
        let mut value = value_part.trim().to_string();
        let lower = value.to_ascii_lowercase();
        let important = lower.ends_with("!important");
        if important {
            value.truncate(value.len() - "!important".len());
            value = value.trim_end().to_string();
        }
        if value.is_empty() {
            return None;
        }
        Some(Self {
            property,
            value,
            important,
        })
    }
}

/// Parse a declaration block into declarations, skipping malformed entries.
pub fn parse_declarations(input: &str) -> Vec<Declaration> {
    split_top_level(input, ';')
        .into_iter()
        .filter_map(|part| Declaration::parse(part.trim()))
        .collect()
}

/// Parse an inline `style` attribute with the same declaration grammar.
pub fn parse_inline_style(input: &str) -> Vec<Declaration> {
    parse_declarations(input)
}

fn compound_matches(document: &Document, node: NodeId, compound: &CompoundSelector) -> bool {
    let Some(tag) = document.element_name(node) else {
        return false;
    };
    if let Some(expected) = &compound.tag {
        if tag != expected {
            return false;
        }
    }
    if let Some(id) = &compound.id {
        if document.attribute(node, "id") != Some(id.as_str()) {
            return false;
        }
    }
    if !compound.classes.is_empty() {
        let classes = document.attribute(node, "class").unwrap_or("");
        for class in &compound.classes {
            if !classes.split_ascii_whitespace().any(|item| item == class) {
                return false;
            }
        }
    }
    true
}

fn strip_comments(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(rel) = input[cursor..].find("/*") {
        let start = cursor + rel;
        output.push_str(&input[cursor..start]);
        let Some(end_rel) = input[start + 2..].find("*/") else {
            return output;
        };
        cursor = start + 2 + end_rel + 2;
    }
    output.push_str(&input[cursor..]);
    output
}

fn skip_whitespace(input: &str, mut cursor: usize) -> usize {
    while cursor < input.len() {
        let Some(ch) = input[cursor..].chars().next() else {
            break;
        };
        if !ch.is_whitespace() {
            break;
        }
        cursor += ch.len_utf8();
    }
    cursor
}

fn skip_whitespace_bytes(input: &str, mut cursor: usize) -> usize {
    while cursor < input.len() && input.as_bytes()[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    cursor
}

fn skip_at_rule(input: &str, start: usize) -> usize {
    let mut cursor = start + 1;
    let bytes = input.as_bytes();
    while cursor < bytes.len() {
        match bytes[cursor] {
            b';' => return cursor + 1,
            b'{' => {
                return find_matching_brace(input, cursor)
                    .map(|end| end + 1)
                    .unwrap_or(input.len());
            }
            _ => cursor += 1,
        }
    }
    input.len()
}

fn find_matching_brace(input: &str, open: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut cursor = open;
    let mut quote: Option<u8> = None;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if let Some(q) = quote {
            if byte == b'\\' {
                cursor += 2;
                continue;
            }
            if byte == q {
                quote = None;
            }
        } else {
            match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(cursor);
                    }
                }
                _ => {}
            }
        }
        cursor += 1;
    }
    None
}

fn split_top_level(input: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut cursor = 0;
    let mut quote: Option<char> = None;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while cursor < input.len() {
        let ch = input[cursor..].chars().next().expect("cursor is in bounds");
        if let Some(q) = quote {
            if ch == '\\' {
                cursor += ch.len_utf8();
                if cursor < input.len() {
                    cursor += input[cursor..]
                        .chars()
                        .next()
                        .expect("cursor is in bounds")
                        .len_utf8();
                }
                continue;
            }
            if ch == q {
                quote = None;
            }
            cursor += ch.len_utf8();
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if ch == separator && paren_depth == 0 && bracket_depth == 0 => {
                parts.push(&input[start..cursor]);
                start = cursor + ch.len_utf8();
            }
            _ => {}
        }
        cursor += ch.len_utf8();
    }
    parts.push(&input[start..]);
    parts
}

fn split_first_top_level(input: &str, separator: char) -> Option<(&str, &str)> {
    let parts = split_top_level(input, separator);
    if parts.len() < 2 {
        return None;
    }
    // find the first separator's byte offset so values containing the separator
    // (for example a URL) stay intact.
    let first = input.find(separator)?;
    Some((&input[..first], &input[first + separator.len_utf8()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rules_declarations_comments_and_important() {
        let sheet = Stylesheet::parse(
            "/* header */ h1, .title > span { color: red; margin: 0 !important; }",
        );
        assert_eq!(sheet.rules.len(), 1);
        let rule = &sheet.rules[0];
        assert_eq!(rule.selectors.len(), 2);
        assert_eq!(rule.selectors[0].compounds[0].tag.as_deref(), Some("h1"));
        assert_eq!(rule.selectors[1].combinators, vec![Combinator::Child]);
        assert_eq!(rule.declarations.len(), 2);
        assert!(rule.declarations[1].important);
        assert_eq!(rule.declarations[1].value, "0");
    }

    #[test]
    fn parses_type_class_id_and_universal_selectors() {
        let selector = Selector::parse("div#app.box.note > p").unwrap();
        assert_eq!(selector.compounds.len(), 2);
        assert_eq!(selector.combinators, vec![Combinator::Child]);
        assert_eq!(selector.compounds[0].tag.as_deref(), Some("div"));
        assert_eq!(selector.compounds[0].id.as_deref(), Some("app"));
        assert_eq!(selector.compounds[0].classes, vec!["box", "note"]);
        assert_eq!(selector.compounds[1].tag.as_deref(), Some("p"));
        assert_eq!(selector.specificity(), (1, 2, 2));
        let universal = Selector::parse("*").unwrap();
        assert_eq!(universal.specificity(), (0, 0, 0));
        assert!(Selector::parse("div + p").is_err());
    }

    #[test]
    fn skips_at_rules_and_invalid_selector_rules() {
        let sheet = Stylesheet::parse(
            "@media screen { p { color: red; } } @import url(x.css); div { color: blue; }",
        );
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(
            sheet.rules[0].selectors[0].compounds[0].tag.as_deref(),
            Some("div")
        );
        assert_eq!(sheet.rules[0].declarations[0].property, "color");
    }

    #[test]
    fn parses_inline_declarations_with_functions_and_quotes() {
        let declarations = parse_declarations(
            "background: url(\"a;b.png\"); font-family: 'Open Sans', sans-serif; color : teal",
        );
        assert_eq!(declarations.len(), 3);
        assert_eq!(declarations[0].value, "url(\"a;b.png\")");
        assert_eq!(declarations[1].value, "'Open Sans', sans-serif");
        assert_eq!(declarations[2].property, "color");
        assert_eq!(declarations[2].value, "teal");
    }
}
