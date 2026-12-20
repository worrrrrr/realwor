use std::collections::BTreeMap;

use crate::error::{KnowledgeError, Result};
use crate::model::{Frontmatter, MetaValue, Status};

const KNOWN_KEYS: &[&str] = &[
    "title",
    "description",
    "tags",
    "version",
    "status",
    "author",
    "model",
    "tools",
    "skills",
    "created",
    "updated",
];

const RESERVED_KEYS: &[&str] = &["category", "slug"];

/// Split a raw Markdown document into optional frontmatter and body.
///
/// Frontmatter is only recognised when the very first line is `---`.
/// The body returned after the closing delimiter keeps its exact content,
/// except that a single blank separator line is removed (matching what
/// [`Note::render`](crate::Note::render) writes).
pub fn split_frontmatter(input: &str) -> (Option<&str>, &str) {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let (first_end, first_next) = line_bounds(input, 0);
    if input[0..first_end].trim() != "---" {
        return (None, input);
    }
    let fm_start = first_next;
    let mut pos = first_next;
    while pos < input.len() {
        let (content_end, next) = line_bounds(input, pos);
        let line = input[pos..content_end].trim();
        if line == "---" || line == "..." {
            let raw_body = &input[next..];
            let body = raw_body
                .strip_prefix("\r\n")
                .or_else(|| raw_body.strip_prefix('\n'))
                .unwrap_or(raw_body);
            return (Some(&input[fm_start..pos]), body);
        }
        pos = next;
    }
    // No closing delimiter: treat everything as body so nothing is lost.
    (None, input)
}

fn line_bounds(input: &str, start: usize) -> (usize, usize) {
    match input[start..].find('\n') {
        Some(offset) => {
            let end = start + offset;
            let content_end = if end > start && input.as_bytes()[end - 1] == b'\r' {
                end - 1
            } else {
                end
            };
            (content_end, end + 1)
        }
        None => (input.len(), input.len()),
    }
}

impl Frontmatter {
    /// Parse the inner text of a frontmatter block (without `---` fences).
    pub fn parse(raw: &str) -> Result<Self> {
        let mut fm = Frontmatter::default();
        let lines: Vec<&str> = raw.lines().collect();
        let mut i = 0usize;
        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                i += 1;
                continue;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                return Err(KnowledgeError::frontmatter(format!(
                    "line {}: unexpected indented line without a key",
                    i + 1
                )));
            }
            let Some((key_raw, value_raw)) = line.split_once(':') else {
                return Err(KnowledgeError::frontmatter(format!(
                    "line {}: expected 'key: value', found '{line}'",
                    i + 1
                )));
            };
            let key = key_raw.trim();
            validate_key(key)?;
            let value = value_raw.trim();

