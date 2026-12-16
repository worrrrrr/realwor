use knowledge::{
    all, by_epistemic, entries_to_json, entries_to_tsv, lint, parse_entries_json, parse_tsv,
    parse_tsv_with_warnings, Confidence, Entry, Epistemic, ImportMode, KnowledgeBase,
    KnowledgeError,
};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("knowledge-test-tmp")
        .join(format!(
            "{name}-{}-{nanos}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_entry(id: &str, title_en: &str) -> Entry {
    Entry {
        id: id.to_string(),
        category: "test".to_string(),
        domain: "applied-tools".to_string(),
        entry_type: "concept".to_string(),
        title_th: format!("ไทย {id}"),
        title_en: title_en.to_string(),
        aliases: Vec::new(),
        tags: Vec::new(),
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

fn canonical(id: &str) -> String {
    entries_to_tsv(&[make_entry(id, &format!("Title {id}"))])
        .trim_end()
        .to_string()
}

fn set_field(row: &str, index: usize, value: &str) -> String {
    let mut fields: Vec<&str> = row.split('\t').collect();
    fields[index] = value;
    fields.join("\t")
}

fn file_base(name: &str, entries: &[Entry]) -> (PathBuf, KnowledgeBase) {
    let dir = temp_dir(name);
    fs::write(dir.join("entries.tsv"), entries_to_tsv(entries)).unwrap();
    let mut kb = KnowledgeBase::open_dir(&dir).unwrap();
    kb.set_actor("runtime");
    kb.reconcile().unwrap();
    (dir, kb)
}

#[test]
fn bundled_entries_have_epistemic_and_provenance() {
    let entries = all();
    assert_eq!(entries.len(), 9);
    for entry in entries {
        assert!(!entry.source.is_empty());
        assert!(!entry.last_reviewed.is_empty());
        assert_eq!(entry.last_reviewed.len(), 10);
        assert_eq!(entry.version, 1);
        assert!(entry.embedding.is_none());
    }
    assert!(entries
        .iter()
        .any(|entry| entry.epistemic == Epistemic::Empirical));
    assert!(entries
        .iter()
        .any(|entry| entry.epistemic == Epistemic::Formal));
    assert!(entries
        .iter()
        .any(|entry| entry.epistemic == Epistemic::Symbolic));
    for entry in entries {
        assert!(
            knowledge::is_valid_domain(&entry.domain),
            "invalid domain for {}: {}",
            entry.id,
            entry.domain
        );
        assert!(
            knowledge::is_valid_entry_type(&entry.entry_type),
            "invalid entry_type for {}: {}",
            entry.id,
            entry.entry_type
        );
        assert_eq!(entry.category, entry.domain, "{}", entry.id);
        assert_eq!(entry.entry_type, "domain-overview", "{}", entry.id);
    }
}

#[test]
fn epistemic_values_parse_and_display() {
    assert_eq!(Epistemic::parse("empirical"), Some(Epistemic::Empirical));
    assert_eq!(Epistemic::parse(" FORMAL "), Some(Epistemic::Formal));
    assert_eq!(Epistemic::parse("symbolic"), Some(Epistemic::Symbolic));
    assert_eq!(Epistemic::parse("other"), None);
    assert_eq!(Epistemic::Symbolic.to_string(), "symbolic");
    assert_eq!(Confidence::parse("HIGH"), Some(Confidence::High));
    assert_eq!(Confidence::parse("certain"), None);
    assert_eq!(Confidence::Low.to_string(), "low");
}

#[test]
fn canonical_tsv_rejects_missing_required_fields() {
    for (index, field) in [
        (10, "source"),
        (11, "epistemic"),
        (12, "confidence"),
        (13, "last_reviewed"),
        (16, "version"),
    ] {
        let row = set_field(&canonical("missing"), index, "");
        let error = parse_tsv(&row).expect_err("missing field must be rejected");
        match error {
            KnowledgeError::EmptyField {
                entry_id,
                field: error_field,
                ..
            } => {
                assert_eq!(entry_id, "missing");
                assert_eq!(error_field, field);
            }
            other => panic!("unexpected error kind: {other:?}"),
        }
    }
}

#[test]
fn canonical_tsv_rejects_invalid_enums_dates_and_versions() {
    let row = canonical("bad");
    let error =
        parse_tsv(&set_field(&row, 11, "mystery")).expect_err("bad epistemic must be rejected");
    assert!(matches!(
        error,
        KnowledgeError::InvalidEnum {
            entry_id,
            field: "epistemic",
            ..
        } if entry_id == "bad"
    ));
    let error =
        parse_tsv(&set_field(&row, 12, "very-high")).expect_err("bad confidence must be rejected");
    assert!(matches!(
        error,
        KnowledgeError::InvalidEnum {
            entry_id,
            field: "confidence",
            ..
        } if entry_id == "bad"
    ));
    for bad_date in ["2026-13-01", "2025-02-29", "not-a-date", "2026-1-1"] {
        let error =
            parse_tsv(&set_field(&row, 13, bad_date)).expect_err("bad date must be rejected");
        assert!(matches!(
            error,
            KnowledgeError::InvalidDate {
                entry_id,
                field: "last_reviewed",
                ..
            } if entry_id == "bad"
        ));
    }
    for bad_version in ["0", "abc", "-1"] {
        let error =
            parse_tsv(&set_field(&row, 16, bad_version)).expect_err("bad version must be rejected");
        assert!(matches!(
            error,
            KnowledgeError::InvalidVersion { entry_id, .. } if entry_id == "bad"
        ));
    }
}

#[test]
fn legacy_eleven_column_rows_get_conservative_defaults() {
    let row = "legacy-id\ttest\tชื่อ\tLegacy\talias\ttag\tสรุป\tSummary\tเนื้อหา\tBody\tsource";
    let entry = parse_tsv(row).unwrap().remove(0);
    assert_eq!(entry.id, "legacy-id");
    assert_eq!(entry.confidence, Confidence::Low);
    assert_eq!(entry.epistemic, Epistemic::Empirical);
    assert_eq!(entry.last_reviewed, "1970-01-01");
    assert_eq!(entry.version, 1);
    assert!(entry.related_ids.is_empty());
    assert!(entry.contradicts.is_empty());
    assert!(entry.embedding.is_none());
}

#[test]
fn unknown_related_and_contradicts_are_warnings_not_rejections() {
    let row = canonical("refs");
    let row = set_field(
        &set_field(&row, 14, "ghost-related"),
        15,
        "ghost-contradicts",
    );
    let (entries, warnings) = parse_tsv_with_warnings(&row).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(warnings.len(), 2);
    assert!(warnings
        .iter()
        .any(|warning| warning.contains("ghost-related")));
    assert!(warnings
        .iter()
        .any(|warning| warning.contains("ghost-contradicts")));

    let kb = KnowledgeBase::from_tsv(&row).unwrap();
    assert_eq!(kb.len(), 1);
    assert_eq!(kb.warnings().len(), 2);
}

#[test]
fn by_epistemic_returns_owned_entries_of_one_layer() {
    let formal = by_epistemic(Epistemic::Formal);
    assert!(!formal.is_empty());
    assert!(formal
        .iter()
        .all(|entry| entry.epistemic == Epistemic::Formal));
    let empirical = by_epistemic(Epistemic::Empirical);
    assert!(empirical
        .iter()
        .all(|entry| entry.epistemic == Epistemic::Empirical));
    assert!(empirical.len() > formal.len());
}

#[test]
fn search_with_epistemic_filter_restricts_corpus() {
    let mut empirical = make_entry("emp", "Nebula Energy");
    empirical.epistemic = Epistemic::Empirical;
    let mut formal = make_entry("formal", "Nebula Axiom");
    formal.epistemic = Epistemic::Formal;
    let kb = KnowledgeBase::from_entries(vec![empirical, formal]);

    let all = kb.search("nebula", None);
    assert_eq!(all.len(), 2);
    let only_formal = kb.search("nebula", Some(Epistemic::Formal));
    assert_eq!(only_formal.len(), 1);
    assert_eq!(only_formal[0].id, "formal");
    let only_symbolic = kb.search("nebula", Some(Epistemic::Symbolic));
    assert!(only_symbolic.is_empty());
}

#[test]
fn thai_bigram_query_finds_quantum_entry() {
    let hits = knowledge::search("ฟิสิกส์ควอนตัม");
    assert!(!hits.is_empty());
    assert_eq!(hits[0].id, "meta-epistemology-research");
    let shorter = knowledge::search("ควอนตัม");
    assert_eq!(shorter[0].id, "meta-epistemology-research");
}

#[test]
fn english_query_returns_the_same_quantum_entry() {
    let hits = knowledge::search("quantum");
    assert!(!hits.is_empty());
    assert_eq!(hits[0].id, "meta-epistemology-research");
}

#[test]
fn no_match_returns_empty_vec_not_error() {
    assert!(knowledge::search("zzzznotarealztopic").is_empty());
    assert!(knowledge::search("ฃฃฃฃ").is_empty());
    assert!(knowledge::search_ranked("zzzznotarealztopic").is_empty());
    let kb = KnowledgeBase::new();
    assert!(kb.search("anything", None).is_empty());
}

#[test]
fn bm25_prefers_title_over_body() {
    let mut title_match = make_entry("title-match", "Zorblax Protocol");
    title_match.body_en = "An unrelated description.".to_string();
    let mut body_match = make_entry("body-match", "Completely Different Topic");
    body_match.body_en = "The word zorblax appears in the body only.".to_string();
    let kb = KnowledgeBase::from_entries(vec![title_match, body_match]);
    let hits = kb.search_ranked("zorblax");
    assert_eq!(hits[0].entry.id, "title-match");
    assert!(hits[0].score > hits[1].score);
    assert_eq!(
        kb.search_in_category("zorblax", "test")[0].id,
        "title-match"
    );
}

#[test]
fn by_tag_filters_and_ranks_through_bm25() {
    let mut first = make_entry("tag-title", "Quantum Mechanics");
    first.tags = vec!["quantum".to_string()];
    let mut second = make_entry("tag-body", "Biology Notes");
    second.tags = vec!["quantum".to_string()];
    second.body_en = "Quantum effects appear in cells.".to_string();
    let mut third = make_entry("tag-none", "Other Topic");
    third.tags = vec!["other".to_string()];
    let kb = KnowledgeBase::from_entries(vec![first, second, third]);
    let hits = kb.by_tag("quantum");
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, "tag-title");
    assert!(hits.iter().all(|entry| entry.has_tag("quantum")));
}

#[test]
fn semantic_search_stub_returns_not_implemented() {
    let kb = KnowledgeBase::new();
    assert!(matches!(
        kb.search_semantic("anything", 5),
        Err(KnowledgeError::NotImplemented)
    ));
    assert!(matches!(
        knowledge::search_semantic("anything", 5),
        Err(KnowledgeError::NotImplemented)
    ));
}

#[test]
fn from_tsv_emits_single_import_event() {
    let kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Alpha")])).unwrap();
    assert_eq!(kb.events().len(), 1);
    let event = &kb.events()[0];
    assert_eq!(event.op, "import");
    assert_eq!(event.id, "*");
    assert_eq!(event.actor, "api");
    assert!(event.before_hash.is_empty());
    assert!(!event.after_hash.is_empty());
    assert_eq!(event.snapshot.as_ref().unwrap().len(), 1);
}

#[test]
fn add_emits_add_event_and_writes_events_file() {
    let (dir, mut kb) = file_base("add-event", &[make_entry("a", "Alpha")]);
    kb.add(make_entry("b", "Beta")).unwrap();
    let event = kb.events().last().unwrap();
    assert_eq!(event.op, "add");
    assert_eq!(event.id, "b");
    assert_eq!(event.actor, "runtime");
    assert!(event.before_hash.is_empty());
    assert!(!event.after_hash.is_empty());
    assert!(event.after_entry.is_some());
    let log = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2);
    assert!(log.contains("\"op\":\"add\""));
    let reopened = KnowledgeBase::open_dir(&dir).unwrap();
    assert!(reopened
        .warnings()
        .iter()
        .all(|warning| !warning.contains("disagrees")));
    assert_eq!(reopened.len(), 2);
}

#[test]
fn update_bumps_version_only_when_title_or_body_changes() {
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Alpha")])).unwrap();
    let mut changed_source = kb.get("a").unwrap().clone();
    changed_source.source = "another source".to_string();
    kb.update(changed_source).unwrap();
    assert_eq!(kb.get("a").unwrap().version, 1);

    let mut changed_body = kb.get("a").unwrap().clone();
    changed_body.body_en = "New body text".to_string();
    kb.update(changed_body).unwrap();
    assert_eq!(kb.get("a").unwrap().version, 2);
    let event = kb.events().last().unwrap();
    assert_eq!(event.op, "update");
    assert!(!event.before_hash.is_empty());
    assert!(!event.after_hash.is_empty());
    assert_eq!(event.before_entry.as_ref().unwrap().version, 1);
    assert_eq!(event.after_entry.as_ref().unwrap().version, 2);
}

#[test]
fn remove_emits_remove_event_with_empty_after_hash() {
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[
        make_entry("a", "Alpha"),
        make_entry("b", "Beta"),
    ]))
    .unwrap();
    let removed = kb.remove("b").unwrap();
    assert_eq!(removed.id, "b");
    assert!(kb.get("b").is_none());
    let event = kb.events().last().unwrap();
    assert_eq!(event.op, "remove");
    assert_eq!(event.id, "b");
    assert!(!event.before_hash.is_empty());
    assert!(event.after_hash.is_empty());
    assert!(kb.history("b").iter().any(|event| event.op == "remove"));
    assert!(matches!(
        kb.remove("missing"),
        Err(KnowledgeError::UnknownEntry { .. })
    ));
}

