use crate::entry::{
    default_domain_for_category, default_entry_type_for_category, Confidence, Entry, Epistemic,
    KnowledgeError,
};
use crate::events::Event;
use crate::time::{next_timestamp, validate_iso_date};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Full column count: the 17-column provenance schema plus domain/entry_type.
const CANONICAL_FIELDS: usize = 19;
/// Previous canonical schema without domain/entry_type.
const PREVIOUS_CANONICAL_FIELDS: usize = 17;
/// Legacy (pre-provenance) rows have 11 fields and get conservative defaults.
const LEGACY_FIELDS: usize = 11;
const BUNDLED: &str = include_str!("../data/entries.tsv");

/// A searchable collection of [`Entry`] values plus its audit log.
///
/// The crate ships with an embedded base reachable through [`crate::all`] and
/// [`crate::search`]. Use [`KnowledgeBase::from_tsv`] for in-memory data or
/// [`KnowledgeBase::open_dir`] / [`KnowledgeBase::load_dir`] for a file-backed
/// store that writes `entries.tsv` and `events.jsonl`.
#[derive(Debug, Clone)]
pub struct KnowledgeBase {
    pub(crate) entries: Vec<Entry>,
    pub(crate) events: Vec<Event>,
    pub(crate) warnings: Vec<String>,
    pub(crate) actor: String,
    pub(crate) paths: Option<Paths>,
    pub(crate) last_ts_ms: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Paths {
    pub dir: PathBuf,
    pub entries: PathBuf,
    pub events: PathBuf,
    pub embeddings: PathBuf,
}

impl Paths {
    pub(crate) fn for_dir(dir: impl AsRef<std::path::Path>) -> Self {
        let dir = dir.as_ref().to_path_buf();
        Self {
            entries: dir.join("entries.tsv"),
            events: dir.join("events.jsonl"),
            embeddings: dir.join("embeddings.bin"),
            dir,
        }
    }
}

impl Default for KnowledgeBase {
    fn default() -> Self {
        Self::new()
    }
}

impl KnowledgeBase {
    /// An empty, in-memory knowledge base.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            events: Vec::new(),
            warnings: Vec::new(),
            actor: "api".to_string(),
            paths: None,
            last_ts_ms: 0,
        }
    }

    /// Wrap already-parsed entries (no events are emitted).
    pub fn from_entries(entries: Vec<Entry>) -> Self {
        let mut base = Self::new();
        base.entries = entries;
        base
    }

    /// Parse a (legacy 11-column or canonical 17-column) TSV string and emit a
    /// single `import` event for the whole dataset.
    pub fn from_tsv(tsv: &str) -> Result<Self, KnowledgeError> {
        let (entries, warnings) = parse_tsv_with_warnings(tsv)?;
        let mut base = Self::new();
        base.entries = entries;
        base.warnings = warnings;
        let ts = next_timestamp(&mut base.last_ts_ms);
        let event = Event {
            ts,
            op: "import".to_string(),
            id: "*".to_string(),
            actor: base.actor.clone(),
            reason: format!("loaded {} entries from TSV", base.entries.len()),
            before_hash: String::new(),
            after_hash: crate::events::dataset_hash(&base.entries),
            source: "tsv".to_string(),
            before_entry: None,
            after_entry: None,
            snapshot: Some(base.entries.clone()),
        };
        base.events.push(event);
        Ok(base)
    }

    /// All entries, in insertion order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Validation warnings gathered while loading (for example dangling
    /// `related_ids` references). Warnings never reject a row.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Audit events currently known to this knowledge base.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The actor written into new events (`cli`, `api` or `runtime`).
    pub fn actor(&self) -> &str {
        &self.actor
    }

    /// Set the actor for subsequent events.
    pub fn set_actor(&mut self, actor: &str) {
        if matches!(actor, "cli" | "api" | "runtime") {
            self.actor = actor.to_string();
        }
    }

    /// Look up one entry by id (case-insensitive).
    pub fn get(&self, id: &str) -> Option<&Entry> {
        let wanted = id.trim().to_lowercase();
        self.entries.iter().find(|entry| entry.id == wanted)
    }

    /// Entries in one category (case-insensitive), in insertion order.
    pub fn by_category(&self, category: &str) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.in_category(category))
            .collect()
    }

    /// Owned entries in one epistemic layer.
    pub fn by_epistemic(&self, epistemic: Epistemic) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.epistemic == epistemic)
            .cloned()
            .collect()
    }

    /// Unique category names, sorted alphabetically.
    pub fn categories(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.category.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// `(category, entry count)` pairs, sorted alphabetically by category.
    pub fn category_counts(&self) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for entry in &self.entries {
            *counts.entry(entry.category.clone()).or_insert(0) += 1;
        }
        counts.into_iter().collect()
    }
}

