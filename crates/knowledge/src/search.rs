use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::error::Result;
use crate::markdown::{document_stats, normalize_tag};
use crate::model::{body_snippet, Category, Note, NoteId, Status};
use crate::store::KnowledgeBase;

/// A parsed search query.
///
/// Supported syntax:
/// - free terms: `markdown search` (all terms must match)
/// - phrases: `"exact phrase"`
/// - exclusions: `-draft` (note is skipped if the term is present)
/// - filters: `category:prompt`, `tag:research`, `status:active`
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    pub raw: String,
    pub terms: Vec<String>,
    pub phrases: Vec<String>,
    pub exclude: Vec<String>,
    pub categories: Vec<Category>,
    pub tags: Vec<String>,
    pub statuses: Vec<Status>,
    pub limit: Option<usize>,
    pub offset: usize,
}

impl SearchQuery {
    pub fn new(input: impl Into<String>) -> Self {
        parse_query(&input.into())
    }

    pub fn in_category(mut self, category: Category) -> Self {
        self.categories.push(category);
        self
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(normalize_tag(&tag.into()));
        self
    }

    pub fn with_status(mut self, status: Status) -> Self {
        self.statuses.push(status);
        self
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn with_offset(mut self, offset: usize) -> Self {
        self.offset = offset;
        self
    }

    pub fn has_text(&self) -> bool {
        !self.terms.is_empty() || !self.phrases.is_empty()
    }
}

/// Parse query string into filters, terms, phrases and exclusions.
pub fn parse_query(input: &str) -> SearchQuery {
    let mut query = SearchQuery {
        raw: input.to_string(),
        ..SearchQuery::default()
    };
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let mut negated = false;
        if chars[i] == '-' && i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
            negated = true;
            i += 1;
        }
        if i >= chars.len() {
            break;
        }

        // Try a filter prefix such as `category:prompt`, `tag:research` or
        // `tag:"deep work"` (optionally negated).
        if let Some((key, value, next)) = try_parse_filter(&chars, i) {
            if !value.is_empty() {
                apply_filter(&mut query, &key, &value, negated);
                i = next;
                continue;
            }
        }

        let token: String;
        let is_phrase: bool;
        if chars[i] == '"' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            token = chars[start..i].iter().collect();
            if i < chars.len() && chars[i] == '"' {
                i += 1;
            }
            is_phrase = true;
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            token = chars[start..i].iter().collect();
            is_phrase = false;
        }
        let lowered = token.trim().to_lowercase();
        if lowered.is_empty() {
            continue;
        }
        if negated {
            query.exclude.push(lowered);
        } else if is_phrase {
            query.phrases.push(lowered);
        } else {
            query.terms.push(lowered);
        }
    }
    query
}

fn try_parse_filter(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let mut i = start;
    if i >= chars.len() || !chars[i].is_ascii_alphabetic() {
        return None;
    }
    while i < chars.len() && chars[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i >= chars.len() || chars[i] != ':' {
        return None;
    }
    let key: String = chars[start..i].iter().collect();
    if !matches!(key.as_str(), "category" | "cat" | "tag" | "tags" | "status") {
        return None;
    }
    i += 1;
    if i >= chars.len() || chars[i].is_whitespace() {
        return None;
    }
    let value;
    if chars[i] == '"' {
        i += 1;
        let value_start = i;
        while i < chars.len() && chars[i] != '"' {
            i += 1;
        }
        value = chars[value_start..i].iter().collect();
        if i < chars.len() && chars[i] == '"' {
            i += 1;
        }
    } else {
        let value_start = i;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        value = chars[value_start..i].iter().collect();
    }
    Some((key, value, i))
}

fn apply_filter(query: &mut SearchQuery, key: &str, value: &str, negated: bool) {
    if negated {
        query
            .exclude
            .push(format!("{key}:{}", value.to_lowercase()));
        return;
    }
    match key {
        "category" | "cat" => {
            if let Some(category) = Category::parse(value) {
                if !query.categories.contains(&category) {
                    query.categories.push(category);
                }
            } else {
                query.terms.push(value.to_lowercase());
            }
        }
        "tag" | "tags" => {
            let tag = normalize_tag(value);
            if !tag.is_empty() && !query.tags.contains(&tag) {
                query.tags.push(tag);
            }
        }
        "status" => {
            if let Some(status) = Status::parse(value) {
                if !query.statuses.contains(&status) {
                    query.statuses.push(status);
                }
            } else {
                query.terms.push(value.to_lowercase());
            }
        }
        _ => {}
    }
}

/// One ranked search hit.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub id: NoteId,
    pub title: String,
    pub category: Category,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub status: Status,
    pub score: f64,
    pub snippet: String,
    pub matched_terms: Vec<String>,
    pub path: Option<PathBuf>,
    pub chars: usize,
}