#[test]
fn history_includes_dataset_level_events() {
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Alpha")])).unwrap();
    kb.add(make_entry("b", "Beta")).unwrap();
    let a_history = kb.history("a");
    let b_history = kb.history("b");
    assert_eq!(a_history.len(), 1);
    assert_eq!(a_history[0].op, "import");
    assert_eq!(b_history.len(), 2);
    assert_eq!(b_history[1].op, "add");
    assert_eq!(b_history[1].id, "b");
}

#[test]
fn snapshot_at_replays_add_and_update() {
    let mut kb =
        KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Original Title")])).unwrap();
    let import_ts = kb.events()[0].ts.clone();
    assert_eq!(kb.snapshot_at(&import_ts).len(), 1);

    kb.add(make_entry("b", "Beta")).unwrap();
    let after_add_ts = kb.events().last().unwrap().ts.clone();
    assert_eq!(kb.snapshot_at(&after_add_ts).len(), 2);

    let mut updated = kb.get("a").unwrap().clone();
    updated.title_en = "Changed Title".to_string();
    updated.body_en = "Changed body".to_string();
    kb.update(updated).unwrap();
    let after_update_ts = kb.events().last().unwrap().ts.clone();

    let at_add = kb.snapshot_at(&after_add_ts);
    let at_update = kb.snapshot_at(&after_update_ts);
    assert_eq!(at_add.len(), 2);
    assert_eq!(
        at_add
            .iter()
            .find(|entry| entry.id == "a")
            .unwrap()
            .title_en,
        "Original Title"
    );
    assert_eq!(
        at_update
            .iter()
            .find(|entry| entry.id == "a")
            .unwrap()
            .title_en,
        "Changed Title"
    );
    assert_eq!(kb.snapshot_at(&import_ts).len(), 1);
}

