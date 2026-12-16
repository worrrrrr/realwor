use knowledge::{Confidence, Entry, Epistemic};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_realwor")
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(binary())
        .args(args)
        .output()
        .expect("failed to run realwor")
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        output.status.success(),
        "command failed: {args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn failure(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded: {args:?}"
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn copy_dir_recursive(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for item in fs::read_dir(source).unwrap() {
        let item = item.unwrap();
        let target = destination.join(item.file_name());
        if item.path().is_dir() {
            copy_dir_recursive(&item.path(), &target);
        } else {
            fs::copy(item.path(), target).unwrap();
        }
    }
}

fn vault_root(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("vault-cli-test-tmp")
        .join(format!(
            "{name}-{}-{nanos}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::SeqCst)
        ));
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("knowledge");
    copy_dir_recursive(&source.join("vault"), &root.join("vault"));
    fs::create_dir_all(root.join("data")).unwrap();
    let events = source.join("data").join("events.jsonl");
    if events.exists() {
        fs::copy(&events, root.join("data").join("events.jsonl")).unwrap();
    }
    root
}

fn test_entry(id: &str, title: &str) -> Entry {
    Entry {
        id: id.to_string(),
        category: "test".to_string(),
        domain: "applied-tools".to_string(),
        entry_type: "concept".to_string(),
        title_th: format!("ทดสอบ {id}"),
        title_en: title.to_string(),
        aliases: vec![title.to_lowercase()],
        tags: vec!["vault-cli-test".to_string()],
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

fn result_line_count(stdout: &str) -> usize {
    stdout
        .lines()
        .filter(|line| {
            line.contains("]  ")
                && line
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_digit())
        })
        .count()
}

#[test]
fn build_creates_index_and_search_auto_rebuilds_after_delete() {
    let root = vault_root("build");
    let root_arg = root.to_str().unwrap();
    let index = root.join("data").join("index.sqlite");
    let stdout = success(&["knowledge", "--data-dir", root_arg, "build"]);
    assert!(
        stdout.contains("Built data/index.sqlite (FTS5) for 9 entries"),
        "{stdout}"
    );
    assert!(index.exists());
    assert!(root.join("data").join("entries.tsv").exists());

    fs::remove_file(&index).unwrap();
    assert!(!index.exists());
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "--limit",
        "3",
        "quantum",
    ]);
    assert!(stdout.contains("meta-epistemology-research"), "{stdout}");
    assert!(index.exists(), "search should auto-rebuild deleted index");
}

#[test]
fn thai_query_limit_is_bounded_and_quantum_is_first() {
    let root = vault_root("thai-precision");
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root.to_str().unwrap(),
        "--limit",
        "5",
        "ฟิสิกส์ควอนตัม",
    ]);
    let count = result_line_count(&stdout);
    assert!(count <= 5, "{stdout}");
    assert!(stdout.contains("1. meta-epistemology-research"), "{stdout}");
}

#[test]
fn domain_and_entry_type_filters_work() {
    let root = vault_root("filters");
    let root_arg = root.to_str().unwrap();
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "--domain",
        "ai-operations",
    ]);
    assert!(
        stdout.contains("Knowledge entries in domain 'ai-operations' (1)"),
        "{stdout}"
    );
    assert!(stdout.contains("ai-operations-research"), "{stdout}");

    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "--entry-type",
        "domain-overview",
    ]);
    assert!(stdout.contains("empirical-science-research"), "{stdout}");
    assert!(stdout.contains("ai-operations-research"), "{stdout}");
    assert!(
        stdout.contains("Knowledge entries of type 'domain-overview' (9)"),
        "{stdout}"
    );

    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "--domain",
        "meta-epistemology",
    ]);
    assert!(stdout.contains("meta-epistemology-research"), "{stdout}");
}

#[test]
fn open_prints_existing_markdown_path() {
    let root = vault_root("open");
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root.to_str().unwrap(),
        "open",
        "meta-epistemology-research",
    ]);
    let path_text = stdout.trim();
    assert!(
        path_text.contains("vault/meta-epistemology/meta-epistemology-research.md"),
        "{path_text}"
    );
    assert!(
        Path::new(path_text).exists(),
        "path does not exist: {path_text}"
    );
    let err = failure(&[
        "knowledge",
        "--data-dir",
        root.to_str().unwrap(),
        "open",
        "not-a-real-entry",
    ]);
    assert!(err.contains("not found"), "{err}");
}

#[test]
fn vault_lint_clean_and_help_lists_vault_commands() {
    let root = vault_root("lint");
    let stdout = success(&["knowledge", "--data-dir", root.to_str().unwrap(), "lint"]);
    assert!(stdout.contains("Knowledge lint — 9 entries"), "{stdout}");
    assert!(stdout.contains("duplicate candidates: 0"), "{stdout}");
    assert!(stdout.contains("invalid domains: 0"), "{stdout}");
    assert!(stdout.contains("invalid entry types: 0"), "{stdout}");
    assert!(
        stdout.contains("symbolic entries lacking a not-empirical note: 0"),
        "{stdout}"
    );
    assert!(stdout.contains("status: clean"), "{stdout}");

    let help = success(&["knowledge", "--help"]);
    for needle in ["build", "open", "--domain", "--entry-type", "vault"] {
        assert!(help.contains(needle), "missing '{needle}' in help: {help}");
    }
}

#[test]
fn vault_import_updates_markdown_export_and_index() {
    let root = vault_root("import");
    let root_arg = root.to_str().unwrap();
    let entry = test_entry("vault-import-entry", "Vault Import Entry");
    let json_path = root.join("new-entry.json");
    fs::write(&json_path, knowledge::entries_to_json(&[entry])).unwrap();
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "import",
        "--format",
        "json",
        "--in",
        json_path.to_str().unwrap(),
    ]);
    assert!(stdout.contains("added=1"), "{stdout}");
    let markdown = root
        .join("vault")
        .join("test")
        .join("vault-import-entry.md");
    assert!(markdown.exists());
    assert!(fs::read_to_string(&markdown)
        .unwrap()
        .contains("Vault Import Entry"));
    assert!(fs::read_to_string(root.join("data").join("entries.tsv"))
        .unwrap()
        .contains("vault-import-entry"));
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "--id",
        "vault-import-entry",
    ]);
    assert!(stdout.contains("Vault Import Entry"), "{stdout}");
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "history",
        "vault-import-entry",
    ]);
    assert!(stdout.contains("add"), "{stdout}");
    let stdout = success(&[
        "knowledge",
        "--data-dir",
        root_arg,
        "export",
        "--format",
        "json",
        "--out",
        root.join("export.json").to_str().unwrap(),
    ]);
    assert!(stdout.contains("Exported 10 entries"), "{stdout}");
    let exported =
        knowledge::parse_entries_json(&fs::read_to_string(root.join("export.json")).unwrap())
            .unwrap();
    assert_eq!(exported.len(), 10);
    assert!(exported
        .iter()
        .any(|entry| entry.id == "vault-import-entry"));
}
