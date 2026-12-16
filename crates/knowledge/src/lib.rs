//! `knowledge` — an offline, dependency-free knowledge base and search for
//! Realwor, with an epistemic layer, provenance, BM25 search, an append-only
//! audit log and JSON/TSV export.
//!
//! The bundled dataset lives in `data/entries.tsv` and is embedded at compile
//! time, so lookups work without network access or external crates. Entries
//! are bilingual (Thai and English) and cover general topics as well as the
//! Realwor engines:
//!
//! The bundled vault contains one research synthesis per domain:
//! `empirical-science`, `formal-science`, `computing`, `symbolic-systems`,
//! `cognitive-learning`, `meta-epistemology`, `humanities-history`,
//! `applied-tools` and `ai-operations`.
//!
//! ```
//! let hits = knowledge::search("spaced repetition");
//! assert_eq!(hits[0].id, "cognitive-learning-research");
//!
//! let physics = knowledge::search_in_category("quantum", "empirical-science");
//! assert!(physics.iter().any(|entry| entry.id == "empirical-science-research"));
//!
//! let empirical = knowledge::search_with_epistemic("energy", Some(knowledge::Epistemic::Empirical));
//! assert!(!empirical.is_empty());
//! ```

mod base;
mod codec;
mod entry;
mod events;
mod index;
mod json;
mod lint;
mod search;
mod store;
mod time;
mod vault;

pub use base::{
    all, builtin, by_category, by_epistemic, categories, category_counts, default_data_dir, get,
    parse_tsv, parse_tsv_with_warnings, KnowledgeBase,
};
pub use codec::{entries_to_json, entries_to_tsv, parse_entries_json};
pub use entry::{
    default_domain_for_category, default_entry_type_for_category, is_valid_domain,
    is_valid_entry_type, Confidence, Entry, Epistemic, KnowledgeError, DOMAINS, ENTRY_TYPES,
};
pub use events::Event;
pub use index::{
    build_index, ensure_index, index_is_current, query_candidates, search_vault,
    INDEX_SCHEMA_VERSION,
};
pub use lint::{
    find_duplicates, has_not_empirical_note, is_primary_source, lint, normalize_for_compare,
    ContradictionPair, DuplicateCandidate, LintReport,
};
pub use search::{
    by_tag, search, search_in_category, search_ranked, search_semantic, search_with_epistemic, Hit,
};
pub use store::{ImportMode, ImportSummary};
pub use vault::{
    load_vault, parse_markdown, render_markdown, sync_vault, vault_entry_path, vault_relative_path,
    write_entry, Vault,
};

/// Conventional category names used by the bundled dataset.
pub mod topics {
    pub const GENERAL: &str = "general";
    pub const PHYSICS: &str = "physics";
    pub const SCIENCE: &str = "science";
    pub const AI: &str = "ai";
    pub const LEARNING: &str = "learning";
    pub const MATH: &str = "math";
    pub const COMPUTING: &str = "computing";
    pub const ASTROLOGY: &str = "astrology";
    pub const BAZI: &str = "bazi";
    pub const VEDIC: &str = "vedic";
    pub const WESTERN: &str = "western";
    pub const HUMAN_DESIGN: &str = "human-design";
    pub const CALC: &str = "calc";
}
