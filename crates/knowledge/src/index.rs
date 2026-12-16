use crate::entry::{Entry, Epistemic, KnowledgeError};
use crate::events::stable_hash;
use crate::json::Json;
use crate::search::{query_terms, rank, terms_from_text, Hit};
use crate::vault::{vault_relative_path, Vault};
use rusqlite::{params, Connection};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const INDEX_SCHEMA_VERSION: &str = "1";

fn index_error(error: impl std::fmt::Display) -> KnowledgeError {
    KnowledgeError::Index {
        message: error.to_string(),
    }
}

fn entries_hash(entries: &[Entry]) -> String {
    stable_hash(&crate::codec::entries_to_json(entries))
}

fn encode_term(term: &str) -> String {
    let mut out = String::with_capacity(1 + term.len() * 2);
    out.push('t');
    for byte in term.as_bytes() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn encoded_field(text: &str) -> String {
    let mut terms = terms_from_text(text);
    terms.sort();
    terms.dedup();
    terms
        .iter()
        .map(|term| encode_term(term))
        .collect::<Vec<_>>()
        .join(" ")
}

fn list_json(values: &[String]) -> String {
    Json::Array(
        values
            .iter()
            .map(|value| Json::String(value.clone()))
            .collect(),
    )
    .to_string()
}

/// Build (or rebuild) the SQLite FTS5 index and embedded entries table.
pub fn build_index(db_path: &Path, entries: &[Entry]) -> Result<(), KnowledgeError> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|error| KnowledgeError::Io {
            path: parent.display().to_string(),
            message: error.to_string(),
        })?;
    }
    if db_path.exists() {
        fs::remove_file(db_path).map_err(|error| KnowledgeError::Io {
            path: db_path.display().to_string(),
            message: error.to_string(),
        })?;
    }
    let conn = Connection::open(db_path).map_err(index_error)?;
    conn.execute_batch(
        "
        PRAGMA user_version = 1;
        CREATE TABLE meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE entries (
            rowid INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            category TEXT NOT NULL,
            domain TEXT NOT NULL,
            entry_type TEXT NOT NULL,
            title_th TEXT NOT NULL,
            title_en TEXT NOT NULL,
            aliases TEXT NOT NULL,
            tags TEXT NOT NULL,
            summary_th TEXT NOT NULL,
            summary_en TEXT NOT NULL,
            body_th TEXT NOT NULL,
            body_en TEXT NOT NULL,
            source TEXT NOT NULL,
            epistemic TEXT NOT NULL,
            confidence TEXT NOT NULL,
            last_reviewed TEXT NOT NULL,
            related_ids TEXT NOT NULL,
            contradicts TEXT NOT NULL,
            version INTEGER NOT NULL,
            path TEXT NOT NULL
        );
        CREATE VIRTUAL TABLE entries_fts USING fts5(
            id UNINDEXED,
            title,
            aliases,
            tags,
            summary,
            body,
            tokenize = 'unicode61 remove_diacritics 0'
        );
        ",
    )
    .map_err(index_error)?;

    let mut insert_entry = conn
        .prepare(
            "INSERT INTO entries (
                id, category, domain, entry_type, title_th, title_en, aliases, tags,
                summary_th, summary_en, body_th, body_en, source, epistemic, confidence,
                last_reviewed, related_ids, contradicts, version, path
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .map_err(index_error)?;
    let mut insert_fts = conn
        .prepare(
            "INSERT INTO entries_fts (rowid, id, title, aliases, tags, summary, body)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .map_err(index_error)?;

    for entry in entries {
        insert_entry
            .execute(params![
                entry.id,
                entry.category,
                entry.domain,
                entry.entry_type,
                entry.title_th,
                entry.title_en,
                list_json(&entry.aliases),
                list_json(&entry.tags),
                entry.summary_th,
                entry.summary_en,
                entry.body_th,
                entry.body_en,
                entry.source,
                entry.epistemic.as_str(),
                entry.confidence.as_str(),
                entry.last_reviewed,
                list_json(&entry.related_ids),
                list_json(&entry.contradicts),
                entry.version,
                vault_relative_path(entry),
            ])
            .map_err(index_error)?;
        let rowid = conn.last_insert_rowid();
        let title = encoded_field(&format!("{} {}", entry.title_th, entry.title_en));
        let aliases = encoded_field(&entry.aliases.join(" "));
        let tags = encoded_field(&entry.tags.join(" "));
        let summary = encoded_field(&format!("{} {}", entry.summary_th, entry.summary_en));
        let body = encoded_field(&format!("{} {}", entry.body_th, entry.body_en));
        insert_fts
            .execute(params![
                rowid, entry.id, title, aliases, tags, summary, body
            ])
            .map_err(index_error)?;
    }

    let mut insert_meta = conn
        .prepare("INSERT INTO meta (key, value) VALUES (?, ?)")
        .map_err(index_error)?;
    insert_meta
        .execute(params!["entries_hash", entries_hash(entries)])
        .map_err(index_error)?;
    insert_meta
        .execute(params!["schema_version", INDEX_SCHEMA_VERSION])
        .map_err(index_error)?;
    insert_meta
        .execute(params!["entry_count", entries.len().to_string()])
        .map_err(index_error)?;
    Ok(())
}

/// Returns true when the index exists and its stored entries hash matches.
pub fn index_is_current(db_path: &Path, entries: &[Entry]) -> bool {
    if !db_path.exists() {
        return false;
    }
    let Ok(conn) = Connection::open(db_path) else {
        return false;
    };
    let stored: Result<String, _> = conn.query_row(
        "SELECT value FROM meta WHERE key = 'entries_hash'",
        [],
        |row| row.get(0),
    );
    let version: Result<String, _> = conn.query_row(
        "SELECT value FROM meta WHERE key = 'schema_version'",
        [],
        |row| row.get(0),
    );
    let expected = entries_hash(entries);
    stored.ok().as_deref() == Some(expected.as_str())
        && version.ok().as_deref() == Some(INDEX_SCHEMA_VERSION)
}

/// Ensure the index is current, rebuilding only when missing/stale. Returns
/// true when a rebuild happened.
pub fn ensure_index(db_path: &Path, entries: &[Entry]) -> Result<bool, KnowledgeError> {
    if index_is_current(db_path, entries) {
        Ok(false)
    } else {
        build_index(db_path, entries)?;
        Ok(true)
    }
}

/// Return candidate entry ids from the FTS5 index for a query.
pub fn query_candidates(db_path: &Path, query: &str) -> Result<Vec<String>, KnowledgeError> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let match_query = terms
        .iter()
        .map(|term| encode_term(term))
        .collect::<Vec<_>>()
        .join(" OR ");
    let conn = Connection::open(db_path).map_err(index_error)?;
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT e.id
             FROM entries_fts JOIN entries e ON e.rowid = entries_fts.rowid
             WHERE entries_fts MATCH ?1",
        )
        .map_err(index_error)?;
    let rows = stmt
        .query_map(params![match_query], |row| row.get::<_, String>(0))
        .map_err(index_error)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(index_error)?);
    }
    Ok(ids)
}

