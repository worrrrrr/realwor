use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use knowledge::{
    embedded_notes, inline_tags, install_defaults, markdown_links, normalize_tag, outline,
    parse_query, slugify, template_for, validate_slug, wiki_links, Category, Frontmatter,
    KnowledgeBase, LinkKind, MetaValue, Note, Severity, Status, WriteOptions,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "knowledge-test-{label}-{}-{stamp}-{count}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sample_note(category: Category, title: &str, slug: &str, body: &str) -> Note {
    let fm = Frontmatter::new(title)
        .with_description(format!("{title} description for testing"))
        .with_tags(["research", "testing"])
        .with_version("1.2.0")
        .with_status(Status::Active)
        .with_author("Test Suite")
        .with_model("any")
        .with_tools(["knowledge_search"])
        .with_skills(["second-brain-curation"])
        .with_extra("temperature", "0.2")
        .with_extra("stages", vec!["draft".to_string(), "review".to_string()]);
    Note::from_parts(category, slug, fm, body)
}

#[test]
fn frontmatter_roundtrip_preserves_fields_and_extras() {
    let fm = Frontmatter::new("Title: with colon \"quotes\"")
        .with_description("Line one\nLine two #tag [brackets], commas")
        .with_tags(["alpha", "beta-gamma"])
        .with_version("2.0.0")
        .with_status(Status::Deprecated)
        .with_author("O'Brien")
        .with_model("any")
        .with_tools(["knowledge_search", "calculator"])
        .with_skills(["prompt-engineering"])
        .with_extra("temperature", "0.3")
        .with_extra("steps", vec!["one".to_string(), "two".to_string()]);
    let mut fm = fm;
    fm.created = Some("2026-01-01".into());
    fm.updated = Some("2026-12-19".into());

    let rendered = fm.render();
    let parsed = Frontmatter::parse(&rendered).unwrap();
    assert_eq!(fm, parsed);
    assert_eq!(
        parsed.extra.get("temperature"),
        Some(&MetaValue::Text("0.3".into()))
    );
    assert_eq!(
        parsed.extra.get("steps").and_then(|v| v.as_list()),
        Some(&["one".to_string(), "two".to_string()][..])
    );
}

#[test]
fn frontmatter_parses_block_lists_and_block_scalars() {
    let raw = r#"
# comment
title: Block Note
description: |
  First line
  Second line
tags:
  - research
  - 'deep work'
tools:
  - knowledge_search
status: draft
notes: >
  folded
  text
"#;
    let fm = Frontmatter::parse(raw).unwrap();
    assert_eq!(fm.title, "Block Note");
    assert_eq!(fm.description.as_deref(), Some("First line\nSecond line"));
    assert_eq!(fm.tags, vec!["research", "deep work"]);
    assert_eq!(fm.tools, vec!["knowledge_search"]);
    assert_eq!(fm.status, Status::Draft);
    assert_eq!(
        fm.extra.get("notes").and_then(|v| v.as_text()),
        Some("folded text")
    );
}

#[test]
fn frontmatter_reports_errors_for_bad_input() {
    assert!(Frontmatter::parse("title: [unterminated").is_err());
    assert!(Frontmatter::parse("status: unknown").is_err());
    assert!(Frontmatter::parse("just text").is_err());
    assert!(Frontmatter::parse("  - stray").is_err());
}

#[test]
fn split_frontmatter_handles_bom_crlf_and_missing_fence() {
    let (fm, body) = knowledge::frontmatter::split_frontmatter(
        "\u{feff}---\r\ntitle: Hi\r\n---\r\n\r\nBody\r\n",
    );
    assert_eq!(fm, Some("title: Hi\r\n"));
    assert_eq!(body, "Body\r\n");

    let (fm, body) = knowledge::frontmatter::split_frontmatter("# Just body\n");
    assert!(fm.is_none());
    assert_eq!(body, "# Just body\n");

    let (fm, body) = knowledge::frontmatter::split_frontmatter("---\ntitle: open\nbody");
    assert!(fm.is_none());
    assert_eq!(body, "---\ntitle: open\nbody");
}