/// Parse the (legacy 11-column or canonical 17-column) knowledge format.
///
/// Reads-only convenience wrapper around [`parse_tsv_with_warnings`].
pub fn parse_tsv(input: &str) -> Result<Vec<Entry>, KnowledgeError> {
    parse_tsv_with_warnings(input).map(|(entries, _)| entries)
}

/// Parse TSV and collect non-fatal warnings (dangling `related_ids` /
/// `contradicts` references).
///
/// Column order of the canonical format:
/// `id`, `category`, `title_th`, `title_en`, `aliases`, `tags`, `summary_th`,
/// `summary_en`, `body_th`, `body_en`, `source`, `epistemic`, `confidence`,
/// `last_reviewed`, `related_ids`, `contradicts`, `version`.
pub fn parse_tsv_with_warnings(input: &str) -> Result<(Vec<Entry>, Vec<String>), KnowledgeError> {
    let mut entries = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for (index, raw_line) in input.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let raw_fields: Vec<&str> = line.split('\t').map(str::trim).collect();
        let count = raw_fields.len();
        if count < LEGACY_FIELDS {
            return Err(KnowledgeError::MalformedLine {
                line: line_no,
                expected: LEGACY_FIELDS,
                found: count,
            });
        }
        if count != LEGACY_FIELDS && count != PREVIOUS_CANONICAL_FIELDS && count != CANONICAL_FIELDS
        {
            return Err(KnowledgeError::MalformedLine {
                line: line_no,
                expected: CANONICAL_FIELDS,
                found: count,
            });
        }
        let unescaped: Vec<String> = raw_fields
            .iter()
            .map(|field| crate::codec::unescape_tsv_field(field))
            .collect();
        let fields: Vec<&str> = unescaped.iter().map(String::as_str).collect();
        let legacy = count == LEGACY_FIELDS;
        let entry_id = fields[0].to_lowercase();
        let require = |index: usize, field: &'static str| -> Result<(), KnowledgeError> {
            if fields[index].is_empty() {
                Err(KnowledgeError::EmptyField {
                    line: line_no,
                    entry_id: entry_id.clone(),
                    field,
                })
            } else {
                Ok(())
            }
        };

        for (index, field) in [
            (0, "id"),
            (1, "category"),
            (2, "title_th"),
            (3, "title_en"),
            (6, "summary_th"),
            (7, "summary_en"),
            (8, "body_th"),
            (9, "body_en"),
            (10, "source"),
        ] {
            require(index, field)?;
        }
        if !legacy {
            for (index, field) in [
                (11, "epistemic"),
                (12, "confidence"),
                (13, "last_reviewed"),
                (16, "version"),
            ] {
                require(index, field)?;
            }
            if count == CANONICAL_FIELDS {
                require(17, "domain")?;
                require(18, "entry_type")?;
            }
        }

        let category = fields[1].to_lowercase();
        let domain = if count == CANONICAL_FIELDS {
            fields[17].to_lowercase()
        } else {
            default_domain_for_category(&category).to_string()
        };
        let entry_type = if count == CANONICAL_FIELDS {
            fields[18].to_lowercase()
        } else {
            default_entry_type_for_category(&category).to_string()
        };
        let (epistemic, confidence, last_reviewed, related_ids, contradicts, version) = if legacy {
            (
                infer_legacy_epistemic(&category),
                Confidence::Low,
                "1970-01-01".to_string(),
                Vec::new(),
                Vec::new(),
                1,
            )
        } else {
            let epistemic_raw = fields[11];
            let epistemic =
                Epistemic::parse(epistemic_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
                    line: line_no,
                    entry_id: entry_id.clone(),
                    field: "epistemic",
                    value: epistemic_raw.to_string(),
                    allowed: Epistemic::allowed(),
                })?;
            let confidence_raw = fields[12];
            let confidence =
                Confidence::parse(confidence_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
                    line: line_no,
                    entry_id: entry_id.clone(),
                    field: "confidence",
                    value: confidence_raw.to_string(),
                    allowed: Confidence::allowed(),
                })?;
            let last_reviewed = fields[13].to_string();
            if !validate_iso_date(&last_reviewed) {
                return Err(KnowledgeError::InvalidDate {
                    line: line_no,
                    entry_id: entry_id.clone(),
                    field: "last_reviewed",
                    value: last_reviewed,
                });
            }
            let version = match fields[16].parse::<u32>() {
                Ok(value) if value >= 1 => value,
                _ => {
                    return Err(KnowledgeError::InvalidVersion {
                        line: line_no,
                        entry_id: entry_id.clone(),
                        value: fields[16].to_string(),
                    })
                }
            };
            (
                epistemic,
                confidence,
                last_reviewed,
                split_list_semicolon(fields[14]),
                split_list_semicolon(fields[15]),
                version,
            )
        };

        let entry = Entry {
            id: entry_id,
            category,
            domain,
            entry_type,
            title_th: fields[2].to_string(),
            title_en: fields[3].to_string(),
            aliases: split_list_pipe(fields[4]),
            tags: split_list_pipe(fields[5])
                .into_iter()
                .map(|tag| tag.to_lowercase())
                .collect(),
            summary_th: fields[6].to_string(),
            summary_en: fields[7].to_string(),
            body_th: fields[8].to_string(),
            body_en: fields[9].to_string(),
            source: fields[10].to_string(),
            epistemic,
            confidence,
            last_reviewed,
            related_ids,
            contradicts,
            version,
            embedding: None,
        };

        if !seen_ids.insert(entry.id.clone()) {
            return Err(KnowledgeError::DuplicateId {
                line: line_no,
                id: entry.id,
            });
        }
        entries.push(entry);
    }

    let ids: HashSet<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    let mut warnings = Vec::new();
    for entry in &entries {
        for related in &entry.related_ids {
            if !ids.contains(related) {
                warnings.push(format!(
                    "entry '{}': related_ids references unknown entry '{}'",
                    entry.id, related
                ));
            }
        }
        for other in &entry.contradicts {
            if !ids.contains(other) {
                warnings.push(format!(
                    "entry '{}': contradicts references unknown entry '{}'",
                    entry.id, other
                ));
            }
        }
    }
    Ok((entries, warnings))
}