#[test]
fn reconcile_replaces_event_log_but_keeps_entries() {
    let (dir, mut kb) = file_base("reconcile", &[make_entry("a", "Alpha")]);
    kb.add(make_entry("b", "Beta")).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("events.jsonl"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    let entries_before = entries_to_tsv(kb.entries());
    let event = kb.reconcile().unwrap();
    assert_eq!(event.op, "reconcile");
    assert_eq!(event.id, "*");
    assert_eq!(kb.events().len(), 1);
    assert_eq!(entries_to_tsv(kb.entries()), entries_before);
    let log = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1);
    assert!(log.contains("\"op\":\"reconcile\""));
    assert_eq!(kb.snapshot_at(&event.ts).len(), 2);
}

#[test]
fn events_disagreement_warns_and_uses_tsv() {
    let dir = temp_dir("mismatch");
    let real = make_entry("real", "Real Entry");
    let ghost = make_entry("ghost", "Ghost Entry");
    fs::write(dir.join("entries.tsv"), entries_to_tsv(&[real])).unwrap();
    let snapshot = entries_to_json(&[ghost]).trim().to_string();
    let line = format!(
        "{{\"ts\":\"2026-12-16T00:00:00.000Z\",\"op\":\"reconcile\",\"id\":\"*\",\"actor\":\"api\",\"reason\":\"test\",\"before_hash\":\"\",\"after_hash\":\"x\",\"source\":\"tsv\",\"snapshot\":{snapshot}}}\n"
    );
    fs::write(dir.join("events.jsonl"), line).unwrap();
    let kb = KnowledgeBase::open_dir(&dir).unwrap();
    assert!(kb
        .warnings()
        .iter()
        .any(|warning| warning.contains("disagrees with entries.tsv")));
    assert!(kb.get("real").is_some());
    assert!(kb.get("ghost").is_none());
}