#[test]
fn note_parse_infers_title_and_keeps_detailed_body_verbatim() {
    let body = "# Inferred Title\n\n\u{0e2a}\u{0e27}\u{0e31}\u{0e2a}\u{0e14}\u{0e35} detailed content #\u{0e20}\u{0e32}\u{0e29}\u{0e32}\u{0e44}\u{0e17}\u{0e22}\n\n\u{0e04}\u{0e27}\u{0e32}\u{0e21}\u{0e23}\u{0e39}\u{0e49}\u{0e2a}\u{0e36}\u{0e01}\u{0e19}\u{0e35}\u{0e49}\u{0e04}\u{0e37}\u{0e2d}\u{0e2d}\u{0e30}\u{0e44}\u{0e23}\u{0e01}\u{0e47}\u{0e44}\u{0e14}\u{0e49}\n\n\u{0e40}\u{0e19}\u{0e37}\u{0e49}\u{0e2d}\u{0e2b}\u{0e32}\u{0e04}\u{0e27}\u{0e32}\u{0e21}\u{0e25}\u{0e30}\u{0e40}\u{0e2d}\u{0e35}\u{0e22}\u{0e14}\u{0e40}\u{0e25}\u{0e47}\u{0e01}\u{0e46}\n\n```rust\nfn main() {\n    let x = 1;\n}\n```\n\n| a | b |\n| - | - |\n| 1 | 2 |\n";
    let note = Note::parse(Category::Prompt, "inferred", body).unwrap();
    assert_eq!(note.title(), "Inferred Title");
    assert_eq!(note.body, body);

    let rendered = note.render();
    let reparsed = Note::parse(Category::Prompt, "inferred", &rendered).unwrap();
    assert_eq!(reparsed.body, body);
    assert_eq!(reparsed.frontmatter.title, "Inferred Title");

    let fallback = Note::parse(Category::Agent, "my-agent-note", "no heading here").unwrap();
    assert_eq!(fallback.title(), "My Agent Note");
}

#[test]
fn markdown_utilities_work_with_thai_and_fences() {
    assert_eq!(slugify("Deep Research Analyst"), "deep-research-analyst");
    assert_eq!(slugify("  Hello, World!  "), "hello-world");
    assert_eq!(slugify("คู่มือ Second Brain 2026"), "คู่มือ-second-brain-2026");
    assert_eq!(slugify("!!!"), "untitled");

    assert!(validate_slug("valid-slug_1").is_ok());
    assert!(validate_slug("คู่มือ").is_ok());
    assert!(validate_slug("../evil").is_err());
    assert!(validate_slug("a/b").is_err());
    assert!(validate_slug("").is_err());
    assert!(validate_slug(".").is_err());

    assert_eq!(normalize_tag("  #Deep  Work "), "deep-work");
}

#[test]
fn outline_and_links_ignore_code_and_support_wiki_links() {
    let body = "# Title\n\n## Section One\n\nText with [[prompts/other|Other Prompt]] and [[slug#anchor]].\n\n`[[not-a-link]]`\n\n```markdown\n# Not A Heading\n[[also-not]]\n[no](link.md)\n```\n\nSee [docs](../skills/good.md) and ![image](pic.png).\n\nSetext Heading\n--------------\n\nEnd #inline-tag and #\u{0e20}\u{0e32}\u{0e29}\u{0e32}\u{0e44}\u{0e17}\u{0e22} plus #second.\n";
    let entries = outline(body);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].title, "Title");
    assert_eq!(entries[1].title, "Section One");
    assert_eq!(entries[2].title, "Setext Heading");
    assert_eq!(entries[2].level, 2);

    let wiki = wiki_links(body);
    assert_eq!(wiki.len(), 2);
    assert_eq!(wiki[0].target, "prompts/other");
    assert_eq!(wiki[0].label.as_deref(), Some("Other Prompt"));
    assert_eq!(wiki[0].kind, LinkKind::Wiki);
    assert_eq!(wiki[1].target, "slug#anchor");

    let md = markdown_links(body);
    assert_eq!(md.len(), 1);
    assert_eq!(md[0].target, "../skills/good.md");

    let tags = inline_tags(body);
    assert_eq!(
        tags,
        vec![
            "inline-tag",
            "\u{0e20}\u{0e32}\u{0e29}\u{0e32}\u{0e44}\u{0e17}\u{0e22}",
            "second"
        ]
    );
}