fn infer_legacy_epistemic(category: &str) -> Epistemic {
    match category {
        "math" | "calc" | "computing" => Epistemic::Formal,
        "bazi" | "vedic" | "western" | "human-design" => Epistemic::Symbolic,
        _ => Epistemic::Empirical,
    }
}

fn split_list_pipe(field: &str) -> Vec<String> {
    field
        .split('|')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

fn split_list_semicolon(field: &str) -> Vec<String> {
    field
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

static BUILTIN: OnceLock<KnowledgeBase> = OnceLock::new();

/// The knowledge base compiled into the crate from `data/entries.tsv`.
pub fn builtin() -> &'static KnowledgeBase {
    BUILTIN.get_or_init(|| {
        KnowledgeBase::from_tsv(BUNDLED).expect("bundled knowledge data must be valid")
    })
}

/// Every bundled entry, in file order.
pub fn all() -> &'static [Entry] {
    builtin().entries()
}

/// Look up a bundled entry by id (case-insensitive).
pub fn get(id: &str) -> Option<&'static Entry> {
    builtin().get(id)
}

/// Bundled entries in one category.
pub fn by_category(category: &str) -> Vec<&'static Entry> {
    builtin().by_category(category)
}

/// Owned bundled entries in one epistemic layer.
pub fn by_epistemic(epistemic: Epistemic) -> Vec<Entry> {
    builtin().by_epistemic(epistemic)
}

/// Unique categories in the bundled dataset, sorted alphabetically.
pub fn categories() -> Vec<String> {
    builtin().categories()
}

/// `(category, count)` pairs for the bundled dataset, sorted alphabetically.
pub fn category_counts() -> Vec<(String, usize)> {
    builtin().category_counts()
}

/// Default on-disk data directory: `$REALWOR_KNOWLEDGE_DIR` when set, otherwise
/// the compiled crate's `data/` directory.
pub fn default_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("REALWOR_KNOWLEDGE_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data")
}
