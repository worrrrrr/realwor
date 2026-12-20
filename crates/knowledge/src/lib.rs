//! # Knowledge — a local-first Markdown Second Brain
//!
//! `knowledge` stores high-detail knowledge assets as plain `.md` files with
//! YAML-style frontmatter, organised into four first-class categories:
//!
//! - [`Category::Prompt`] — reusable, detailed prompts
//! - [`Category::Agent`] — agent definitions, orchestration and handoff rules
//! - [`Category::Skill`] — procedures and capabilities a model can load
//! - [`Category::Tool`] — structured tool specifications and usage contracts
//!
//! The crate is dependency-free and uses only the Rust standard library, so
//! knowledge stays portable, diff-friendly and version-controllable.
//!
//! ## Quick start
//!
//! ```no_run
//! use knowledge::{Category, KnowledgeBase, Note};
//!
//! # fn main() -> knowledge::Result<()> {
//! let kb = KnowledgeBase::open("./brain")?;
//!
//! // Install the detailed starter library (prompts, agents, skills, tools).
//! knowledge::install_defaults(&kb, false)?;
//!
//! // Create and store a new high-detail prompt.
//! let note = Note::new(
//!     Category::Prompt,
//!     "Release Checklist",
//!     "# Release Checklist\n\nStep-by-step release verification...\n",
//! )
//! .with_slug("release-checklist");
//! kb.put(&note)?;
//!
//! // Full-text search with filters and ranking.
//! let hits = kb.search("category:prompt tag:release checklist")?;
//! for hit in hits.hits {
//!     println!("{:.2}  {}  ({})", hit.score, hit.title, hit.id);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## File layout
//!
//! ```text
//! brain/
//!   prompts/<slug>.md
//!   agents/<slug>.md
//!   skills/<slug>.md
//!   tools/<slug>.md
//! ```
//!
//! Every note is human-readable Markdown with frontmatter such as:
//!
//! ```markdown
//! ---
//! title: "Deep Research Analyst"
//! description: "Evidence-first research prompt with source grading."
//! tags: [research, analysis]
//! status: active
//! version: 1.0.0
//! tools: [knowledge_search, web_search]
//! ---
//! # Deep Research Analyst
//! ...
//! ```
//!
//! Body content is preserved verbatim (including code blocks, Thai text and
//! wiki links) so detailed instructions are never truncated or reformatted.

pub mod bootstrap;
pub mod error;
pub mod frontmatter;
pub mod markdown;
pub mod model;
pub mod search;
pub mod store;
mod util;

pub use bootstrap::{
    embedded_notes, install_defaults, template_for, EmbeddedNote, SeedReport, DEFAULT_NOTES,
};
pub use error::{KnowledgeError, Result};
pub use markdown::{
    document_stats, inline_tags, markdown_links, normalize_tag, outline, slugify, validate_slug,
    wiki_links, DocumentStats, Link, LinkKind, OutlineEntry,
};
pub use model::{
    Category, Frontmatter, MetaValue, Note, NoteId, NoteSummary, Severity, Status, ValidationIssue,
};
pub use search::{parse_query, SearchHit, SearchQuery, SearchResults};
pub use store::{ImportReport, KnowledgeBase, KnowledgeStats, WriteOptions};