#[test]
fn store_crud_categories_and_atomic_updates() {
    let dir = TempDir::new("crud");
    let kb = KnowledgeBase::open(dir.path().join("brain")).unwrap();
    for category in Category::all() {
        assert!(kb.category_dir(*category).is_dir());
    }

    let note = sample_note(
        Category::Prompt,
        "Deep Research",
        "deep-research",
        "# Deep Research\n\nDetailed body with [[skills/second-brain-curation]].\n",
    );
    let path = kb.put(&note).unwrap();
    assert!(path.ends_with("prompts/deep-research.md"));
    assert!(kb.exists(Category::Prompt, "deep-research").unwrap());
    assert!(!kb.exists(Category::Agent, "deep-research").unwrap());

    let loaded = kb.get(Category::Prompt, "deep-research").unwrap();
    assert_eq!(loaded.body, note.body);
    assert_eq!(loaded.frontmatter, note.frontmatter);
    assert_eq!(loaded.path.as_deref(), Some(path.as_path()));
    assert_eq!(kb.get_str("prompts/deep-research").unwrap(), loaded);
    assert!("prompt:deep-research".parse::<knowledge::NoteId>().is_err());
    assert_eq!(
        kb.get_by_id(&knowledge::NoteId::new(Category::Prompt, "deep-research"))
            .unwrap(),
        loaded
    );

    assert!(kb.create(&note).is_err());
    let existing = knowledge::NoteId::new(Category::Prompt, "deep-research");
    assert_eq!(existing.to_string(), "prompts/deep-research");

    let updated = kb
        .update(Category::Prompt, "deep-research", |n| {
            n.body.push_str("\nAppended line.\n");
        })
        .unwrap();
    assert!(updated.body.contains("Appended line."));
    assert!(updated.frontmatter.updated.is_some());

    let summaries = kb.list(Category::Prompt).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].title, "Deep Research");
    assert!(summaries[0].chars > 0);

    kb.delete(Category::Prompt, "deep-research").unwrap();
    assert!(kb.get(Category::Prompt, "deep-research").is_err());
    assert!(kb.delete(Category::Prompt, "deep-research").is_err());
}

#[test]
fn store_validation_rejects_unsafe_slugs_and_empty_titles() {
    let dir = TempDir::new("validation");
    let kb = KnowledgeBase::open(dir.path()).unwrap();
    let bad_slug = sample_note(Category::Skill, "Bad", "../escape", "body");
    assert!(kb.put(&bad_slug).is_err());

    let mut no_title = sample_note(Category::Skill, "", "no-title", "body");
    no_title.frontmatter.title = "   ".into();
    assert!(kb.put(&no_title).is_err());

    let mut bad_extra = sample_note(Category::Skill, "Bad Extra", "bad-extra", "body");
    bad_extra
        .frontmatter
        .extra
        .insert("bad key".into(), MetaValue::Text("x".into()));
    assert!(bad_extra.first_error().is_some());
    assert!(kb.put(&bad_extra).is_err());
}

#[test]
fn write_options_respect_overwrite_flag() {
    let dir = TempDir::new("overwrite");
    let kb = KnowledgeBase::open(dir.path()).unwrap();
    let note = sample_note(Category::Tool, "Calc", "calc", "# Calc\n\ncontent");
    kb.put_with_options(&note, WriteOptions { overwrite: false })
        .unwrap();
    let mut changed = note.clone();
    changed.body = "changed".into();
    assert!(kb
        .put_with_options(&changed, WriteOptions { overwrite: false })
        .is_err());
    kb.put_with_options(&changed, WriteOptions { overwrite: true })
        .unwrap();
    assert_eq!(kb.get(Category::Tool, "calc").unwrap().body, "changed");
}