#[test]
fn load_dir_missing_entries_errors_but_open_dir_starts_empty() {
    let dir = temp_dir("missing-entries");
    assert!(KnowledgeBase::load_dir(&dir).is_err());
    let kb = KnowledgeBase::open_dir(&dir).unwrap();
    assert!(kb.is_empty());
    assert!(kb
        .warnings()
        .iter()
        .any(|warning| warning.contains("entries.tsv not found")));
}

#[test]
fn add_rejects_exact_duplicate_title_and_alias() {
    let mut kb =
        KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Quantum Mechanics")])).unwrap();
    let duplicate_title = make_entry("b", "Quantum Mechanics");
    assert!(matches!(
        kb.add(duplicate_title),
        Err(KnowledgeError::DuplicateOf(id)) if id == "a"
    ));
    let mut duplicate_alias = make_entry("c", "Different Title");
    duplicate_alias
        .aliases
        .push("Quantum Mechanics".to_string());
    assert!(matches!(
        kb.add(duplicate_alias),
        Err(KnowledgeError::DuplicateOf(id)) if id == "a"
    ));
    assert_eq!(kb.len(), 1);
}

#[test]
fn add_rejects_english_edit_distance_duplicate_and_force_allows_it() {
    let mut kb =
        KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Quantum Mechanics")])).unwrap();
    let similar = make_entry("b", "Quantum Mechanic");
    assert!(matches!(
        kb.add(similar.clone()),
        Err(KnowledgeError::DuplicateOf(id)) if id == "a"
    ));
    kb.add_with_options(similar, true).unwrap();
    assert_eq!(kb.len(), 2);
    assert_eq!(kb.find_duplicates().len(), 1);
}

