use knowledge::{
    all, by_category, by_tag, categories, category_counts, get, parse_tsv, search,
    search_in_category, search_ranked, Entry, KnowledgeBase, KnowledgeError, DOMAINS,
};
use std::collections::HashSet;

const ROW: &str = "custom-id\tcustom\tชื่อไทย\tCustom Title\talias|alias two\ttag-one|tag-two\tสรุป\tSummary\tเนื้อหา\tBody text\tsource";

fn custom_entry() -> Entry {
    parse_tsv(ROW).unwrap().remove(0)
}

#[test]
fn bundled_dataset_is_consistent() {
    let entries = all();
    assert_eq!(
        entries.len(),
        9,
        "expected one research document per domain"
    );

    let mut ids = HashSet::new();
    for entry in entries {
        assert!(ids.insert(entry.id.as_str()), "duplicate id {}", entry.id);
        assert_eq!(entry.id, entry.id.to_lowercase());
        assert_eq!(entry.category, entry.category.to_lowercase());
        assert!(!entry.id.is_empty());
        assert!(!entry.category.is_empty());
        assert!(!entry.title_th.is_empty(), "{} has no Thai title", entry.id);
        assert!(
            !entry.title_en.is_empty(),
            "{} has no English title",
            entry.id
        );
        assert!(
            !entry.summary_th.is_empty(),
            "{} has no Thai summary",
            entry.id
        );
        assert!(
            !entry.summary_en.is_empty(),
            "{} has no English summary",
            entry.id
        );
        assert!(!entry.body_th.is_empty(), "{} has no Thai body", entry.id);
        assert!(
            !entry.body_en.is_empty(),
            "{} has no English body",
            entry.id
        );
        assert!(!entry.source.is_empty(), "{} has no source", entry.id);
        assert!(!entry.aliases.is_empty(), "{} has no aliases", entry.id);
        assert!(!entry.tags.is_empty(), "{} has no tags", entry.id);
        assert!(entry.aliases.iter().all(|alias| !alias.trim().is_empty()));
        assert!(entry.tags.iter().all(|tag| !tag.trim().is_empty()));
    }

    for category in DOMAINS {
        assert!(
            !by_category(category).is_empty(),
            "category '{category}' has no entries"
        );
    }

    let listed = categories();
    for category in [
        "empirical-science",
        "formal-science",
        "computing",
        "symbolic-systems",
        "ai-operations",
    ] {
        assert!(listed.iter().any(|name| name == category));
    }

    let counts = category_counts();
    let total: usize = counts.iter().map(|(_, count)| count).sum();
    assert_eq!(total, entries.len());
}

#[test]
fn lookups_are_case_insensitive_and_filterable() {
    let entry = get("EMPIRICAL-SCIENCE-RESEARCH").expect("entry should exist");
    assert_eq!(entry.category, "empirical-science");
    assert_eq!(entry.title_en, "Research Synthesis: Empirical Science");

    let research = by_tag("research");
    assert_eq!(research.len(), 9);

    let learning = search_in_category("spaced repetition", "cognitive-learning");
    assert!(!learning.is_empty());
    assert_eq!(learning[0].id, "cognitive-learning-research");
    assert!(learning
        .iter()
        .all(|item| item.category == "cognitive-learning"));
}

#[test]
fn general_science_and_learning_topics_are_searchable() {
    let cases = [
        ("Newton laws", "empirical-science"),
        ("กฎของนิวตัน", "empirical-science"),
        ("แรงโน้มถ่วง", "empirical-science"),
        ("entropy", "empirical-science"),
        ("quantum", "empirical-science"),
        ("scientific method", "empirical-science"),
        ("atom", "empirical-science"),
        ("machine learning", "computing"),
        ("transformer", "computing"),
        ("LLM", "computing"),
        ("RAG", "computing"),
        ("spaced repetition", "cognitive-learning"),
        ("active recall", "cognitive-learning"),
        ("Feynman technique", "cognitive-learning"),
        ("working memory", "cognitive-learning"),
        ("derivative", "formal-science"),
        ("Bayes", "formal-science"),
        ("Big-O", "computing"),
        ("recursion", "computing"),
        ("day master", "symbolic-systems"),
        ("nakshatra", "symbolic-systems"),
        ("Placidus", "symbolic-systems"),
        ("incarnation cross", "symbolic-systems"),
        ("Durand-Kerner", "applied-tools"),
    ];

    for (query, domain) in cases {
        let hits = search_in_category(query, domain);
        assert!(!hits.is_empty(), "query '{query}' returned no hits");
        let expected = format!("{domain}-research");
        assert_eq!(
            hits[0].id, expected,
            "query '{query}' returned {} first",
            hits[0].id
        );
    }
}