#[test]
fn validation_warns_for_short_or_sparse_notes() {
    let mut note = Note::new(Category::Prompt, "Tiny", "short");
    note.slug = "tiny".into();
    let issues = note.validate();
    assert!(issues.iter().all(|i| i.severity == Severity::Warning));
    let warnings: Vec<_> = issues
        .iter()
        .filter(|i| i.severity == Severity::Warning)
        .map(|i| i.field.as_str())
        .collect();
    assert!(warnings.contains(&"body"));
    assert!(warnings.contains(&"description"));
    assert!(warnings.contains(&"tags"));

    let detailed = sample_note(
        Category::Prompt,
        "Detailed",
        "detailed",
        "# Detailed\n\nThis prompt has detailed instructions, constraints, examples and quality checks.\n",
    );
    assert!(detailed.first_error().is_none());
}

#[test]
fn search_ranking_filters_phrases_exclusions_and_pagination() {
    let dir = TempDir::new("search");
    let kb = KnowledgeBase::open(dir.path()).unwrap();

    kb.put(&sample_note(
        Category::Prompt,
        "Research Writer",
        "research-writer",
        "# Research Writer\n\nWrite evidence first research reports with citations and structured output.\n",
    ))
    .unwrap();
    kb.put(&sample_note(
        Category::Agent,
        "Research Agent",
        "research-agent",
        "# Research Agent\n\nAutonomous agent that plans, gathers evidence, cites sources and writes reports.\n",
    ))
    .unwrap();
    let mut calculator = sample_note(
        Category::Tool,
        "Calculator",
        "calculator",
        "# Calculator\n\nEvaluate math expressions and units. \u{0e04}\u{0e33}\u{0e19}\u{0e27}\u{0e13}\u{0e2a}\u{0e39}\u{0e15}\u{0e23}\u{0e2a}\u{0e39}\u{0e15}\u{0e23}\n",
    );
    calculator.frontmatter.tags = vec!["math".into(), "tool".into()];
    kb.put(&calculator).unwrap();

    let all = kb.search("research").unwrap();
    assert_eq!(all.total, 2);
    assert_eq!(all.hits.len(), 2);
    assert!(all.hits[0].score >= all.hits[1].score);
    assert!(all
        .hits
        .iter()
        .all(|h| h.matched_terms.contains(&"research".to_string())));

    let title_ranked = kb.search("research writer").unwrap();
    assert_eq!(title_ranked.total, 1);
    assert_eq!(
        title_ranked.hits[0].id.to_string(),
        "prompts/research-writer"
    );

    let prompt_only = kb.search("category:prompt research").unwrap();
    assert_eq!(prompt_only.total, 1);
    assert_eq!(prompt_only.hits[0].category, Category::Prompt);

    let by_tag = kb.search("tag:research").unwrap();
    assert_eq!(by_tag.total, 2);

    let excluded = kb.search("research -citations").unwrap();
    assert_eq!(excluded.total, 1);
    assert_eq!(excluded.hits[0].category, Category::Agent);

    let phrase = kb.search("\"structured output\"").unwrap();
    assert_eq!(phrase.total, 1);
    assert!(phrase.hits[0]
        .matched_terms
        .contains(&"structured output".to_string()));

    let thai = kb
        .search("\u{0e04}\u{0e33}\u{0e19}\u{0e27}\u{0e13}\u{0e2a}\u{0e39}\u{0e15}\u{0e23}")
        .unwrap();
    assert_eq!(thai.total, 1);
    assert!(thai.hits[0]
        .snippet
        .contains("\u{0e2a}\u{0e39}\u{0e15}\u{0e23}"));

    let missing = kb.search("nonexistentword").unwrap();
    assert_eq!(missing.total, 0);

    let page = kb
        .search_query(
            &knowledge::SearchQuery::new("tag:research")
                .with_limit(1)
                .with_offset(1),
        )
        .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.hits.len(), 1);

    let quoted_filter = parse_query("tag:\"deep work\" cat:prompt");
    assert_eq!(quoted_filter.tags, vec!["deep-work"]);
    assert_eq!(quoted_filter.categories, vec![Category::Prompt]);
    assert_eq!(kb.search("tag:\"deep work\"").unwrap().total, 0);

    let parsed = parse_query("category:agent \"research agent\" -draft tag:research status:active");
    assert_eq!(parsed.categories, vec![Category::Agent]);
    assert_eq!(parsed.phrases, vec!["research agent"]);
    assert_eq!(parsed.exclude, vec!["draft"]);
    assert_eq!(parsed.tags, vec!["research"]);
    assert_eq!(parsed.statuses, vec![Status::Active]);
    assert!(parsed.has_text());
}

