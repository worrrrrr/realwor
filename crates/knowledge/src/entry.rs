use std::fmt;

/// Allowed `domain` values for the second-brain taxonomy.
pub const DOMAINS: [&str; 9] = [
    "empirical-science",
    "formal-science",
    "computing",
    "symbolic-systems",
    "cognitive-learning",
    "meta-epistemology",
    "humanities-history",
    "applied-tools",
    "ai-operations",
];

/// Allowed `entry_type` values.
pub const ENTRY_TYPES: [&str; 8] = [
    "concept",
    "method",
    "system",
    "history",
    "claim",
    "glossary",
    "reference",
    "domain-overview",
];

pub fn is_valid_domain(value: &str) -> bool {
    DOMAINS.contains(&value.trim())
}

pub fn is_valid_entry_type(value: &str) -> bool {
    ENTRY_TYPES.contains(&value.trim())
}

/// Conservative fallback used for legacy TSV/JSON rows that predate the
/// domain/entry_type taxonomy.
pub fn default_domain_for_category(category: &str) -> &'static str {
    match category {
        "physics" | "science" | "astronomy-time" | "biology-health" => "empirical-science",
        "math" | "logic-proof" => "formal-science",
        "ai" | "computing" | "software-engineering" | "systems-data" => "computing",
        "calc" | "general" => "applied-tools",
        "learning" | "decision-systems" => "cognitive-learning",
        "bazi" | "vedic" | "western" | "human-design" | "astrology" | "symbolic-systems" => {
            "symbolic-systems"
        }
        "meta-epistemology" => "meta-epistemology",
        "history-of-science" | "philosophy" => "humanities-history",
        "ai-operations" => "ai-operations",
        _ => "applied-tools",
    }
}

/// Conservative fallback entry_type for legacy rows.
pub fn default_entry_type_for_category(category: &str) -> &'static str {
    match category {
        "calc" | "science" => "method",
        "general" => "reference",
        _ => "concept",
    }
}

/// Epistemic status of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Epistemic {
    /// Empirical / observational knowledge (physics, science, AI, learning, ...).
    Empirical,
    /// Formal / mathematical knowledge (math, calc, theoretical computing).
    Formal,
    /// Symbolic systems (astrology, BaZi, Vedic, Western, Human Design).
    Symbolic,
}

impl Epistemic {
    pub const ALL: [Epistemic; 3] = [Epistemic::Empirical, Epistemic::Formal, Epistemic::Symbolic];

    pub fn as_str(self) -> &'static str {
        match self {
            Epistemic::Empirical => "empirical",
            Epistemic::Formal => "formal",
            Epistemic::Symbolic => "symbolic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "empirical" => Some(Epistemic::Empirical),
            "formal" => Some(Epistemic::Formal),
            "symbolic" => Some(Epistemic::Symbolic),
            _ => None,
        }
    }

    pub fn allowed() -> &'static str {
        "empirical, formal, symbolic"
    }
}

impl fmt::Display for Epistemic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Confidence attached to an entry.
///
/// For symbolic entries this reflects internal consistency of the system, not
/// empirical truth (see the crate README).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    pub const ALL: [Confidence; 3] = [Confidence::High, Confidence::Medium, Confidence::Low];

    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::High => "high",
            Confidence::Medium => "medium",
            Confidence::Low => "low",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "high" => Some(Confidence::High),
            "medium" => Some(Confidence::Medium),
            "low" => Some(Confidence::Low),
            _ => None,
        }
    }

    pub fn allowed() -> &'static str {
        "high, medium, low"
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One bilingual knowledge-base entry.
///
/// Categories are free-form strings (`physics`, `ai`, `learning`, one of the
/// astrology systems, ...), so new topics need no code changes: add rows to
/// `data/entries.tsv` (or build your own [`crate::KnowledgeBase`]) and they are
/// searchable immediately.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Unique kebab-case identifier, e.g. `physics-newtons-laws`.
    pub id: String,
    /// Category name in lower-case, e.g. `physics`, `ai`, `learning`, `vedic`.
    pub category: String,
    /// Second-brain domain, one of [`DOMAINS`].
    pub domain: String,
    /// Second-brain entry type, one of [`ENTRY_TYPES`].
    pub entry_type: String,
    pub title_th: String,
    pub title_en: String,
    /// Alternative names and search terms in Thai and English.
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub summary_th: String,
    pub summary_en: String,
    pub body_th: String,
    pub body_en: String,
    /// Provenance of the entry. `unverified:needs-review` means a human still
    /// has to verify the origin.
    pub source: String,
    pub epistemic: Epistemic,
    pub confidence: Confidence,
    /// ISO date `YYYY-MM-DD`.
    pub last_reviewed: String,
    pub related_ids: Vec<String>,
    pub contradicts: Vec<String>,
    /// Starts at 1 and is bumped automatically when title/body changes.
    pub version: u32,
    /// Reserved for a future embedding provider; never serialized to TSV/JSON.
    pub embedding: Option<Vec<f32>>,
}

