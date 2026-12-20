use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use crate::error::{KnowledgeError, Result};
use crate::frontmatter::{self, valid_extra_key};
use crate::markdown::{
    self, document_stats, find_case_insensitive, merge_tags, normalize_tag, outline, slugify,
    validate_slug, wiki_links, DocumentStats, Link, OutlineEntry,
};
use crate::util::today_utc;

/// The four first-class knowledge categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Prompt,
    Agent,
    Skill,
    Tool,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::Prompt,
        Category::Agent,
        Category::Skill,
        Category::Tool,
    ];

    pub fn all() -> &'static [Category] {
        &Self::ALL
    }

    /// Directory name used on disk (plural).
    pub fn dir_name(self) -> &'static str {
        match self {
            Category::Prompt => "prompts",
            Category::Agent => "agents",
            Category::Skill => "skills",
            Category::Tool => "tools",
        }
    }

    /// Human readable singular name.
    pub fn singular(self) -> &'static str {
        match self {
            Category::Prompt => "prompt",
            Category::Agent => "agent",
            Category::Skill => "skill",
            Category::Tool => "tool",
        }
    }

    /// Parse singular, plural or alternative spellings case-insensitively.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "prompt" | "prompts" => Some(Category::Prompt),
            "agent" | "agents" => Some(Category::Agent),
            "skill" | "skills" => Some(Category::Skill),
            "tool" | "tools" => Some(Category::Tool),
            _ => None,
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.singular())
    }
}

impl FromStr for Category {
    type Err = KnowledgeError;

    fn from_str(s: &str) -> Result<Self> {
        Category::parse(s).ok_or_else(|| KnowledgeError::InvalidCategory(s.to_string()))
    }
}

/// Lifecycle status of a knowledge asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Status {
    Draft,
    #[default]
    Active,
    Archived,
    Deprecated,
}

impl Status {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "draft" => Some(Status::Draft),
            "active" => Some(Status::Active),
            "archived" => Some(Status::Archived),
            "deprecated" => Some(Status::Deprecated),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Draft => "draft",
            Status::Active => "active",
            Status::Archived => "archived",
            Status::Deprecated => "deprecated",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Status {
    type Err = KnowledgeError;

    fn from_str(s: &str) -> Result<Self> {
        Status::parse(s).ok_or_else(|| {
            KnowledgeError::frontmatter(format!(
                "unknown status '{}': expected draft, active, archived or deprecated",
                s.trim()
            ))
        })
    }
}

/// A value stored in the extensible `extra` metadata map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaValue {
    Text(String),
    List(Vec<String>),
}

impl MetaValue {
    pub fn as_text(&self) -> Option<&str> {
        match self {
            MetaValue::Text(value) => Some(value),
            MetaValue::List(_) => None,
        }
    }

    pub fn as_list(&self) -> Option<&[String]> {
        match self {
            MetaValue::List(items) => Some(items),
            MetaValue::Text(_) => None,
        }
    }
}

impl From<&str> for MetaValue {
    fn from(value: &str) -> Self {
        MetaValue::Text(value.to_string())
    }
}

impl From<String> for MetaValue {
    fn from(value: String) -> Self {
        MetaValue::Text(value)
    }
}

impl From<Vec<String>> for MetaValue {
    fn from(value: Vec<String>) -> Self {
        MetaValue::List(value)
    }
}

/// Typed YAML-style frontmatter with an extensible map for custom fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frontmatter {
    pub title: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub version: Option<String>,
    pub status: Status,
    pub author: Option<String>,
    pub model: Option<String>,
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    pub created: Option<String>,
    pub updated: Option<String>,
    pub extra: BTreeMap<String, MetaValue>,
}

impl Frontmatter {
    pub fn new(title: impl Into<String>) -> Self {
        Frontmatter {
            title: title.into(),
            ..Frontmatter::default()
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    pub fn with_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    pub fn with_status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    pub fn with_tools<I, S>(mut self, tools: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tools = tools.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_skills<I, S>(mut self, skills: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.skills = skills.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_extra(mut self, key: impl Into<String>, value: impl Into<MetaValue>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }

    /// Return normalised, de-duplicated tags in first-seen order.
    pub fn normalized_tags(&self) -> Vec<String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for tag in &self.tags {
            let tag = normalize_tag(tag);
            if !tag.is_empty() && seen.insert(tag.clone()) {
                out.push(tag);
            }
        }
        out
    }
}

/// Stable identifier of a note: `<category-dir>/<slug>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId {
    pub category: Category,
    pub slug: String,
}

impl NoteId {
    pub fn new(category: Category, slug: impl Into<String>) -> Self {
        NoteId {
            category,
            slug: slug.into(),
        }
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.category.dir_name(), self.slug)
    }
}

impl FromStr for NoteId {
    type Err = KnowledgeError;

