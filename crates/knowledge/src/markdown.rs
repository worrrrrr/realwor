use std::collections::BTreeSet;

use crate::error::{KnowledgeError, Result};

/// A heading extracted from a Markdown body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    /// 1-based line number in the body.
    pub line: usize,
}

/// Kind of link found in a note body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Wiki,
    Markdown,
}

/// A link extracted from a Markdown body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub target: String,
    pub label: Option<String>,
    pub line: usize,
    pub kind: LinkKind,
}

/// Summary statistics for a note body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentStats {
    pub chars: usize,
    pub words: usize,
    pub lines: usize,
    pub headings: usize,
    pub links: usize,
    pub tags: usize,
    pub reading_minutes: u32,
}

/// Convert any title into a filesystem-safe slug while preserving Unicode
/// letters (including Thai vowels and tone marks).
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in input.trim().chars() {
        if is_slug_char(c) {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            for lower in c.to_lowercase() {
                out.push(lower);
            }
        } else {
            pending_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        return "untitled".to_string();
    }
    truncate_chars(&trimmed, 120).trim_matches('-').to_string()
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    value.chars().take(max_chars).collect()
}

fn is_slug_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c as u32,
            0x0300..=0x036F // combining diacritics
                | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E // Thai marks
                | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
        )
}

/// Validate a note slug for safe storage inside a category directory.
pub fn validate_slug(slug: &str) -> Result<()> {
    if slug.is_empty() {
        return Err(KnowledgeError::InvalidSlug(slug.to_string()));
    }
    if slug.chars().count() > 200 {
        return Err(KnowledgeError::InvalidSlug(slug.to_string()));
    }
    if slug == "." || slug == ".." {
        return Err(KnowledgeError::InvalidSlug(slug.to_string()));
    }
    if !slug
        .chars()
        .all(|c| is_slug_char(c) || c == '-' || c == '_')
    {
        return Err(KnowledgeError::InvalidSlug(slug.to_string()));
    }
    Ok(())
}