#[test]
fn thai_category_words_find_whole_topics() {
    let physics = search("ฟิสิกส์");
    assert!(!physics.is_empty());
    assert!(physics
        .iter()
        .any(|entry| entry.category == "empirical-science"));

    let ai = search("ปัญญาประดิษฐ์");
    assert!(ai.iter().any(|entry| entry.category == "ai-operations"));

    let learning = search("การเรียนรู้");
    assert!(learning
        .iter()
        .any(|entry| entry.category == "cognitive-learning"));
}

#[test]
fn search_ranked_sorts_by_score_and_handles_empty_queries() {
    assert!(search("").is_empty());
    assert!(search("   ").is_empty());
    assert!(search("zzzznotarealknowledgequery").is_empty());
    assert!(search_ranked("").is_empty());

    let hits = search_ranked("physics");
    assert!(!hits.is_empty());
    assert_eq!(hits[0].entry.category, "empirical-science");
    assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
    assert!(hits[0].score > 0.0);
    assert_eq!(hits[0].entry.id, hits[0].id());
}

#[test]
fn parse_tsv_reads_rows_and_normalises_keys() {
    let entries = parse_tsv(ROW).unwrap();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.id, "custom-id");
    assert_eq!(entry.category, "custom");
    assert_eq!(entry.aliases, vec!["alias", "alias two"]);
    assert_eq!(entry.tags, vec!["tag-one", "tag-two"]);
    assert_eq!(entry.source, "source");

    let upper = "UPPER-ID\tCUSTOM\tชื่อ\tTitle\tA\tTAG\tสรุป\tSummary\tเนื้อหา\tBody\tsource";
    let parsed = parse_tsv(upper).unwrap();
    assert_eq!(parsed[0].id, "upper-id");
    assert_eq!(parsed[0].category, "custom");
    assert_eq!(parsed[0].tags, vec!["tag"]);

    let with_comments = format!("# comment\n\n{ROW}\n# another comment\n");
    assert_eq!(parse_tsv(&with_comments).unwrap().len(), 1);
}

#[test]
fn parse_tsv_reports_malformed_rows() {
    let malformed = ROW.replace("\tsource", "");
    assert!(matches!(
        parse_tsv(&malformed),
        Err(KnowledgeError::MalformedLine {
            expected: 11,
            found: 10,
            ..
        })
    ));

    let empty_title = ROW.replace("Custom Title", "");
    assert!(matches!(
        parse_tsv(&empty_title),
        Err(KnowledgeError::EmptyField {
            field: "title_en",
            ..
        })
    ));

    let duplicate = format!("{ROW}\n{ROW}");
    assert!(matches!(
        parse_tsv(&duplicate),
        Err(KnowledgeError::DuplicateId { line: 2, .. })
    ));
}

#[test]
fn custom_knowledge_base_can_be_extended_and_searched() {
    let mut kb = KnowledgeBase::from_tsv(ROW).unwrap();
    assert_eq!(kb.len(), 1);
    assert_eq!(kb.categories(), vec!["custom"]);
    assert_eq!(kb.category_counts(), vec![("custom".to_string(), 1)]);
    assert!(kb.get("custom-id").is_some());
    assert!(!kb.search("Body text", None).is_empty());

    let mut second = custom_entry();
    second.id = "custom-id-2".to_string();
    second.title_th = "ชื่อไทยอีกเรื่อง".to_string();
    second.title_en = "Another Topic".to_string();
    second.aliases = vec!["second topic".to_string()];
    kb.add(second).unwrap();
    assert_eq!(kb.len(), 2);
    assert_eq!(kb.get("custom-id-2").unwrap().title_en, "Another Topic");
    assert_eq!(kb.category_counts(), vec![("custom".to_string(), 2)]);

    let duplicate = custom_entry();
    assert!(matches!(
        kb.add(duplicate),
        Err(KnowledgeError::AlreadyExists { .. })
    ));
    assert_eq!(kb.len(), 2);
}