/// Search the vault through the FTS5 index, then rank candidates with the
/// in-memory BM25F implementation (keeping the Thai coverage threshold).
pub fn search_vault<'a>(
    vault: &'a Vault,
    db_path: &Path,
    query: &str,
    category: Option<&str>,
    domain: Option<&str>,
    entry_type: Option<&str>,
    epistemic: Option<Epistemic>,
    min_score: f64,
) -> Result<Vec<Hit<'a>>, KnowledgeError> {
    ensure_index(db_path, &vault.entries)?;
    let candidate_ids = query_candidates(db_path, query)?;
    let allowed: Option<HashSet<String>> = if candidate_ids.is_empty() {
        None
    } else {
        Some(candidate_ids.into_iter().collect())
    };
    let entries: Vec<&Entry> = vault
        .entries
        .iter()
        .filter(|entry| {
            category.is_none_or(|value| entry.in_category(value))
                && domain.is_none_or(|value| entry.domain.eq_ignore_ascii_case(value.trim()))
                && entry_type
                    .is_none_or(|value| entry.entry_type.eq_ignore_ascii_case(value.trim()))
                && epistemic.is_none_or(|layer| entry.epistemic == layer)
        })
        .collect();
    let mut hits = rank(&entries, query);
    if let Some(ids) = &allowed {
        hits.retain(|hit| ids.contains(&hit.entry.id));
    }
    hits.retain(|hit| hit.score >= min_score);
    Ok(hits)
}