    fn from_str(s: &str) -> Result<Self> {
        let trimmed = s.trim().trim_start_matches("./");
        let Some((category_part, slug_part)) = trimmed.split_once('/') else {
            return Err(KnowledgeError::InvalidNote(format!(
                "note id '{s}' must look like 'prompts/my-note'"
            )));
        };
        let category = Category::parse(category_part)
            .ok_or_else(|| KnowledgeError::InvalidCategory(category_part.to_string()))?;
        let slug = slug_part.trim_end_matches(".md");
        validate_slug(slug)?;
        Ok(NoteId {
            category,
            slug: slug.to_string(),
        })
    }
}

/// Severity of a validation issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// A single validation finding for a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: Option<PathBuf>,
    pub field: String,
    pub message: String,
    pub severity: Severity,
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        match &self.path {
            Some(path) => write!(
                f,
                "{level} [{}] {}: {}",
                path.display(),
                self.field,
                self.message
            ),
            None => write!(f, "{level} [{}] {}", self.field, self.message),
        }
    }
}

/// A full knowledge note: metadata plus its Markdown body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub category: Category,
    pub slug: String,
    pub frontmatter: Frontmatter,
    /// Markdown body preserved exactly as written (no truncation or rewriting).
    pub body: String,
    /// Filesystem location when loaded from or saved to a knowledge base.
    pub path: Option<PathBuf>,
}

impl Note {
    /// Create a new note from a title and body. The slug is derived from the
    /// title with [`slugify`]; override it with [`Note::with_slug`].
    pub fn new(category: Category, title: impl Into<String>, body: impl Into<String>) -> Self {
        let title = title.into();
        let slug = slugify(&title);
        let today = today_utc();
        let mut frontmatter = Frontmatter::new(title);
        frontmatter.created = Some(today.clone());
        frontmatter.updated = Some(today);
        Note {
            category,
            slug,
            frontmatter,
            body: body.into(),
            path: None,
        }
    }

    pub fn with_slug(mut self, slug: impl Into<String>) -> Self {
        self.slug = slug.into();
        self
    }

    pub fn with_frontmatter(mut self, frontmatter: Frontmatter) -> Self {
        self.frontmatter = frontmatter;
        self
    }

    pub fn from_parts(
        category: Category,
        slug: impl Into<String>,
        frontmatter: Frontmatter,
        body: impl Into<String>,
    ) -> Self {
        Note {
            category,
            slug: slug.into(),
            frontmatter,
            body: body.into(),
            path: None,
        }
    }

    /// Parse a raw Markdown document (`.md`) for a given category and slug.
    ///
    /// Missing frontmatter is tolerated: the title is inferred from the first
    /// H1 heading, then from the slug. The full body is kept verbatim.
    pub fn parse(category: Category, slug: impl Into<String>, raw: &str) -> Result<Self> {
        let slug = slug.into();
        let (fm_raw, body) = frontmatter::split_frontmatter(raw);
        let mut frontmatter = match fm_raw {
            Some(raw) => Frontmatter::parse(raw)?,
            None => Frontmatter::default(),
        };
        if frontmatter.title.trim().is_empty() {
            frontmatter.title =
                markdown::first_heading(body).unwrap_or_else(|| markdown::title_from_slug(&slug));
        }
        Ok(Note {
            category,
            slug,
            frontmatter,
            body: body.to_string(),
            path: None,
        })
    }

    /// Render the note as Markdown with frontmatter fences.
    pub fn render(&self) -> String {
        let mut out = String::from("---\n");
        self.frontmatter.write_into(&mut out);
        out.push_str("---\n");
        if !self.body.is_empty() {
            out.push('\n');
            out.push_str(&self.body);
        }
        out
    }

    pub fn title(&self) -> &str {
        &self.frontmatter.title
    }

    pub fn id(&self) -> NoteId {
        NoteId::new(self.category, self.slug.clone())
    }