            if is_block_scalar(value) {
                let literal = value.starts_with('|');
                let mut block: Vec<&str> = Vec::new();
                i += 1;
                while i < lines.len() {
                    let current = lines[i];
                    if current.trim().is_empty() {
                        block.push("");
                        i += 1;
                    } else if current.starts_with(' ') || current.starts_with('\t') {
                        block.push(current);
                        i += 1;
                    } else {
                        break;
                    }
                }
                while block.last() == Some(&"") {
                    block.pop();
                }
                let indent = block
                    .iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.len() - l.trim_start().len())
                    .min()
                    .unwrap_or(0);
                let stripped: Vec<&str> = block
                    .iter()
                    .map(|l| {
                        if l.len() >= indent {
                            &l[indent..]
                        } else {
                            l.trim_start()
                        }
                    })
                    .collect();
                let text = if literal {
                    stripped.join("\n")
                } else {
                    fold_lines(&stripped)
                };
                assign(&mut fm, key, MetaValue::Text(text))?;
                continue;
            }

            if value.is_empty() {
                // Look ahead for an indented block list (`  - item`).
                let mut j = i + 1;
                while j < lines.len() && lines[j].trim().is_empty() {
                    j += 1;
                }
                let is_block_list = j < lines.len()
                    && (lines[j].starts_with(' ') || lines[j].starts_with('\t'))
                    && (lines[j].trim_start() == "-" || lines[j].trim_start().starts_with("- "));
                if is_block_list {
                    let mut items = Vec::new();
                    while j < lines.len() {
                        let current = lines[j];
                        if current.trim().is_empty() {
                            j += 1;
                            continue;
                        }
                        if !(current.starts_with(' ') || current.starts_with('\t')) {
                            break;
                        }
                        let item = current.trim_start();
                        if let Some(rest) = item.strip_prefix("- ") {
                            items.push(parse_scalar(rest.trim())?);
                        } else if item == "-" {
                            items.push(String::new());
                        } else {
                            return Err(KnowledgeError::frontmatter(format!(
                                "line {}: expected list item starting with '- '",
                                j + 1
                            )));
                        }
                        j += 1;
                    }
                    assign(&mut fm, key, MetaValue::List(items))?;
                    i = j;
                } else {
                    assign(&mut fm, key, MetaValue::Text(String::new()))?;
                    i += 1;
                }
                continue;
            }

            if value.starts_with('[') {
                if !value.ends_with(']') {
                    return Err(KnowledgeError::frontmatter(format!(
                        "line {}: unterminated inline list for '{key}'",
                        i + 1
                    )));
                }
                let items = parse_inline_list(&value[1..value.len() - 1])?;
                assign(&mut fm, key, MetaValue::List(items))?;
            } else {
                let scalar = parse_scalar(value)?;
                // List fields supplied as a single scalar are accepted and split on commas.
                if matches!(key, "tags" | "tools" | "skills") && scalar.contains(',') {
                    let items = scalar
                        .split(',')
                        .map(|part| part.trim().to_string())
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>();
                    assign(&mut fm, key, MetaValue::List(items))?;
                } else {
                    assign(&mut fm, key, MetaValue::Text(scalar))?;
                }
            }
            i += 1;
        }
        Ok(fm)
    }

    /// Serialise frontmatter fields as `key: value` lines (no fences).
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out);
        out
    }

    pub(crate) fn write_into(&self, out: &mut String) {
        write_text(out, "title", &self.title);
        if let Some(description) = &self.description {
            write_text(out, "description", description);
        }
        if !self.tags.is_empty() {
            write_list(out, "tags", &self.tags);
        }
        write_text(out, "status", self.status.as_str());
        if let Some(version) = &self.version {
            write_text(out, "version", version);
        }
        if let Some(author) = &self.author {
            write_text(out, "author", author);
        }
        if let Some(model) = &self.model {
            write_text(out, "model", model);
        }
        if !self.tools.is_empty() {
            write_list(out, "tools", &self.tools);
        }
        if !self.skills.is_empty() {
            write_list(out, "skills", &self.skills);
        }
        if let Some(created) = &self.created {
            write_text(out, "created", created);
        }
        if let Some(updated) = &self.updated {
            write_text(out, "updated", updated);
        }
        for (key, value) in &self.extra {
            if KNOWN_KEYS.contains(&key.as_str()) || RESERVED_KEYS.contains(&key.as_str()) {
                continue;
            }
            match value {
                MetaValue::Text(text) => write_text(out, key, text),
                MetaValue::List(items) => write_list(out, key, items),
            }
        }
    }
}

fn write_text(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(": ");
    out.push_str(&quote_scalar(value));
    out.push('\n');
}

fn write_list(out: &mut String, key: &str, items: &[String]) {
    out.push_str(key);
    out.push_str(": [");
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&quote_scalar(item));
    }
    out.push_str("]\n");
}

fn is_block_scalar(value: &str) -> bool {
    matches!(value, "|" | "|-" | "|+" | ">" | ">-" | ">+")
}

fn fold_lines(lines: &[&str]) -> String {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push(line.trim());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    paragraphs.join("\n")
}

fn assign(fm: &mut Frontmatter, key: &str, value: MetaValue) -> Result<()> {
    match key {
        "title" => {
            if let MetaValue::Text(text) = value {
                fm.title = text;
            } else {
                return Err(KnowledgeError::frontmatter("'title' must be a string"));
            }
        }
        "description" => {
            if let MetaValue::Text(text) = value {
                fm.description = if text.is_empty() { None } else { Some(text) };
            } else {
                return Err(KnowledgeError::frontmatter(
                    "'description' must be a string",
                ));
            }
        }
        "version" => fm.version = optional_text(value)?,
        "author" => fm.author = optional_text(value)?,
        "model" => fm.model = optional_text(value)?,
        "created" => fm.created = optional_text(value)?,
        "updated" => fm.updated = optional_text(value)?,
        "status" => {
            let MetaValue::Text(text) = value else {
                return Err(KnowledgeError::frontmatter("'status' must be a string"));
            };
            fm.status = Status::parse(&text)
                .ok_or_else(|| KnowledgeError::frontmatter(format!("unknown status '{text}'")))?;
        }
        "tags" => fm.tags = list_value(value, "tags")?,
        "tools" => fm.tools = list_value(value, "tools")?,
        "skills" => fm.skills = list_value(value, "skills")?,
        "category" | "slug" => {
            // Reserved keys live in the file path; ignore when reading.
        }
        other => {
            fm.extra.insert(other.to_string(), value);
        }
    }
    Ok(())
}