/// Full search response including total count before pagination.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResults {
    pub query: SearchQuery,
    pub total: usize,
    pub hits: Vec<SearchHit>,
}

impl KnowledgeBase {
    /// Search all notes using the full query syntax.
    pub fn search(&self, input: &str) -> Result<SearchResults> {
        self.search_query(&SearchQuery::new(input))
    }

    /// Search with a pre-built [`SearchQuery`].
    pub fn search_query(&self, query: &SearchQuery) -> Result<SearchResults> {
        let notes = self.load_all()?;
        let mut hits: Vec<(f64, SearchHit)> = Vec::new();
        for note in &notes {
            if let Some(hit) = score_note(note, query) {
                hits.push(hit);
            }
        }
        hits.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        let total = hits.len();
        let start = query.offset.min(total);
        let end = match query.limit {
            Some(limit) => (start + limit).min(total),
            None => total,
        };
        let page = hits
            .into_iter()
            .skip(start)
            .take(end - start)
            .map(|(_, hit)| hit)
            .collect();
        Ok(SearchResults {
            query: query.clone(),
            total,
            hits: page,
        })
    }
}

fn score_note(note: &Note, query: &SearchQuery) -> Option<(f64, SearchHit)> {
    if !query.categories.is_empty() && !query.categories.contains(&note.category) {
        return None;
    }
    if !query.statuses.is_empty() && !query.statuses.contains(&note.frontmatter.status) {
        return None;
    }
    let tags = note.tags();
    if !query.tags.is_empty() {
        for required in &query.tags {
            let matched = tags.iter().any(|tag| {
                tag == required
                    || tag.starts_with(&format!("{required}/"))
                    || required.starts_with(&format!("{tag}/"))
            });
            if !matched {
                return None;
            }
        }
    }

    let title_l = note.frontmatter.title.to_lowercase();
    let desc_l = note
        .frontmatter
        .description
        .as_deref()
        .unwrap_or("")
        .to_lowercase();
    let slug_l = note.slug.to_lowercase();
    let body_l = note.body.to_lowercase();
    let tags_l: Vec<String> = tags.iter().map(|t| t.to_lowercase()).collect();
    let headings_l: Vec<String> = note
        .outline()
        .into_iter()
        .map(|entry| entry.title.to_lowercase())
        .collect();
    let headings_blob = headings_l.join("\n");
    let mut haystack = String::new();
    haystack.push_str(&title_l);
    haystack.push('\n');
    haystack.push_str(&desc_l);
    haystack.push('\n');
    haystack.push_str(&tags_l.join(" "));
    haystack.push('\n');
    haystack.push_str(&slug_l);
    haystack.push('\n');
    haystack.push_str(&body_l);

    // Exclusion and filter-style exclusions (e.g. -category:tool).
    for excluded in &query.exclude {
        if excluded.starts_with("category:") || excluded.starts_with("cat:") {
            let value = excluded.split_once(':').map(|(_, v)| v).unwrap_or("");
            if Category::parse(value) == Some(note.category) {
                return None;
            }
            continue;
        }
        if excluded.starts_with("tag:") || excluded.starts_with("tags:") {
            let value = excluded.split_once(':').map(|(_, v)| v).unwrap_or("");
            let wanted = normalize_tag(value);
            if tags_l.contains(&wanted) {
                return None;
            }
            continue;
        }
        if excluded.starts_with("status:") {
            let value = excluded.split_once(':').map(|(_, v)| v).unwrap_or("");
            if Status::parse(value) == Some(note.frontmatter.status) {
                return None;
            }
            continue;
        }
        if haystack.contains(excluded) {
            return None;
        }
    }

    // Every positive term and phrase must occur somewhere (AND semantics).
    for term in &query.terms {
        if !haystack.contains(term) {
            return None;
        }
    }
    for phrase in &query.phrases {
        if !haystack.contains(phrase) {
            return None;
        }
    }

    let mut score = 0.0f64;
    let mut matched_terms: Vec<String> = Vec::new();
    let mut seen_matched = BTreeSet::new();

    for term in &query.terms {
        let title_count = count_occurrences(&title_l, term);
        if title_count > 0 {
            score += 14.0 + 4.0 * (title_count.min(3) as f64 - 1.0);
        }
        if title_l == *term {
            score += 10.0;
        }
        let tag_match = tags_l
            .iter()
            .any(|tag| tag == term || tag.starts_with(&format!("{term}/")) || tag.contains(term));
        if tag_match {
            score += 9.0;
        }
        if slug_l.contains(term) {
            score += 5.0;
        }
        let desc_count = count_occurrences(&desc_l, term);
        if desc_count > 0 {
            score += 4.0 + 1.5 * (desc_count.min(3) as f64 - 1.0);
        }
        let heading_count = count_occurrences(&headings_blob, term);
        if heading_count > 0 {
            score += 3.0 * heading_count.min(3) as f64;
        }
        let body_count = count_occurrences(&body_l, term);
        if body_count > 0 {
            score += 1.2 * (1.0 + ((body_count.min(10) - 1) as f64).ln_1p());
        }
        if seen_matched.insert(term.clone()) {
            matched_terms.push(term.clone());
        }
    }

    for phrase in &query.phrases {
        if count_occurrences(&title_l, phrase) > 0 {
            score += 12.0;
        }
        if desc_l.contains(phrase) {
            score += 4.0;
        }
        if tags_l.iter().any(|tag| tag.contains(phrase)) {
            score += 6.0;
        }
        let body_count = count_occurrences(&body_l, phrase);
        if body_count > 0 {
            score += 2.5 * body_count.min(8) as f64;
        }
        if seen_matched.insert(phrase.clone()) {
            matched_terms.push(phrase.clone());
        }
    }

    if !query.terms.is_empty() || !query.phrases.is_empty() {
        let raw_lower = query.raw.trim().to_lowercase();
        if title_l == raw_lower {
            score += 20.0;
        }
        // No terms means a filter-only query, where every match ties.
        if score == 0.0 {
            score = 0.5;
        }
    }

    let snippet_terms: Vec<String> = query
        .phrases
        .iter()
        .chain(query.terms.iter())
        .cloned()
        .collect();
    let snippet = body_snippet(&note.body, &snippet_terms);
    let stats = document_stats(&note.body);
    let hit = SearchHit {
        id: note.id(),
        title: note.frontmatter.title.clone(),
        category: note.category,
        description: note.frontmatter.description.clone(),
        tags,
        status: note.frontmatter.status,
        score,
        snippet,
        matched_terms,
        path: note.path.clone(),
        chars: stats.chars,
    };
    Some((score, hit))
}

fn count_occurrences(haystack_lower: &str, needle_lower: &str) -> usize {
    if needle_lower.is_empty() {
        return 0;
    }
    haystack_lower.matches(needle_lower).count()
}