#[test]
fn add_rejects_thai_bigram_duplicate() {
    let mut base = make_entry("a", "Thai Base");
    base.title_th = "การเรียนรู้ของเครื่อง".to_string();
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[base])).unwrap();
    let mut similar = make_entry("b", "Thai Similar");
    similar.title_th = "การเรียนรู้ของเครื่องมือ".to_string();
    assert!(matches!(
        kb.add(similar),
        Err(KnowledgeError::DuplicateOf(id)) if id == "a"
    ));
}

#[test]
fn thai_combining_marks_are_stripped_for_comparison_only() {
    assert_eq!(
        knowledge::normalize_for_compare("  ฟิสิกส์  "),
        knowledge::normalize_for_compare("ฟสกส")
    );
    let stored = "ฟิสิกส์";
    assert_eq!(knowledge::normalize_for_compare(stored), "ฟสกส");
}

#[test]
fn first_character_guard_keeps_negated_prefixes_distinct() {
    let mut kb = KnowledgeBase::new();
    kb.add(make_entry("a", "Supervised Learning")).unwrap();
    kb.add(make_entry("b", "Unsupervised Learning")).unwrap();
    assert_eq!(kb.len(), 2);
    assert!(kb.find_duplicates().is_empty());
}

#[test]
fn contradiction_auto_back_reference_emits_update_event() {
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[make_entry("a", "Alpha")])).unwrap();
    let mut new_entry = make_entry("b", "Beta");
    new_entry.contradicts = vec!["a".to_string()];
    kb.add(new_entry).unwrap();
    let a = kb.get("a").unwrap();
    let b = kb.get("b").unwrap();
    assert!(a.contradicts.iter().any(|id| id == "b"));
    assert!(b.contradicts.iter().any(|id| id == "a"));
    let ops: Vec<&str> = kb.events().iter().map(|event| event.op.as_str()).collect();
    assert_eq!(ops, vec!["import", "add", "update"]);
    let update = kb.events().last().unwrap();
    assert_eq!(update.id, "a");
    assert!(update.reason.contains("contradicts back-reference"));
    assert_eq!(kb.get("a").unwrap().version, 1);
}

