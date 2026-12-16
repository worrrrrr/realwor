mod support;

use std::collections::BTreeSet;
use std::fs;

use realwor_agent_core::ToolError;
use realwor_tools::{GlobTool, GrepTool, ListDirTool};
use serde_json::json;
use support::*;

fn lines_set(content: &str) -> BTreeSet<String> {
    content
        .lines()
        .filter(|line| !line.starts_with('['))
        .map(str::to_owned)
        .collect()
}

#[test]
fn list_dir_is_sorted_recursive_and_bounded() {
    let ws = TempWorkspace::new("list");
    ws.write("a.txt", "a");
    ws.write("b.rs", "b");
    ws.write("src/main.rs", "m");
    ws.write("src/nested/deep.txt", "d");
    ws.write(".hidden", "h");
    fs::create_dir_all(ws.path("empty")).unwrap();
    let context = ws.context();
    let tool = ListDirTool::new();

    let flat = ok(&tool, &context, json!({"path": "."}));
    assert_eq!(flat, ".hidden\na.txt\nb.rs\nempty/\nsrc/");

    let recursive = ok(&tool, &context, json!({"path": ".", "recursive": true}));
    assert_eq!(
        recursive,
        ".hidden\na.txt\nb.rs\nempty/\nsrc/\nsrc/main.rs\nsrc/nested/\nsrc/nested/deep.txt"
    );

    // max_depth = 1 is equivalent to a non-recursive listing.
    let depth_one = ok(
        &tool,
        &context,
        json!({"path": ".", "recursive": true, "max_depth": 1}),
    );
    assert_eq!(depth_one, flat);

    // depth counts levels below the listed directory.
    let depth_two = ok(
        &tool,
        &context,
        json!({"path": ".", "recursive": true, "max_depth": 2}),
    );
    assert!(depth_two.contains("src/nested/"), "{depth_two}");
    assert!(!depth_two.contains("deep.txt"), "{depth_two}");

    // max_entries bounds the number of returned entries and reports truncation.
    let bounded = ok(&tool, &context, json!({"path": ".", "max_entries": 2}));
    let non_footer: Vec<&str> = bounded
        .lines()
        .filter(|line| !line.starts_with('['))
        .collect();
    assert_eq!(non_footer, vec![".hidden", "a.txt"]);
    assert!(bounded.contains("[truncated"));

    // Listing a subdirectory still reports workspace-relative paths.
    let sub = ok(&tool, &context, json!({"path": "src"}));
    assert_eq!(sub, "src/main.rs\nsrc/nested/");
    assert_eq!(
        ok(&tool, &context, json!({"path": "empty"})),
        "(empty directory)"
    );

    // A trailing slash and an absolute inside path work.
    let absolute = ws.path("src").to_string_lossy().into_owned();
    assert_eq!(
        ok(&tool, &context, json!({"path": format!("{absolute}/")})),
        "src/main.rs\nsrc/nested/"
    );
}

#[test]
fn list_dir_rejects_bad_arguments_and_escapes() {
    let ws = TempWorkspace::new("list-errors");
    ws.write("file.txt", "x");
    ws.outside_write("secret.txt", "s");
    let context = ws.context();
    let tool = ListDirTool::new();

    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "file.txt"})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "missing"})),
        ToolError::NotFound(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "../outside"})),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "max_depth": 0})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "max_depth": 21})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "max_entries": 0})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "max_entries": 5001})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "recursive": "yes"})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "unknown": 1})),
        ToolError::InvalidArguments(_)
    ));
}

fn glob_workspace() -> TempWorkspace {
    let ws = TempWorkspace::new("glob");
    ws.write("lib.rs", "");
    ws.write("main.rs", "");
    ws.write("readme.md", "");
    ws.write("src/a.rs", "");
    ws.write("src/b.txt", "");
    ws.write("src/deep/c.rs", "");
    ws.write("src/deep/notes.md", "");
    ws.write("tests/t.rs", "");
    ws
}