impl Entry {
    /// Whether this entry carries `tag` (case-insensitive).
    pub fn has_tag(&self, tag: &str) -> bool {
        let wanted = tag.trim();
        self.tags
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(wanted))
    }

    /// Whether this entry belongs to `category` (case-insensitive).
    pub fn in_category(&self, category: &str) -> bool {
        self.category.eq_ignore_ascii_case(category.trim())
    }
}

/// Errors produced while parsing or extending a knowledge base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeError {
    MalformedLine {
        line: usize,
        expected: usize,
        found: usize,
    },
    EmptyField {
        line: usize,
        entry_id: String,
        field: &'static str,
    },
    DuplicateId {
        line: usize,
        id: String,
    },
    AlreadyExists {
        id: String,
    },
    /// A new entry's title or alias is too similar to an existing entry.
    DuplicateOf(String),
    InvalidEnum {
        line: usize,
        entry_id: String,
        field: &'static str,
        value: String,
        allowed: &'static str,
    },
    InvalidDate {
        line: usize,
        entry_id: String,
        field: &'static str,
        value: String,
    },
    InvalidVersion {
        line: usize,
        entry_id: String,
        value: String,
    },
    UnknownEntry {
        id: String,
    },
    Io {
        path: String,
        message: String,
    },
    Json {
        line: usize,
        message: String,
    },
    Vault {
        path: String,
        message: String,
    },
    Index {
        message: String,
    },
    NotImplemented,
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KnowledgeError::MalformedLine {
                line,
                expected,
                found,
            } => write!(
                f,
                "line {line}: expected {expected} tab-separated fields, found {found}"
            ),
            KnowledgeError::EmptyField {
                line,
                entry_id,
                field,
            } => write!(
                f,
                "line {line}: entry '{entry_id}': missing required field '{field}'"
            ),
            KnowledgeError::DuplicateId { line, id } => {
                write!(f, "line {line}: duplicate entry id '{id}'")
            }
            KnowledgeError::AlreadyExists { id } => {
                write!(f, "entry '{id}' already exists in this knowledge base")
            }
            KnowledgeError::DuplicateOf(id) => {
                write!(
                    f,
                    "duplicate of entry '{id}' (title or alias is too similar)"
                )
            }
            KnowledgeError::InvalidEnum {
                line,
                entry_id,
                field,
                value,
                allowed,
            } => write!(
                f,
                "line {line}: entry '{entry_id}': invalid {field} '{value}' (allowed: {allowed})"
            ),
            KnowledgeError::InvalidDate {
                line,
                entry_id,
                field,
                value,
            } => write!(
                f,
                "line {line}: entry '{entry_id}': invalid {field} '{value}' (expected YYYY-MM-DD)"
            ),
            KnowledgeError::InvalidVersion {
                line,
                entry_id,
                value,
            } => write!(
                f,
                "line {line}: entry '{entry_id}': invalid version '{value}'"
            ),
            KnowledgeError::UnknownEntry { id } => write!(f, "entry '{id}' not found"),
            KnowledgeError::Io { path, message } => {
                write!(f, "i/o error for '{path}': {message}")
            }
            KnowledgeError::Json { line, message } => {
                write!(f, "JSON error on line {line}: {message}")
            }
            KnowledgeError::Vault { path, message } => {
                write!(f, "vault error for '{path}': {message}")
            }
            KnowledgeError::Index { message } => {
                write!(f, "index error: {message}")
            }
            KnowledgeError::NotImplemented => {
                write!(
                    f,
                    "not implemented: semantic search requires an embedding provider"
                )
            }
        }
    }
}

impl std::error::Error for KnowledgeError {}