fn optional_text(value: MetaValue) -> Result<Option<String>> {
    match value {
        MetaValue::Text(text) => Ok(if text.is_empty() { None } else { Some(text) }),
        MetaValue::List(_) => Err(KnowledgeError::frontmatter("expected a string value")),
    }
}

fn list_value(value: MetaValue, field: &str) -> Result<Vec<String>> {
    match value {
        MetaValue::List(items) => Ok(items
            .into_iter()
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect()),
        MetaValue::Text(text) => {
            if text.trim().is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![text.trim().to_string()])
            }
        }
    }
    .map_err(|e: KnowledgeError| match e {
        KnowledgeError::InvalidFrontmatter { message, .. } => {
            KnowledgeError::frontmatter(format!("'{field}': {message}"))
        }
        other => other,
    })
}

fn validate_key(key: &str) -> Result<()> {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return Err(KnowledgeError::frontmatter("empty key"));
    };
    if !(first.is_alphanumeric() || first == '_' || first == '-') {
        return Err(KnowledgeError::frontmatter(format!("invalid key '{key}'")));
    }
    if !chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return Err(KnowledgeError::frontmatter(format!("invalid key '{key}'")));
    }
    Ok(())
}

pub(crate) fn valid_extra_key(key: &str) -> bool {
    validate_key(key).is_ok() && !KNOWN_KEYS.contains(&key) && !RESERVED_KEYS.contains(&key)
}

fn parse_scalar(raw: &str) -> Result<String> {
    let value = raw.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        let inner = &value[1..value.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return Ok(out);
    }
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        let inner = &value[1..value.len() - 1];
        return Ok(inner.replace("''", "'"));
    }
    if (value.starts_with('"') && !value.ends_with('"'))
        || (value.starts_with('\'') && !value.ends_with('\''))
    {
        return Err(KnowledgeError::frontmatter(format!(
            "unterminated quoted value: {value}"
        )));
    }
    Ok(value.to_string())
}

fn parse_inline_list(inner: &str) -> Result<Vec<String>> {
    if inner.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') => {
                current.push(c);
                if c == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else if c == '"' {
                    quote = None;
                }
            }
            Some('\'') => {
                current.push(c);
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        // Doubled single quote represents a literal quote.
                        current.push(chars.next().unwrap());
                    } else {
                        quote = None;
                    }
                }
            }
            Some(_) => unreachable!(),
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    current.push(c);
                }
                ',' => {
                    let item = parse_scalar(current.trim())?;
                    if !item.is_empty() || !current.trim().is_empty() {
                        items.push(item);
                    }
                    current.clear();
                }
                other => current.push(other),
            },
        }
    }
    if quote.is_some() {
        return Err(KnowledgeError::frontmatter(
            "unterminated quote in inline list",
        ));
    }
    let tail = current.trim();
    if !tail.is_empty() {
        items.push(parse_scalar(tail)?);
    }
    Ok(items)
}

fn quote_scalar(value: &str) -> String {
    if !needs_quoting(value) {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn needs_quoting(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    if value.starts_with(' ') || value.ends_with(' ') {
        return true;
    }
    if value.contains(':')
        || value.contains('#')
        || value.contains('"')
        || value.contains('\'')
        || value.contains('\\')
        || value.contains('\n')
        || value.contains('\r')
        || value.contains('\t')
        || value.contains('[')
        || value.contains(']')
        || value.contains('{')
        || value.contains('}')
        || value.contains(',')
    {
        return true;
    }
    let first = value.chars().next().unwrap_or(' ');
    if matches!(
        first,
        '-' | '?' | ':' | '!' | '&' | '*' | '|' | '>' | '%' | '@' | '`' | '~'
    ) {
        return true;
    }
    matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off"
    )
}

/// Read a top-level scalar from a raw Markdown document's frontmatter without
/// fully parsing it. Used only to infer a category during import.
pub(crate) fn peek_scalar(raw: &str, wanted: &str) -> Option<String> {
    let (fm, _) = split_frontmatter(raw);
    let fm = fm?;
    for line in fm.lines() {
        let line = line.trim_end();
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case(wanted) {
            let value = value.trim();
            if value.is_empty() {
                return None;
            }
            return parse_scalar(value).ok();
        }
    }
    None
}

/// Build a frontmatter string from arbitrary key/value pairs (used by tests and tools).
pub fn render_extra_map(extra: &BTreeMap<String, MetaValue>) -> String {
    let mut out = String::new();
    for (key, value) in extra {
        if !valid_extra_key(key) {
            continue;
        }
        match value {
            MetaValue::Text(text) => {
                out.push_str(key);
                out.push_str(": ");
                out.push_str(&quote_scalar(text));
                out.push('\n');
            }
            MetaValue::List(items) => write_list(&mut out, key, items),
        }
    }
    out
}
