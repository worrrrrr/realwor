use knowledge::{Confidence, Entry, Epistemic};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_realwor")
}

fn run(args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .output()
        .expect("failed to run realwor")
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        output.status.success(),
        "command failed: {args:?}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn failure(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded: {args:?}\nstdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn copy_data_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("knowledge-cli-test-tmp")
        .join(format!(
            "{name}-{}-{nanos}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
    fs::create_dir_all(&dir).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("knowledge")
        .join("data");
    for file in ["entries.tsv", "events.jsonl"] {
        fs::copy(source.join(file), dir.join(file)).unwrap();
    }
    dir
}

fn test_entry(id: &str, title_en: &str) -> Entry {
    Entry {
        id: id.to_string(),
        category: "test".to_string(),
        domain: "applied-tools".to_string(),
        entry_type: "concept".to_string(),
        title_th: format!("ทดสอบ {id}"),
        title_en: title_en.to_string(),
        aliases: vec![title_en.to_lowercase()],
        tags: vec!["cli-test".to_string()],
        summary_th: "สรุป".to_string(),
        summary_en: "Summary".to_string(),
        body_th: "เนื้อหา".to_string(),
        body_en: "Body".to_string(),
        source: "unittest".to_string(),
        epistemic: Epistemic::Empirical,
        confidence: Confidence::Low,
        last_reviewed: "2026-12-16".to_string(),
        related_ids: Vec::new(),
        contradicts: Vec::new(),
        version: 1,
        embedding: None,
    }
}

#[test]
fn knowledge_epistemic_filter_displays_tag() {
    let out = success(&["knowledge", "--epistemic", "empirical", "energy"]);
    assert!(out.contains("empirical-science-research"), "{out}");
    assert!(out.contains("[empirical-science · empirical]"), "{out}");
    assert!(!out.contains("· symbolic"), "{out}");
    let err = failure(&["knowledge", "--epistemic", "mystery", "energy"]);
    assert!(err.contains("invalid epistemic 'mystery'"), "{err}");
}

#[test]
fn knowledge_limit_and_min_score_control_results() {
    let out = success(&["knowledge", "--limit", "5", "--min-score", "0.3", "system"]);
    assert!(out.contains("with score >= 0.3"), "{out}");
    assert!(out.contains("showing 5 of"), "{out}");
    let result_lines = out
        .lines()
        .filter(|line| {
            line.contains("]  ")
                && line
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_digit())
        })
        .count();
    assert_eq!(result_lines, 5, "{out}");
}

#[test]
fn knowledge_thai_query_finds_quantum_entry() {
    let out = success(&["knowledge", "--limit", "3", "ฟิสิกส์ควอนตัม"]);
    assert!(out.contains("1. meta-epistemology-research"), "{out}");
    assert!(out.contains("[meta-epistemology · empirical]"), "{out}");
}

#[test]
fn knowledge_lint_is_clean_on_dataset() {
    let out = success(&["knowledge", "lint"]);
    assert!(out.contains("duplicate candidates: 0"), "{out}");
    assert!(out.contains("contradiction pairs: 0"), "{out}");
    assert!(out.contains("stale entries"), "{out}");
    assert!(out.contains("status: clean"), "{out}");
}

#[test]
fn knowledge_history_shows_audit_events() {
    let out = success(&["knowledge", "history", "empirical-science-research"]);
    assert!(
        out.contains("History for 'empirical-science-research'"),
        "{out}"
    );
    assert!(out.contains("reconcile"), "{out}");
    let err = failure(&["knowledge", "history", "not-a-real-entry"]);
    assert!(err.contains("not found"), "{err}");
}

#[test]
fn knowledge_export_import_roundtrip_is_byte_identical() {
    let dir = copy_data_dir("roundtrip");
    let dir_arg = dir.to_str().unwrap();
    let export_one = dir.join("export1.json");
    let export_two = dir.join("export2.json");
    let export_three = dir.join("export3.json");

    let out = success(&[
        "knowledge",
        "--data-dir",
        dir_arg,
        "export",
        "--format",
        "json",
        "--out",
        export_one.to_str().unwrap(),
    ]);
    assert!(out.contains("Exported 9 entries"), "{out}");
    let first = fs::read(&export_one).unwrap();

    let out = success(&[
        "knowledge",
        "--data-dir",
        dir_arg,
        "import",
        "--format",
        "json",
        "--in",
        export_one.to_str().unwrap(),
    ]);
    assert!(out.contains("mode=merge"), "{out}");
    assert!(out.contains("skipped=9"), "{out}");
    success(&[
        "knowledge",
        "--data-dir",
        dir_arg,
        "export",
        "--format",
        "json",
        "--out",
        export_two.to_str().unwrap(),
    ]);
    assert_eq!(first, fs::read(&export_two).unwrap());

    let out = success(&[
        "knowledge",
        "--data-dir",
        dir_arg,
        "import",
        "--format",
        "json",
        "--in",
        export_one.to_str().unwrap(),
        "--mode",
        "replace",
    ]);
    assert!(out.contains("mode=replace"), "{out}");
    assert!(out.contains("removed=9"), "{out}");
    assert!(out.contains("added=9"), "{out}");
    success(&[
        "knowledge",
        "--data-dir",
        dir_arg,
        "export",
        "--format",
        "json",
        "--out",
        export_three.to_str().unwrap(),
    ]);
    assert_eq!(first, fs::read(&export_three).unwrap());
}

#[test]
fn knowledge_export_tsv_roundtrips() {
    let dir = copy_data_dir("tsv-export");
    let out_file = dir.join("entries.tsv");
    let out = success(&[
        "knowledge",
        "--data-dir",
        dir.to_str().unwrap(),
        "export",
        "--format",
        "tsv",
        "--out",
        out_file.to_str().unwrap(),
    ]);
    assert!(out.contains("(tsv)"), "{out}");
    let text = fs::read_to_string(&out_file).unwrap();
    let entries = knowledge::parse_tsv(&text).unwrap();
    assert_eq!(entries.len(), 9);
    assert!(text.contains('\t'));
}

#[test]
fn knowledge_reconcile_rewrites_events_not_entries() {
    let dir = copy_data_dir("reconcile");
    let entries_path = dir.join("entries.tsv");
    let events_path = dir.join("events.jsonl");
    let entries_before = fs::read(&entries_path).unwrap();
    fs::write(&events_path, "{}\nnot-json\n").unwrap();

    let out = success(&[
        "knowledge",
        "--data-dir",
        dir.to_str().unwrap(),
        "reconcile",
    ]);
    assert!(out.contains("Reconciled events.jsonl"), "{out}");
    assert!(out.contains("1 reconcile event"), "{out}");
    assert_eq!(fs::read(&entries_path).unwrap(), entries_before);
    let log = fs::read_to_string(&events_path).unwrap();
    assert_eq!(log.lines().count(), 1);
    assert!(log.contains("\"op\":\"reconcile\""));
}

#[test]
fn knowledge_import_adds_entry_and_logs_add_event() {
    let dir = copy_data_dir("import-add");
    let entry = test_entry("cli-import-test", "CLI Import Test");
    let json_path = dir.join("new-entry.json");
    fs::write(&json_path, knowledge::entries_to_json(&[entry])).unwrap();
    let out = success(&[
        "knowledge",
        "--data-dir",
        dir.to_str().unwrap(),
        "import",
        "--format",
        "json",
        "--in",
        json_path.to_str().unwrap(),
    ]);
    assert!(out.contains("added=1"), "{out}");
    let entries = fs::read_to_string(dir.join("entries.tsv")).unwrap();
    assert!(entries.contains("cli-import-test"));
    let events = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    assert!(events.contains("\"op\":\"add\""));
    let history = success(&[
        "knowledge",
        "--data-dir",
        dir.to_str().unwrap(),
        "history",
        "cli-import-test",
    ]);
    assert!(history.contains("add"), "{history}");
}

#[test]
fn knowledge_import_rejects_duplicate_title_unless_forced() {
    let dir = copy_data_dir("import-duplicate");
    let mut entry = test_entry("dup-title-test", "Research Synthesis: Empirical Science");
    entry.title_th = "ทดสอบชื่อซ้ำต่างภาษา".to_string();
    entry.aliases = vec!["unique alias for duplicate test".to_string()];
    let json_path = dir.join("dup-entry.json");
    fs::write(&json_path, knowledge::entries_to_json(&[entry])).unwrap();
    let args = [
        "knowledge",
        "--data-dir",
        dir.to_str().unwrap(),
        "import",
        "--format",
        "json",
        "--in",
        json_path.to_str().unwrap(),
    ];
    let err = failure(&args);
    assert!(
        err.contains("duplicate of entry 'empirical-science-research'"),
        "{err}"
    );
    let mut forced = args.to_vec();
    forced.push("--force");
    let out = success(&forced);
    assert!(out.contains("added=1"), "{out}");
}

#[test]
fn knowledge_semantic_falls_back_to_bm25() {
    let output = run(&["knowledge", "--semantic", "--limit", "2", "quantum"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("semantic search is not implemented"),
        "{stderr}"
    );
    assert!(stdout.contains("meta-epistemology-research"), "{stdout}");
}

#[test]
fn knowledge_help_and_argument_errors() {
    let help = success(&["knowledge", "--help"]);
    for needle in [
        "--epistemic",
        "--min-score",
        "history",
        "lint",
        "reconcile",
        "export",
        "import",
        "--semantic",
    ] {
        assert!(help.contains(needle), "missing '{needle}' in help: {help}");
    }
    let err = failure(&["knowledge", "export", "--format", "json"]);
    assert!(err.contains("--out is required"), "{err}");
    let err = failure(&["knowledge", "import", "--format", "json"]);
    assert!(err.contains("--in is required"), "{err}");
    let err = failure(&[
        "knowledge",
        "import",
        "--format",
        "json",
        "--in",
        "x",
        "--mode",
        "bad",
    ]);
    assert!(err.contains("unknown import mode"), "{err}");
}
