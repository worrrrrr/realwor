use knowledge::{
    build_index, index_is_current, is_valid_domain, is_valid_entry_type, load_vault,
    parse_markdown, query_candidates, render_markdown, search_vault, sync_vault, Confidence, Entry,
    Epistemic, KnowledgeBase, DOMAINS,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn vault_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vault")
}

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("knowledge-vault-test-tmp")
        .join(format!(
            "{name}-{}-{nanos}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_entry(id: &str, title: &str) -> Entry {
    Entry {
        id: id.to_string(),
        category: "test".to_string(),
        domain: "applied-tools".to_string(),
        entry_type: "concept".to_string(),
        title_th: format!("ไทย {id}"),
        title_en: title.to_string(),
        aliases: vec![format!("alias {id}")],
        tags: vec!["test".to_string()],
        summary_th: "สรุป".to_string(),
        summary_en: "Summary".to_string(),
        body_th: "เนื้อหา".to_string(),
        body_en: "Body".to_string(),
        source: "test source".to_string(),
        epistemic: Epistemic::Empirical,
        confidence: Confidence::Medium,
        last_reviewed: "2026-12-16".to_string(),
        related_ids: Vec::new(),
        contradicts: Vec::new(),
        version: 1,
        embedding: None,
    }
}

#[test]
fn vault_loads_all_entries_and_taxonomy() {
    let vault = load_vault(vault_dir()).unwrap();
    assert_eq!(vault.entries.len(), 9);
    assert!(vault.warnings.is_empty(), "{:?}", vault.warnings);
    for entry in &vault.entries {
        assert!(
            is_valid_domain(&entry.domain),
            "{}: {}",
            entry.id,
            entry.domain
        );
        assert!(
            is_valid_entry_type(&entry.entry_type),
            "{}: {}",
            entry.id,
            entry.entry_type
        );
        assert!(!entry.aliases.is_empty(), "{}", entry.id);
        assert!(!entry.tags.is_empty(), "{}", entry.id);
        assert!(!entry.source.is_empty(), "{}", entry.id);
        assert_eq!(entry.version, 1);
        assert_eq!(entry.category, entry.domain, "{}", entry.id);
    }
    for domain in DOMAINS {
        assert!(
            vault
                .entries
                .iter()
                .any(|entry| entry.domain == domain && entry.entry_type == "domain-overview"),
            "domain {domain} has no domain-overview entry"
        );
    }
}

#[test]
fn symbolic_domain_carries_non_empirical_note_and_time_is_separate() {
    let vault = load_vault(vault_dir()).unwrap();
    let symbolic = vault.get("symbolic-systems-research").unwrap();
    assert_eq!(symbolic.epistemic, Epistemic::Symbolic);
    assert!(symbolic
        .body_en
        .to_lowercase()
        .contains("not an empirical causation claim"));
    let computing = vault.get("computing-research").unwrap();
    assert!(computing.body_en.contains("UTC"));
    let empirical = vault.get("empirical-science-research").unwrap();
    assert!(empirical.body_en.to_lowercase().contains("ayanamsa"));
}

#[test]
fn markdown_render_and_parse_are_verbatim() {
    let vault = load_vault(vault_dir()).unwrap();
    for entry in &vault.entries {
        let rendered = render_markdown(entry);
        for heading in [
            "## Summary (TH)",
            "## Summary (EN)",
            "## Body (TH)",
            "## Body (EN)",
        ] {
            assert!(
                rendered.contains(heading),
                "{}: Missing {heading}",
                entry.id
            );
        }
        let parsed = parse_markdown(&rendered, &format!("{}.md", entry.id)).unwrap();
        assert_eq!(&parsed, entry, "roundtrip mismatch for {}", entry.id);
    }
}

#[test]
fn markdown_handles_quotes_colons_and_special_text() {
    let mut entry = make_entry("special", "Title with \"quotes\" and: colon");
    entry.title_th = "หัวข้อ: \"เครื่องหมาย\" และ \\ backslash".to_string();
    entry.body_en = "Line with \"quotes\" and a colon: yes".to_string();
    let rendered = render_markdown(&entry);
    let parsed = parse_markdown(&rendered, "special.md").unwrap();
    assert_eq!(parsed, entry);
}

#[test]
fn build_index_creates_fts5_and_search_survives_deleted_index() {
    let vault = load_vault(vault_dir()).unwrap();
    let dir = temp_dir("index");
    let db = dir.join("index.sqlite");
    build_index(&db, &vault.entries).unwrap();
    assert!(db.exists());
    assert!(index_is_current(&db, &vault.entries));
    let candidates = query_candidates(&db, "quantum").unwrap();
    assert!(candidates
        .iter()
        .any(|id| id == "meta-epistemology-research"));
    let conn = rusqlite::Connection::open(&db).unwrap();
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'entries_fts' AND type = 'table'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(sql.to_lowercase().contains("fts5"), "{sql}");

    let deleted_db = dir.join("deleted-index.sqlite");
    assert!(!deleted_db.exists());
    let hits = search_vault(&vault, &deleted_db, "quantum", None, None, None, None, 0.0).unwrap();
    assert_eq!(hits[0].entry.id, "meta-epistemology-research");
    assert!(
        deleted_db.exists(),
        "search must auto-rebuild a missing index"
    );
}

#[test]
fn thai_search_requires_bigram_coverage_and_is_precise() {
    let vault = load_vault(vault_dir()).unwrap();
    let kb = KnowledgeBase::from_entries(vault.entries);
    let hits = kb.search("ฟิสิกส์ควอนตัม", None);
    assert_eq!(hits[0].id, "meta-epistemology-research");
    assert!(hits.len() <= 9, "too many Thai matches: {}", hits.len());
    assert_eq!(
        kb.search("quantum", None)[0].id,
        "meta-epistemology-research"
    );
    assert!(kb.search("ฃฃฃฃ", None).is_empty());
}

#[test]
fn domain_and_entry_type_filters_restrict_results() {
    let vault = load_vault(vault_dir()).unwrap();
    let kb = KnowledgeBase::from_entries(vault.entries);
    let ai = kb.search_ranked_with_filters("prompt", None, Some("ai-operations"), None, None);
    assert!(!ai.is_empty());
    assert!(ai.iter().all(|hit| hit.entry.domain == "ai-operations"));
    let overviews =
        kb.search_ranked_with_filters("overview", None, None, Some("domain-overview"), None);
    assert!(!overviews.is_empty());
    assert!(overviews
        .iter()
        .all(|hit| hit.entry.entry_type == "domain-overview"));
}

#[test]
fn ai_operations_entries_are_complete_and_curated() {
    let vault = load_vault(vault_dir()).unwrap();
    let entry = vault.get("ai-operations-research").unwrap();
    assert_eq!(entry.domain, "ai-operations");
    assert_eq!(entry.entry_type, "domain-overview");
    assert_eq!(entry.source, "curated:realwor-session");
    assert_eq!(entry.confidence, Confidence::Medium);
    for topic in [
        "ai-prompt-outcome-first",
        "ai-prompt-context-and-why",
        "ai-prompt-verification-gates",
        "ai-prompt-bounded-authority",
        "ai-prompt-evaluation-awareness",
        "ai-prompt-effort-and-settings",
        "ai-prompt-few-shot-xml",
        "ai-prompt-conflict-and-redundancy",
        "ai-prompt-reproducibility-and-locks",
        "ai-prompt-sandbagging-and-reward-hacking",
        "ai-neuralese-and-auditability",
        "ai-thai-search-and-bm25",
    ] {
        // Topic headings in the merged research document are human-readable
        // titles, so check for a distinctive phrase from each topic instead.
        let needle = match topic {
            "ai-prompt-outcome-first" => "outcome",
            "ai-prompt-context-and-why" => "context",
            "ai-prompt-verification-gates" => "verification",
            "ai-prompt-bounded-authority" => "authority",
            "ai-prompt-evaluation-awareness" => "evaluation",
            "ai-prompt-effort-and-settings" => "settings",
            "ai-prompt-few-shot-xml" => "few-shot",
            "ai-prompt-conflict-and-redundancy" => "conflict",
            "ai-prompt-reproducibility-and-locks" => "reproducib",
            "ai-prompt-sandbagging-and-reward-hacking" => "sandbagging",
            "ai-neuralese-and-auditability" => "neuralese",
            "ai-thai-search-and-bm25" => "BM25",
            _ => panic!("unexpected topic {topic}"),
        };
        assert!(
            entry
                .body_en
                .to_lowercase()
                .contains(&needle.to_lowercase()),
            "ai-operations research missing topic {topic} ({needle})"
        );
    }
    let ai_count = vault
        .entries
        .iter()
        .filter(|entry| entry.domain == "ai-operations")
        .count();
    assert_eq!(ai_count, 1);
}

#[test]
fn meta_and_foundational_domain_entries_exist() {
    let vault = load_vault(vault_dir()).unwrap();
    let expectations: [(&str, &[&str]); 9] = [
        (
            "empirical-science-research",
            &["Ayanamsa", "relativity", "DNA"],
        ),
        (
            "formal-science-research",
            &["Julian Day", "Bayes", "quantifier"],
        ),
        (
            "computing-research",
            &["FTS5", "Rust", "SQL", "event sourcing"],
        ),
        (
            "symbolic-systems-research",
            &["BaZi", "Vedic", "Human Design"],
        ),
        (
            "cognitive-learning-research",
            &["spaced repetition", "bias", "systems thinking"],
        ),
        (
            "meta-epistemology-research",
            &["no-signaling", "Wu Xing", "correlation"],
        ),
        (
            "humanities-history-research",
            &["Ptolemy", "falsifiability", "alignment"],
        ),
        (
            "applied-tools-research",
            &["polynomial", "rule-based", "calc"],
        ),
        (
            "ai-operations-research",
            &["outcome-first", "sandbagging", "neuralese", "BM25"],
        ),
    ];
    for (id, needles) in expectations {
        let entry = vault
            .get(id)
            .unwrap_or_else(|| panic!("missing research document {id}"));
        let haystack = entry.body_en.to_lowercase();
        for needle in needles {
            assert!(
                haystack.contains(&needle.to_lowercase()),
                "{id} missing expected topic '{needle}'"
            );
        }
    }
}

#[test]
fn lint_flags_invalid_taxonomy_and_missing_symbolic_note() {
    let mut bad = make_entry("bad-taxonomy", "Bad Taxonomy");
    bad.domain = "not-a-domain".to_string();
    bad.entry_type = "not-a-type".to_string();
    let mut symbolic = make_entry("symbolic-no-note", "Symbolic No Note");
    symbolic.domain = "symbolic-systems".to_string();
    symbolic.epistemic = Epistemic::Symbolic;
    symbolic.body_en = "A symbolic rule set.".to_string();
    let kb = KnowledgeBase::from_entries(vec![bad, symbolic.clone()]);
    let report = kb.lint();
    assert!(report.invalid_domains.contains(&"bad-taxonomy".to_string()));
    assert!(report
        .invalid_entry_types
        .contains(&"bad-taxonomy".to_string()));
    assert!(report
        .symbolic_missing_note
        .contains(&"symbolic-no-note".to_string()));
    assert!(!report.is_clean());

    let mut note = symbolic;
    note.id = "symbolic-note".to_string();
    note.title_en = "Symbolic Note".to_string();
    note.body_en = "This is not an empirical causation claim.".to_string();
    let kb = KnowledgeBase::from_entries(vec![note]);
    assert!(kb.lint().symbolic_missing_note.is_empty());
}

#[test]
fn sync_vault_writes_and_removes_stale_markdown() {
    let dir = temp_dir("sync");
    let a = make_entry("a", "Alpha");
    let b = make_entry("b", "Beta");
    sync_vault(&dir, &[a.clone(), b.clone()]).unwrap();
    assert!(dir.join("test/a.md").exists());
    assert!(dir.join("test/b.md").exists());
    sync_vault(&dir, &[b.clone()]).unwrap();
    assert!(!dir.join("test/a.md").exists());
    let vault = load_vault(&dir).unwrap();
    assert_eq!(vault.entries, vec![b]);
}