#[test]
fn backlinks_and_unresolved_links_are_resolved() {
    let dir = TempDir::new("links");
    let kb = KnowledgeBase::open(dir.path()).unwrap();
    let target = sample_note(
        Category::Skill,
        "Curation",
        "curation",
        "# Curation\n\nDo the work.\n",
    );
    kb.put(&target).unwrap();
    let source_wiki = sample_note(
        Category::Prompt,
        "Writer",
        "writer",
        "# Writer\n\nSee [[skills/curation]] and [[missing/note]].\n",
    );
    kb.put(&source_wiki).unwrap();
    let source_md = sample_note(
        Category::Agent,
        "Router",
        "router",
        "# Router\n\nUse [curation](../skills/curation.md) and [site](https://example.com).\n",
    );
    kb.put(&source_md).unwrap();

    let backlinks = kb
        .backlinks(&knowledge::NoteId::new(Category::Skill, "curation"))
        .unwrap();
    assert_eq!(backlinks.len(), 2);
    assert_eq!(backlinks[0].id.to_string(), "agents/router");
    assert_eq!(backlinks[1].id.to_string(), "prompts/writer");

    let unresolved = kb.unresolved_links().unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].1, "missing/note");
}

#[test]
fn import_dir_recurses_infers_categories_and_renames_collisions() {
    let dir = TempDir::new("import");
    let source = dir.path().join("source");
    fs::create_dir_all(source.join("prompts/nested")).unwrap();
    fs::create_dir_all(source.join("misc")).unwrap();
    fs::write(
        source.join("prompts/nested/first.md"),
        "---\ntitle: First Imported\n---\n\n# First\n\nDetailed body content here.\n",
    )
    .unwrap();
    let kb = KnowledgeBase::open(dir.path().join("brain")).unwrap();
    kb.put(&sample_note(
        Category::Prompt,
        "Existing",
        "first",
        "# Existing\n\nExisting content so import must rename.\n",
    ))
    .unwrap();
    fs::write(
        source.join("misc/hinted.md"),
        "---\ntitle: Hinted\ncategory: tool\ndescription: \"A tool from misc\"\ntags: [tool]\n---\n# Hinted\n\nTool spec with enough content to be detailed.\n",
    )
    .unwrap();
    fs::write(
        source.join("misc/unknown.md"),
        "# Unknown\n\nNo category anywhere.\n",
    )
    .unwrap();
    fs::write(source.join("notes.txt"), "ignored").unwrap();

    let report = kb.import_dir(&source, None).unwrap();
    assert_eq!(report.imported_count(), 2);
    assert_eq!(report.skipped_count(), 1);
    assert!(kb.exists(Category::Prompt, "first-2").unwrap());
    let hinted = kb.get(Category::Tool, "hinted").unwrap();
    assert_eq!(hinted.title(), "Hinted");
    assert_eq!(hinted.category, Category::Tool);

    let explicit = kb
        .import_dir(source.join("misc"), Some(Category::Skill))
        .unwrap();
    assert!(explicit.imported_count() >= 2);
    assert!(kb
        .list(Category::Skill)
        .unwrap()
        .iter()
        .any(|n| n.id.slug.starts_with("hinted")));
}