#[test]
fn glob_matches_expected_files() {
    let ws = glob_workspace();
    let context = ws.context();
    let tool = GlobTool::new();
    let strings = |values: &[&str]| -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    };

    let recursive = ok(&tool, &context, json!({"pattern": "**/*.rs"}));
    assert_eq!(
        lines_set(&recursive),
        strings(&[
            "lib.rs",
            "main.rs",
            "src/a.rs",
            "src/deep/c.rs",
            "tests/t.rs"
        ])
    );

    // A pattern without `**` only matches directly in the search root.
    let direct = ok(&tool, &context, json!({"pattern": "*.rs"}));
    assert_eq!(lines_set(&direct), strings(&["lib.rs", "main.rs"]));

    // Patterns are relative to `path`, but results are workspace-relative.
    let in_src = ok(
        &tool,
        &context,
        json!({"pattern": "**/*.rs", "path": "src"}),
    );
    assert_eq!(lines_set(&in_src), strings(&["src/a.rs", "src/deep/c.rs"]));
    let direct_in_src = ok(&tool, &context, json!({"pattern": "*.rs", "path": "src"}));
    assert_eq!(direct_in_src, "src/a.rs");

    assert_eq!(
        ok(&tool, &context, json!({"pattern": "src/*.rs"})),
        "src/a.rs"
    );
    assert_eq!(
        ok(&tool, &context, json!({"pattern": "src/?.rs"})),
        "src/a.rs"
    );
    assert_eq!(
        lines_set(&ok(&tool, &context, json!({"pattern": "src/[ab].*"}))),
        strings(&["src/a.rs", "src/b.txt"])
    );
    assert_eq!(
        lines_set(&ok(&tool, &context, json!({"pattern": "**/*.md"}))),
        strings(&["readme.md", "src/deep/notes.md"])
    );
    assert_eq!(
        lines_set(&ok(&tool, &context, json!({"pattern": "**"}))),
        strings(&[
            "lib.rs",
            "main.rs",
            "readme.md",
            "src/a.rs",
            "src/b.txt",
            "src/deep/c.rs",
            "src/deep/notes.md",
            "tests/t.rs"
        ])
    );
    assert_eq!(
        ok(&tool, &context, json!({"pattern": "**/*.xyz"})),
        "(no matches)"
    );
}

#[test]
fn glob_is_bounded_and_rejects_bad_patterns() {
    let ws = glob_workspace();
    let context = ws.context();
    let tool = GlobTool::new();

    let bounded = ok(
        &tool,
        &context,
        json!({"pattern": "**/*.rs", "max_results": 2}),
    );
    assert!(bounded.contains("[truncated"), "{bounded}");
    let result_lines: Vec<&str> = bounded
        .lines()
        .filter(|line| !line.starts_with('['))
        .collect();
    assert_eq!(result_lines.len(), 2, "{bounded}");

    // The result count exactly at the limit without more matches is not
    // reported as truncated.
    let exact = ok(
        &tool,
        &context,
        json!({"pattern": "*.rs", "max_results": 2}),
    );
    assert!(!exact.contains("[truncated"), "{exact}");

    for bad in [
        json!({"pattern": ""}),
        json!({"pattern": "../*"}),
        json!({"pattern": "src/../*"}),
    ] {
        assert!(
            matches!(
                tool_error(&tool, &context, bad),
                ToolError::InvalidArguments(_)
            ),
            "pattern should be rejected"
        );
    }
    let absolute_pattern = ws.path("**/*.rs").to_string_lossy().into_owned();
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": absolute_pattern})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "**", "max_results": 0})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"pattern": "**", "max_results": 5001})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "**", "path": "main.rs"})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "**", "path": "missing"})),
        ToolError::NotFound(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"pattern": "**", "path": "../outside"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "**", "extra": 1})),
        ToolError::InvalidArguments(_)
    ));
}

fn grep_workspace() -> TempWorkspace {
    let ws = TempWorkspace::new("grep");
    ws.write("src/a.txt", "Hello World\nneedle one\nNeedle two\n");
    ws.write("src/b.rs", "fn needle() {}\n");
    ws.write("src/deep/note.md", "a needle here\n");
    ws.write_bytes("bin.dat", b"needle\0binary\n");
    ws.write_bytes("latin1.txt", b"\xFFneedle\n");
    ws.write(".git/config", "needle in git\n");
    ws
}