/// Normalise a tag: trim, drop a leading `#`, lower-case and replace
/// whitespace runs with hyphens.
pub fn normalize_tag(tag: &str) -> String {
    let trimmed = tag.trim().trim_start_matches('#');
    let mut out = String::new();
    let mut pending_dash = false;
    for c in trimmed.chars() {
        if c.is_whitespace() {
            pending_dash = true;
        } else {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            for lower in c.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn is_fence_close(line: &str, marker: char, len: usize) -> bool {
    let trimmed = line.trim();
    let count = trimmed.chars().take_while(|&c| c == marker).count();
    count >= len && trimmed[count..].trim().is_empty()
}

/// Extract ATX and setext headings, skipping fenced code blocks.
pub fn outline(body: &str) -> Vec<OutlineEntry> {
    let lines: Vec<&str> = body.lines().collect();
    let mut entries = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut index = 0usize;
    while index < lines.len() {
        let line = lines[index];
        if let Some((marker, len)) = fence {
            if is_fence_close(line, marker, len) {
                fence = None;
            }
            index += 1;
            continue;
        }
        if let Some(marker) = fence_marker(line) {
            fence = Some(marker);
            index += 1;
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count();
            if (1..=6).contains(&level) {
                let rest = &trimmed[level..];
                if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
                    let title = rest.trim().trim_end_matches('#').trim_end().to_string();
                    if !title.is_empty() {
                        entries.push(OutlineEntry {
                            level: level as u8,
                            title,
                            line: index + 1,
                        });
                    }
                    index += 1;
                    continue;
                }
            }
        }
        // Setext heading: a non-empty line followed by === or ---.
        if !trimmed.trim().is_empty() && index + 1 < lines.len() {
            let next = lines[index + 1].trim();
            let underline_all =
                |ch: char| next.len() >= 2 && next.chars().all(|c| c == ch || c == ' ');
            if underline_all('=') {
                entries.push(OutlineEntry {
                    level: 1,
                    title: line.trim().to_string(),
                    line: index + 1,
                });
                index += 2;
                continue;
            }
            if underline_all('-') {
                entries.push(OutlineEntry {
                    level: 2,
                    title: line.trim().to_string(),
                    line: index + 1,
                });
                index += 2;
                continue;
            }
        }
        index += 1;
    }
    entries
}

/// Mask inline code spans with spaces while preserving byte length so that
/// link/tag scanners keep working with indices from the original line.
fn mask_inline_code(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut masked = bytes.to_vec();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut run = 1usize;
            while i + run < bytes.len() && bytes[i + run] == b'`' {
                run += 1;
            }
            let mut j = i + run;
            let mut found = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let mut close_run = 1usize;
                    while j + close_run < bytes.len() && bytes[j + close_run] == b'`' {
                        close_run += 1;
                    }
                    if close_run == run {
                        found = Some(j + close_run);
                        break;
                    }
                    j += close_run;
                } else {
                    j += 1;
                }
            }
            if let Some(end) = found {
                for byte in masked.iter_mut().take(end).skip(i) {
                    *byte = b' ';
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    // Every original multi-byte sequence was replaced byte-for-byte with ASCII
    // spaces, so the result is always valid UTF-8.
    String::from_utf8(masked).unwrap_or_default()
}

fn without_fences(body: &str) -> Vec<(usize, &str, String)> {
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (index, line) in body.lines().enumerate() {
        if let Some((marker, len)) = fence {
            if is_fence_close(line, marker, len) {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = fence_marker(line) {
            fence = Some(marker);
            continue;
        }
        out.push((index + 1, line, mask_inline_code(line)));
    }
    out
}

/// Extract `[[wiki links]]` (including `![[embeds]]`) from a Markdown body.
pub fn wiki_links(body: &str) -> Vec<Link> {
    let mut links = Vec::new();
    for (line_no, original, masked) in without_fences(body) {
        let mut search_from = 0usize;
        while let Some(rel) = masked[search_from..].find("[[") {
            let start = search_from + rel;
            let Some(close_rel) = masked[start + 2..].find("]]") else {
                break;
            };
            let inner_start = start + 2;
            let inner_end = start + 2 + close_rel;
            let inner = &original[inner_start..inner_end];
            let (target, label) = match inner.split_once('|') {
                Some((target, label)) => (
                    target.trim(),
                    Some(label.trim().to_string()).filter(|s| !s.is_empty()),
                ),
                None => (inner.trim(), None),
            };
            if !target.is_empty() {
                links.push(Link {
                    target: target.to_string(),
                    label,
                    line: line_no,
                    kind: LinkKind::Wiki,
                });
            }
            search_from = inner_end + 2;
        }
    }
    links
}

/// Extract standard `[label](target)` Markdown links (images are ignored).
pub fn markdown_links(body: &str) -> Vec<Link> {
    let mut links = Vec::new();
    for (line_no, original, masked) in without_fences(body) {
        let mut search_from = 0usize;
        while let Some(rel) = masked[search_from..].find("](") {
            let close_bracket = search_from + rel;
            let open_bracket = match masked[..close_bracket].rfind('[') {
                Some(index) => index,
                None => {
                    search_from = close_bracket + 2;
                    continue;
                }
            };
            if open_bracket > 0 && masked.as_bytes()[open_bracket - 1] == b'!' {
                search_from = close_bracket + 2;
                continue;
            }
            // Skip if this bracket belongs to a wiki link `[[...]]`.
            if open_bracket > 0 && masked.as_bytes()[open_bracket - 1] == b'[' {
                search_from = close_bracket + 2;
                continue;
            }
            let Some(close_paren_rel) = masked[close_bracket + 2..].find(')') else {
                break;
            };
            let target_start = close_bracket + 2;
            let target_end = close_bracket + 2 + close_paren_rel;
            let target = original[target_start..target_end].trim();
            if !target.is_empty()
                && !target.starts_with("http://")
                && !target.starts_with("https://")
            {
                let label = original[open_bracket + 1..close_bracket].trim();
                links.push(Link {
                    target: target.to_string(),
                    label: Some(label.to_string()).filter(|s| !s.is_empty()),
                    line: line_no,
                    kind: LinkKind::Markdown,
                });
            }
            search_from = target_end + 1;
        }
    }
    links
}

/// Extract inline `#tags` that are not inside code blocks, inline code or headings.
pub fn inline_tags(body: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for (_, original, masked) in without_fences(body) {
        // Headings start with '#' followed by space, which cannot be a tag.
        let bytes = masked.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let prev = if i == 0 {
                    None
                } else {
                    original[..i].chars().last()
                };
                let boundary = match prev {
                    None => true,
                    Some(c) => c.is_whitespace() || matches!(c, '(' | '[' | '|' | '>' | ','),
                };
                if boundary {
                    let mut end = i + 1;
                    while end < bytes.len() {
                        let ch = original[end..].chars().next().unwrap_or(' ');
                        if ch.is_alphanumeric()
                            || matches!(ch, '_' | '-')
                            || matches!(ch as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
                        {
                            end += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    let tag = &original[i + 1..end];
                    if !tag.is_empty()
                        && tag
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphabetic() || c == '_')
                    {
                        tags.push(normalize_tag(tag));
                    }
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
    }
    tags
}

/// Collect unique tags preserving first-seen order.
pub fn merge_tags(frontmatter_tags: &[String], body: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for tag in frontmatter_tags
        .iter()
        .map(|t| normalize_tag(t))
        .chain(inline_tags(body))
    {
        if !tag.is_empty() && seen.insert(tag.clone()) {
            out.push(tag);
        }
    }
    out
}

/// Compute body statistics used in note summaries and search rankings.
pub fn document_stats(body: &str) -> DocumentStats {
    let chars = body.chars().count();
    let words = body.split_whitespace().count();
    let lines = if body.is_empty() {
        0
    } else {
        body.lines().count()
    };
    let headings = outline(body).len();
    let links = wiki_links(body).len() + markdown_links(body).len();
    let tags = inline_tags(body).len();
    let minutes_by_words = words.div_ceil(200);
    let minutes_by_chars = chars.div_ceil(1000);
    let reading_minutes = if chars == 0 {
        0
    } else {
        minutes_by_words.max(minutes_by_chars).max(1) as u32
    };
    DocumentStats {
        chars,
        words,
        lines,
        headings,
        links,
        tags,
        reading_minutes,
    }
}

/// Extract the first H1 title from a Markdown body, if any.
pub(crate) fn first_heading(body: &str) -> Option<String> {
    outline(body)
        .into_iter()
        .find(|entry| entry.level == 1)
        .map(|entry| entry.title)
}

/// Convert a slug into a readable fallback title.
pub(crate) fn title_from_slug(slug: &str) -> String {
    let words: Vec<String> = slug
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "Untitled".to_string()
    } else {
        words.join(" ")
    }
}

/// Case-insensitive substring search that returns a byte index into `haystack`.
pub(crate) fn find_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    if needle_lower.is_empty() {
        return None;
    }
    let mut lower = String::with_capacity(haystack.len());
    let mut map: Vec<(usize, usize)> = Vec::new();
    for (byte_index, ch) in haystack.char_indices() {
        map.push((lower.len(), byte_index));
        for c in ch.to_lowercase() {
            lower.push(c);
        }
    }
    let lower_index = lower.find(needle_lower)?;
    let original = map
        .binary_search_by_key(&lower_index, |&(lower_pos, _)| lower_pos)
        .map(|idx| map[idx].1)
        .unwrap_or_else(|_| {
            map.first()
                .map(|&(_, original_pos)| original_pos)
                .unwrap_or(0)
        });
    Some(original)
}