    pub fn tags(&self) -> Vec<String> {
        merge_tags(&self.frontmatter.tags, &self.body)
    }

    pub fn outline(&self) -> Vec<OutlineEntry> {
        outline(&self.body)
    }

    pub fn links(&self) -> Vec<Link> {
        let mut links = wiki_links(&self.body);
        links.extend(markdown::markdown_links(&self.body));
        links
    }

    pub fn stats(&self) -> DocumentStats {
        document_stats(&self.body)
    }

    /// Validate metadata and content quality.
    ///
    /// [`KnowledgeBase::put`](crate::KnowledgeBase::put) rejects notes with
    /// [`Severity::Error`] issues; warnings are advisory.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        let mut push = |field: &str, message: String, severity: Severity| {
            issues.push(ValidationIssue {
                path: self.path.clone(),
                field: field.to_string(),
                message,
                severity,
            });
        };
        if self.frontmatter.title.trim().is_empty() {
            push("title", "title is required".into(), Severity::Error);
        }
        if let Err(error) = validate_slug(&self.slug) {
            push("slug", error.to_string(), Severity::Error);
        }
        for key in self.frontmatter.extra.keys() {
            if !valid_extra_key(key) {
                push(
                    &format!("extra.{key}"),
                    format!("'{key}' is not a valid custom frontmatter key"),
                    Severity::Error,
                );
            }
        }
        if self.body.trim().is_empty() {
            push("body", "body is empty".into(), Severity::Warning);
        }
        if self
            .frontmatter
            .description
            .as_deref()
            .map(|d| d.trim().is_empty())
            .unwrap_or(true)
        {
            push(
                "description",
                "description is recommended for discoverability".into(),
                Severity::Warning,
            );
        }
        if self.tags().is_empty() {
            push(
                "tags",
                "no tags found in frontmatter or body".into(),
                Severity::Warning,
            );
        }
        if self.body.chars().count() < 80 && !self.body.trim().is_empty() {
            push(
                "body",
                "content is very short; high-detail notes are recommended".into(),
                Severity::Warning,
            );
        }
        issues
    }

    /// Return the first error-level validation issue, if any.
    pub fn first_error(&self) -> Option<ValidationIssue> {
        self.validate()
            .into_iter()
            .find(|issue| issue.severity == Severity::Error)
    }
}

/// Lightweight listing record for a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSummary {
    pub id: NoteId,
    pub title: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub status: Status,
    pub version: Option<String>,
    pub updated: Option<String>,
    pub path: Option<PathBuf>,
    pub chars: usize,
    pub headings: usize,
}

impl From<&Note> for NoteSummary {
    fn from(note: &Note) -> Self {
        let stats = note.stats();
        NoteSummary {
            id: note.id(),
            title: note.frontmatter.title.clone(),
            description: note.frontmatter.description.clone(),
            tags: note.tags(),
            status: note.frontmatter.status,
            version: note.frontmatter.version.clone(),
            updated: note.frontmatter.updated.clone(),
            path: note.path.clone(),
            chars: stats.chars,
            headings: stats.headings,
        }
    }
}

/// Location of a search match inside a note.
pub(crate) fn body_snippet(body: &str, terms: &[String]) -> String {
    if body.trim().is_empty() {
        return String::new();
    }
    let mut found: Option<usize> = None;
    for term in terms {
        if let Some(index) = find_case_insensitive(body, term) {
            found = Some(found.map(|current| current.min(index)).unwrap_or(index));
            break;
        }
    }
    let chars: Vec<char> = body.chars().collect();
    if let Some(byte_index) = found {
        let prefix_chars = body[..byte_index].chars().count();
        let start = prefix_chars.saturating_sub(70);
        let end = (prefix_chars + 170).min(chars.len());
        let mut snippet = String::new();
        if start > 0 {
            snippet.push('…');
        }
        snippet.extend(chars[start..end].iter());
        if end < chars.len() {
            snippet.push('…');
        }
        collapse_whitespace(&snippet)
    } else {
        let take = chars.len().min(220);
        let mut snippet: String = chars[..take].iter().collect();
        if take < chars.len() {
            snippet.push('…');
        }
        collapse_whitespace(&snippet)
    }
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for c in input.chars() {
        if c.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(c);
        }
    }
    out.trim().to_string()
}