#[test]
fn grep_finds_literal_and_regex_matches() {
    let ws = grep_workspace();
    let context = ws.context();
    let tool = GrepTool::new();

    // Case-sensitive literal, recursive. Binary, non-UTF-8 and .git are skipped.
    let found = ok(&tool, &context, json!({"pattern": "needle"}));
    assert_eq!(
        lines_set(&found),
        [
            "src/a.txt:2: needle one",
            "src/b.rs:1: fn needle() {}",
            "src/deep/note.md:1: a needle here"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
    );
    assert!(!found.contains("Needle two"));
    assert!(!found.contains(".git"));
    assert!(!found.contains("bin.dat"));
    assert!(!found.contains("latin1.txt"));

    // Case-insensitive literal.
    let insensitive = ok(
        &tool,
        &context,
        json!({"pattern": "needle", "case_sensitive": false}),
    );
    assert!(
        insensitive.contains("src/a.txt:3: Needle two"),
        "{insensitive}"
    );

    // Pure-Rust regex.
    let regex = ok(
        &tool,
        &context,
        json!({"pattern": "^Needle", "regex": true}),
    );
    assert_eq!(regex, "src/a.txt:3: Needle two");
    let regex_insensitive = ok(
        &tool,
        &context,
        json!({"pattern": "^needle", "regex": true, "case_sensitive": false}),
    );
    assert_eq!(
        lines_set(&regex_insensitive),
        ["src/a.txt:2: needle one", "src/a.txt:3: Needle two"]
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    );

    // Literal mode does not treat `.` as a wildcard.
    assert_eq!(
        ok(&tool, &context, json!({"pattern": "n.e"})),
        "(no matches)"
    );

    // Searching a single file.
    assert_eq!(
        ok(
            &tool,
            &context,
            json!({"pattern": "needle", "path": "src/a.txt"})
        ),
        "src/a.txt:2: needle one"
    );

    // No matches.
    assert_eq!(
        ok(&tool, &context, json!({"pattern": "zzz-not-present"})),
        "(no matches)"
    );
}

#[test]
fn grep_is_bounded_and_handles_bad_arguments() {
    let ws = grep_workspace();
    let context = ws.context();
    let tool = GrepTool::new();

    let bounded = ok(
        &tool,
        &context,
        json!({"pattern": "needle", "max_matches": 1}),
    );
    let matches: Vec<&str> = bounded
        .lines()
        .filter(|line| !line.starts_with('['))
        .collect();
    assert_eq!(matches.len(), 1, "{bounded}");
    assert!(bounded.contains("[truncated"), "{bounded}");

    // Exactly at the limit with no further matches is not truncated.
    let exact = ok(
        &tool,
        &context,
        json!({"pattern": "needle", "path": "src/b.rs", "max_matches": 1}),
    );
    assert!(!exact.contains("[truncated"), "{exact}");
    assert_eq!(exact, "src/b.rs:1: fn needle() {}");

    // Very long matching lines are cut to a bounded snippet.
    let long_line = format!("{}needle\n", "x".repeat(600));
    ws.write("long.txt", &long_line);
    let long = ok(
        &tool,
        &context,
        json!({"pattern": "needle", "path": "long.txt"}),
    );
    assert!(long.contains("..."), "expected ellipsis snippet");
    assert!(
        long.len() < 600,
        "snippet should be bounded, got {} bytes",
        long.len()
    );

    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": ""})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "(", "regex": true})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "x", "max_matches": 0})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"pattern": "x", "max_matches": 2001})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"pattern": "x", "case_sensitive": "no"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "x", "path": "missing"})),
        ToolError::NotFound(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"pattern": "x", "path": "../outside"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"pattern": "x", "extra": 1})),
        ToolError::InvalidArguments(_)
    ));
}

#[test]
fn search_tools_do_not_follow_directory_links() {
    let ws = TempWorkspace::new("search-link");
    ws.write("inside.txt", "inside needle\n");
    ws.outside_write("secret.txt", "SECRET needle\n");
    if let Err(error) = try_link_dir(&ws.path("escape"), &ws.outside) {
        eprintln!("skipping search link test: {error}");
        return;
    }
    let context = ws.context();

    let listed = ok(
        &ListDirTool::new(),
        &context,
        json!({"path": ".", "recursive": true}),
    );
    assert!(listed.contains("escape@"), "{listed}");
    assert!(!listed.contains("secret.txt"), "{listed}");

    let globbed = ok(&GlobTool::new(), &context, json!({"pattern": "**/*.txt"}));
    assert!(globbed.contains("inside.txt"), "{globbed}");
    assert!(!globbed.contains("secret.txt"), "{globbed}");

    let secret = ok(&GrepTool::new(), &context, json!({"pattern": "SECRET"}));
    assert_eq!(secret, "(no matches)");
    let found = ok(&GrepTool::new(), &context, json!({"pattern": "needle"}));
    assert!(found.contains("inside.txt:1: inside needle"), "{found}");
    assert!(!found.contains("secret.txt"), "{found}");
}