#[test]
fn stats_and_validate_all_report_well_formed_base() {
    let dir = TempDir::new("stats");
    let kb = KnowledgeBase::open(dir.path()).unwrap();
    install_defaults(&kb, false).unwrap();
    install_defaults(&kb, false).unwrap();

    let stats = kb.stats().unwrap();
    assert_eq!(stats.total_notes, embedded_notes().len());
    assert_eq!(stats.per_category[&Category::Prompt], 3);
    assert_eq!(stats.per_category[&Category::Agent], 2);
    assert_eq!(stats.per_category[&Category::Skill], 2);
    assert_eq!(stats.per_category[&Category::Tool], 2);
    assert!(stats.total_chars > 10_000);
    assert!(stats.tags.contains_key("research"));

    let issues = kb.validate_all().unwrap();
    let errors: Vec<_> = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    assert!(
        issues.is_empty(),
        "starter notes should have no warnings: {issues:?}"
    );

    // Corrupt a file to verify parse errors are captured.
    let bad_path = kb.category_dir(Category::Prompt).join("broken.md");
    fs::write(&bad_path, "---\ntitle: [broken\n---\nbody").unwrap();
    let issues = kb.validate_all().unwrap();
    assert!(issues
        .iter()
        .any(|i| i.severity == Severity::Error && i.path.as_deref() == Some(bad_path.as_path())));
    assert!(kb.list(Category::Prompt).is_err());
}

#[test]
fn embedded_starter_library_is_detailed_and_valid() {
    let notes = embedded_notes();
    assert!(notes.len() >= 8);
    for category in Category::all() {
        assert!(notes.iter().any(|n| n.category == *category));
        assert!(template_for(*category).contains("# {{title}}"));
    }
    for embedded in notes {
        let note = Note::parse(embedded.category, embedded.slug, embedded.markdown)
            .unwrap_or_else(|e| panic!("{}: {e}", embedded.slug));
        assert!(!note.title().is_empty(), "{} has no title", embedded.slug);
        assert!(
            note.frontmatter.description.is_some(),
            "{} missing description",
            embedded.slug
        );
        assert!(!note.tags().is_empty(), "{} missing tags", embedded.slug);
        assert!(
            note.body.chars().count() > 1000,
            "{} is too short",
            embedded.slug
        );
        assert!(
            note.outline().len() >= 4,
            "{} needs structured headings",
            embedded.slug
        );
        assert!(
            note.validate()
                .iter()
                .all(|i| i.severity != Severity::Error),
            "{} has validation errors",
            embedded.slug
        );
        // Rendering then reparsing must not lose body content.
        let rerendered = note.render();
        let reparsed = Note::parse(note.category, &note.slug, &rerendered).unwrap();
        assert_eq!(reparsed.body, note.body, "{} body changed", embedded.slug);
    }
}

#[test]
fn templates_parse_and_install_defaults_overwrite_option() {
    let dir = TempDir::new("seed");
    let kb = KnowledgeBase::open(dir.path()).unwrap();
    let first = install_defaults(&kb, false).unwrap();
    assert_eq!(first.written.len(), embedded_notes().len());
    assert!(first.skipped.is_empty());

    let second = install_defaults(&kb, false).unwrap();
    assert!(second.written.is_empty());
    assert_eq!(second.skipped.len(), embedded_notes().len());

    let note = kb.get(Category::Prompt, "deep-research-analyst").unwrap();
    kb.update(Category::Prompt, "deep-research-analyst", |n| {
        n.body.push_str("\nLocal edit.\n");
    })
    .unwrap();
    let third = install_defaults(&kb, false).unwrap();
    assert!(third.written.is_empty());
    assert!(kb
        .get(Category::Prompt, "deep-research-analyst")
        .unwrap()
        .body
        .contains("Local edit."));
    let fourth = install_defaults(&kb, true).unwrap();
    assert_eq!(fourth.written.len(), embedded_notes().len());
    assert!(!kb
        .get(Category::Prompt, "deep-research-analyst")
        .unwrap()
        .body
        .contains("Local edit."));
    let _ = note;
}