#[test]
fn find_duplicates_reports_candidates() {
    let kb = KnowledgeBase::from_entries(vec![
        make_entry("a", "Same Topic"),
        make_entry("b", "Same Topic"),
        make_entry("c", "Different Topic"),
    ]);
    let duplicates = kb.find_duplicates();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].first_id, "a");
    assert_eq!(duplicates[0].second_id, "b");
}

#[test]
fn lint_is_clean_on_backfilled_dataset() {
    let report = lint();
    assert!(report.is_clean(), "{report:#?}");
    assert!(report.duplicates.is_empty());
    assert!(report.contradictions.is_empty());
    assert!(report.stale_entries.is_empty());
    assert!(report.symbolic_high_confidence.is_empty());
    assert_eq!(report.warning_count(), 0);
}

#[test]
fn lint_flags_stale_asymmetric_and_symbolic_high_confidence() {
    let mut old = make_entry("old", "Old Empirical Entry");
    old.last_reviewed = "2000-01-01".to_string();
    let mut left = make_entry("left", "Left Entry");
    left.contradicts = vec!["right".to_string()];
    let right = make_entry("right", "Right Entry");
    let mut symbolic = make_entry("symbolic", "Symbolic Entry");
    symbolic.epistemic = Epistemic::Symbolic;
    symbolic.confidence = Confidence::High;
    symbolic.source = "some personal blog".to_string();
    let kb = KnowledgeBase::from_entries(vec![old, left, right, symbolic]);
    let report = kb.lint();
    assert!(report.stale_entries.contains(&"old".to_string()));
    assert_eq!(report.contradictions.len(), 1);
    assert!(!report.contradictions[0].symmetric);
    assert!(report
        .symbolic_high_confidence
        .contains(&"symbolic".to_string()));
    assert!(!report.is_clean());
    assert!(report.warning_count() >= 3);
}

#[test]
fn lint_accepts_symbolic_high_confidence_with_primary_source() {
    let mut symbolic = make_entry("symbolic", "Symbolic Entry");
    symbolic.epistemic = Epistemic::Symbolic;
    symbolic.confidence = Confidence::High;
    symbolic.source = "Brihat Parashara Hora Shastra".to_string();
    symbolic.domain = "symbolic-systems".to_string();
    symbolic.body_en = "This is not an empirical causation claim.".to_string();
    let kb = KnowledgeBase::from_entries(vec![symbolic]);
    assert!(kb.lint().is_clean());
}

#[test]
fn json_roundtrip_is_byte_identical() {
    let kb = knowledge::builtin();
    let json = kb.export_json();
    let parsed = parse_entries_json(&json).unwrap();
    assert_eq!(parsed.len(), kb.len());
    assert_eq!(entries_to_json(&parsed), json);

    let mut special = make_entry("special", "Quote \" and \\ backslash");
    special.body_en = "Line with \"quotes\", backslash \\ and tab\tinside".to_string();
    let json = entries_to_json(&[special.clone()]);
    let parsed = parse_entries_json(&json).unwrap();
    assert_eq!(parsed, vec![special]);
    assert_eq!(entries_to_json(&parsed), json);
}

#[test]
fn tsv_roundtrip_preserves_entries() {
    let entries = all();
    let tsv = entries_to_tsv(entries);
    let parsed = parse_tsv(&tsv).unwrap();
    assert_eq!(parsed, entries.to_vec());
    assert_eq!(entries_to_tsv(&parsed), tsv);
}

#[test]
fn parse_entries_json_reports_bad_input() {
    assert!(matches!(
        parse_entries_json("not json"),
        Err(KnowledgeError::Json { .. })
    ));
    assert!(parse_entries_json(r#"[{"id":"only-id"}]"#).is_err());
    assert!(matches!(
        parse_entries_json("42"),
        Err(KnowledgeError::Json { .. })
    ));
}

#[test]
fn import_merge_adds_updates_skips_and_replace_removes() {
    let mut kb = KnowledgeBase::from_tsv(&entries_to_tsv(&[
        make_entry("a", "Alpha"),
        make_entry("b", "Beta"),
    ]))
    .unwrap();
    let mut updated_b = make_entry("b", "Beta");
    updated_b.body_en = "Updated body".to_string();
    let merged = kb
        .import_entries(
            vec![
                make_entry("a", "Alpha"),
                updated_b,
                make_entry("c", "Gamma"),
            ],
            ImportMode::Merge,
            false,
        )
        .unwrap();
    assert_eq!(merged.skipped, 1);
    assert_eq!(merged.updated, 1);
    assert_eq!(merged.added, 1);
    assert_eq!(kb.get("b").unwrap().body_en, "Updated body");
    assert_eq!(kb.get("b").unwrap().version, 2);
    assert!(kb.get("c").is_some());
    assert_eq!(kb.len(), 3);

    let replaced = kb
        .import_entries(vec![make_entry("d", "Delta")], ImportMode::Replace, false)
        .unwrap();
    assert_eq!(replaced.removed, 3);
    assert_eq!(replaced.added, 1);
    assert_eq!(kb.len(), 1);
    assert!(kb.get("d").is_some());
    let ops: Vec<&str> = kb.events().iter().map(|event| event.op.as_str()).collect();
    assert!(ops.contains(&"remove"));
    assert!(ops.contains(&"add"));
}

#[test]
fn embedding_is_skipped_in_text_formats_and_loaded_from_sidecar() {
    let (dir, mut kb) = file_base("embeddings", &[make_entry("a", "Alpha")]);
    let mut updated = kb.get("a").unwrap().clone();
    updated.embedding = Some(vec![0.25, -0.5, 0.75]);
    kb.update(updated).unwrap();
    assert!(!kb.export_json().contains("embedding"));
    assert!(!kb.export_tsv().contains("embedding"));
    assert!(dir.join("embeddings.bin").exists());
    let reopened = KnowledgeBase::open_dir(&dir).unwrap();
    assert_eq!(
        reopened.get("a").unwrap().embedding,
        Some(vec![0.25, -0.5, 0.75])
    );
}
