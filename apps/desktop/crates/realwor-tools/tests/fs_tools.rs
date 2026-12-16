mod support;

use std::fs;

use realwor_agent_core::{Tool, ToolError};
use realwor_tools::{
    all_tools, EditFileTool, GitTool, ListDirTool, ReadFileTool, ShellTool, WriteFileTool,
};
use serde_json::json;
use support::*;

#[test]
fn read_file_numbers_lines_and_supports_ranges_and_raw() {
    let ws = TempWorkspace::new("read-basic");
    ws.write("src/notes.txt", "alpha\nbeta\ngamma\ndelta\n");
    let context = ws.context();
    let tool = ReadFileTool::new();

    let numbered = ok(&tool, &context, json!({"path": "src/notes.txt"}));
    assert_eq!(
        numbered,
        "     1\talpha\n     2\tbeta\n     3\tgamma\n     4\tdelta\n"
    );

    let range = ok(
        &tool,
        &context,
        json!({"path": "src/notes.txt", "start_line": 2, "end_line": 3}),
    );
    assert_eq!(range, "     2\tbeta\n     3\tgamma\n");

    let raw_range = ok(
        &tool,
        &context,
        json!({"path": "src/notes.txt", "start_line": 2, "end_line": 3, "raw": true}),
    );
    assert_eq!(raw_range, "beta\ngamma\n");

    let raw_all = ok(
        &tool,
        &context,
        json!({"path": "src/notes.txt", "raw": true}),
    );
    assert_eq!(raw_all, "alpha\nbeta\ngamma\ndelta\n");

    // Absolute paths inside the workspace are accepted.
    let absolute = ws.path("src/notes.txt").to_string_lossy().into_owned();
    let from_absolute = ok(
        &tool,
        &context,
        json!({"path": absolute, "start_line": 1, "end_line": 1}),
    );
    assert_eq!(from_absolute, "     1\talpha\n");

    // A range starting past the end is reported clearly.
    let past_end = ok(
        &tool,
        &context,
        json!({"path": "src/notes.txt", "start_line": 9}),
    );
    assert!(past_end.contains("no lines selected"));
    assert!(past_end.contains("4 line(s)"));

    // An empty file yields empty output in both modes.
    ws.write("empty.txt", "");
    assert_eq!(
        ok(&tool, &context, json!({"path": "empty.txt", "raw": true})),
        ""
    );
    assert_eq!(ok(&tool, &context, json!({"path": "empty.txt"})), "");
}

#[test]
fn read_file_respects_max_bytes_and_marks_truncation() {
    let ws = TempWorkspace::new("read-limit");
    ws.write("text.txt", "alpha\nbeta\ngamma\n");
    let context = ws.context();
    let tool = ReadFileTool::new();

    let raw = ok(
        &tool,
        &context,
        json!({"path": "text.txt", "raw": true, "max_bytes": 5}),
    );
    assert!(raw.starts_with("alpha\n[truncated"));
    assert!(!raw.contains("beta"));
    assert!(raw.contains("max_bytes=5"));

    let numbered = ok(&tool, &context, json!({"path": "text.txt", "max_bytes": 4}));
    assert!(numbered.contains("     1\talph"), "{numbered}");
    assert!(numbered.contains("[truncated"));
    assert!(!numbered.contains("beta"));

    // A byte budget that cuts inside a multi-byte character must not produce
    // invalid UTF-8 or split the character.
    ws.write("unicode.txt", "aé中\n");
    let partial = ok(
        &tool,
        &context,
        json!({"path": "unicode.txt", "raw": true, "max_bytes": 2}),
    );
    assert!(partial.starts_with("a\n[truncated"), "got: {partial:?}");

    // Fitting exactly does not claim truncation.
    let exact = ok(
        &tool,
        &context,
        json!({"path": "text.txt", "raw": true, "max_bytes": 17}),
    );
    assert_eq!(exact, "alpha\nbeta\ngamma\n");
}

#[test]
fn read_file_reports_clear_errors() {
    let ws = TempWorkspace::new("read-errors");
    ws.write("file.txt", "ok\n");
    ws.write_bytes("invalid-utf8.bin", b"abc\xFFdef\n");
    // (Avoid a name like `nul.bin`: it is a reserved device name on Windows.)
    ws.write_bytes("binary.dat", b"abc\0def\n");
    ws.outside_write("secret.txt", "SECRET\n");
    let context = ws.context();
    let tool = ReadFileTool::new();

    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "missing.txt"})),
        ToolError::NotFound(message) if message.contains("missing.txt")
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "."})),
        ToolError::InvalidArguments(_)
    ));
    let invalid = tool_error(&tool, &context, json!({"path": "invalid-utf8.bin"}));
    assert!(matches!(invalid, ToolError::Execution(_)));
    assert!(invalid.to_string().contains("not valid UTF-8"));
    let binary = tool_error(&tool, &context, json!({"path": "binary.dat"}));
    assert!(matches!(binary, ToolError::Execution(_)), "{binary:?}");
    assert!(binary.to_string().contains("binary"));

    let outside = tool_error(&tool, &context, json!({"path": "../outside/secret.txt"}));
    assert!(matches!(outside, ToolError::PermissionDenied(_)));
    assert!(outside.to_string().contains("outside"));
    let outside_absolute = ws.outside.join("secret.txt").to_string_lossy().into_owned();
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": outside_absolute})),
        ToolError::PermissionDenied(_)
    ));

    assert!(matches!(
        tool_error(&tool, &context, json!({})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": 4})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "start_line": 3, "end_line": 2})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "file.txt", "max_bytes": 0})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "unexpected": true})
        ),
        ToolError::InvalidArguments(_)
    ));
}

#[test]
fn write_file_creates_parents_overwrites_and_is_atomicish() {
    let ws = TempWorkspace::new("write-basic");
    let context = ws.context();
    let tool = WriteFileTool::new();

    let message = ok(
        &tool,
        &context,
        json!({"path": "nested/dir/file.txt", "content": "hello\nworld\n"}),
    );
    assert!(message.contains("wrote 12 byte(s)"));
    assert!(message.contains("nested/dir/file.txt"));
    assert_eq!(ws.read("nested/dir/file.txt"), "hello\nworld\n");

    // Overwrite with shorter content: no leftover tail bytes.
    ok(
        &tool,
        &context,
        json!({"path": "nested/dir/file.txt", "content": "x"}),
    );
    assert_eq!(ws.read("nested/dir/file.txt"), "x");

    // The temporary file is renamed away on success.
    let leftovers: Vec<String> = fs::read_dir(ws.path("nested/dir"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".realwor-tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temporary files left behind: {leftovers:?}"
    );

    // Empty content creates an empty file.
    ok(&tool, &context, json!({"path": "empty.txt", "content": ""}));
    assert_eq!(ws.read("empty.txt"), "");

    // Absolute target inside the workspace is allowed.
    let absolute = ws.path("abs-inside.txt").to_string_lossy().into_owned();
    ok(
        &tool,
        &context,
        json!({"path": absolute, "content": "inside"}),
    );
    assert_eq!(ws.read("abs-inside.txt"), "inside");
}

#[test]
fn write_file_rejects_escapes_and_invalid_targets() {
    let ws = TempWorkspace::new("write-errors");
    let context = ws.context();
    let tool = WriteFileTool::new();

    let outside = tool_error(
        &tool,
        &context,
        json!({"path": "../outside/escape.txt", "content": "evil"}),
    );
    assert!(matches!(outside, ToolError::PermissionDenied(_)));
    assert!(!ws.outside.join("escape.txt").exists());

    let absolute_outside = ws
        .outside
        .join("abs-escape.txt")
        .to_string_lossy()
        .into_owned();
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": absolute_outside, "content": "evil"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(!ws.outside.join("abs-escape.txt").exists());

    assert!(matches!(
        tool_error(&tool, &context, json!({"path": ".", "content": "x"})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "", "content": "x"})),
        ToolError::InvalidArguments(_)
    ));
    ws.write("existing-dir/keep.txt", "keep");
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "existing-dir", "content": "x"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert_eq!(ws.read("existing-dir/keep.txt"), "keep");

    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "x.txt", "content": 5})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"path": "x.txt"})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "x.txt", "content": "x", "extra": 1})
        ),
        ToolError::InvalidArguments(_)
    ));
}

#[test]
fn edit_file_replaces_unique_text_and_rejects_ambiguity() {
    let ws = TempWorkspace::new("edit-basic");
    ws.write("file.txt", "hello world\nhello again\n");
    let context = ws.context();
    let tool = EditFileTool::new();

    // Ambiguous match is rejected without changing the file.
    let ambiguous = in_band_error(
        &tool,
        &context,
        json!({"path": "file.txt", "old_string": "hello", "new_string": "hi"}),
    );
    assert!(ambiguous.contains("occurs 2 times"));
    assert_eq!(ws.read("file.txt"), "hello world\nhello again\n");

    // A unique exact replacement.
    let message = ok(
        &tool,
        &context,
        json!({"path": "file.txt", "old_string": "world", "new_string": "there"}),
    );
    assert!(message.contains("replaced 1 occurrence(s)"));
    assert_eq!(ws.read("file.txt"), "hello there\nhello again\n");

    // replace_all replaces every occurrence.
    let message = ok(
        &tool,
        &context,
        json!({"path": "file.txt", "old_string": "hello", "new_string": "hi", "replace_all": true}),
    );
    assert!(message.contains("replaced 2 occurrence(s)"));
    assert_eq!(ws.read("file.txt"), "hi there\nhi again\n");

    let missing = in_band_error(
        &tool,
        &context,
        json!({"path": "file.txt", "old_string": "absent", "new_string": "x"}),
    );
    assert!(missing.contains("not found"));
    assert_eq!(ws.read("file.txt"), "hi there\nhi again\n");

    // Multi-line and Unicode replacements.
    ws.write("multi.txt", "one\ntwo\nthree\n");
    ok(
        &tool,
        &context,
        json!({"path": "multi.txt", "old_string": "one\ntwo", "new_string": "1\n2"}),
    );
    assert_eq!(ws.read("multi.txt"), "1\n2\nthree\n");
    ws.write("unicode.txt", "café\n");
    ok(
        &tool,
        &context,
        json!({"path": "unicode.txt", "old_string": "café", "new_string": "tea"}),
    );
    assert_eq!(ws.read("unicode.txt"), "tea\n");

    // A UTF-8 BOM is preserved.
    ws.write_bytes("bom.txt", b"\xEF\xBB\xBFa\n");
    ok(
        &tool,
        &context,
        json!({"path": "bom.txt", "old_string": "a", "new_string": "b"}),
    );
    assert_eq!(fs::read(ws.path("bom.txt")).unwrap(), b"\xEF\xBB\xBFb\n");
}

#[test]
fn edit_file_argument_and_path_errors() {
    let ws = TempWorkspace::new("edit-errors");
    ws.write("file.txt", "abc\n");
    let context = ws.context();
    let tool = EditFileTool::new();

    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "old_string": "", "new_string": "x"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "old_string": "abc", "new_string": "abc"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "missing.txt", "old_string": "a", "new_string": "b"})
        ),
        ToolError::NotFound(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": ".", "old_string": "a", "new_string": "b"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "../outside/file.txt", "old_string": "a", "new_string": "b"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "old_string": "a", "new_string": "b", "replace_all": "yes"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"path": "file.txt", "old_string": "a", "new_string": "b", "unknown": 1})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert_eq!(ws.read("file.txt"), "abc\n");
}

#[test]
fn directory_links_cannot_escape_the_workspace() {
    let ws = TempWorkspace::new("link-dir");
    ws.write("inside.txt", "inside\n");
    ws.outside_write("secret.txt", "SECRET\n");
    let link = ws.path("escape");
    if let Err(error) = try_link_dir(&link, &ws.outside) {
        eprintln!("skipping directory-link escape test: {error}");
        return;
    }
    let context = ws.context();

    // read_file
    assert!(matches!(
        tool_error(
            &ReadFileTool::new(),
            &context,
            json!({"path": "escape/secret.txt"})
        ),
        ToolError::PermissionDenied(_)
    ));
    // write_file
    assert!(matches!(
        tool_error(
            &WriteFileTool::new(),
            &context,
            json!({"path": "escape/evil.txt", "content": "evil"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(!ws.outside.join("evil.txt").exists());
    // edit_file
    assert!(matches!(
        tool_error(
            &EditFileTool::new(),
            &context,
            json!({"path": "escape/secret.txt", "old_string": "SECRET", "new_string": "PWNED"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert_eq!(
        fs::read_to_string(ws.outside.join("secret.txt")).unwrap(),
        "SECRET\n"
    );
    // shell cwd
    assert!(matches!(
        tool_error(
            &ShellTool::new(),
            &context,
            json!({"command": "does-not-run", "args": [], "cwd": "escape"})
        ),
        ToolError::PermissionDenied(_)
    ));
    // git path
    assert!(matches!(
        tool_error(
            &GitTool::new(),
            &context,
            json!({"command": "status", "path": "escape/secret.txt"})
        ),
        ToolError::PermissionDenied(_)
    ));
    // list_dir shows the link but does not descend into it.
    let listed = ok(
        &ListDirTool::new(),
        &context,
        json!({"path": ".", "recursive": true}),
    );
    assert!(listed.contains("escape@"), "listing: {listed}");
    assert!(!listed.contains("secret.txt"), "listing: {listed}");
}

#[cfg(windows)]
#[test]
fn windows_junction_cannot_escape_the_workspace() {
    use realwor_tools::{GlobTool, GrepTool};

    let ws = TempWorkspace::new("junction");
    ws.write("inside.txt", "inside needle\n");
    ws.outside_write("secret.txt", "SECRET needle\n");
    let junction = ws.path("junction");
    if let Err(error) = try_create_junction(&junction, &ws.outside) {
        eprintln!("skipping junction test: {error}");
        return;
    }
    assert!(fs::symlink_metadata(&junction).is_ok());
    let context = ws.context();

    assert!(matches!(
        tool_error(
            &ReadFileTool::new(),
            &context,
            json!({"path": "junction/secret.txt"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(
            &WriteFileTool::new(),
            &context,
            json!({"path": "junction/evil.txt", "content": "evil"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(!ws.outside.join("evil.txt").exists());
    assert!(matches!(
        tool_error(
            &EditFileTool::new(),
            &context,
            json!({"path": "junction/secret.txt", "old_string": "SECRET", "new_string": "PWNED"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert_eq!(
        fs::read_to_string(ws.outside.join("secret.txt")).unwrap(),
        "SECRET needle\n"
    );
    assert!(matches!(
        tool_error(
            &ShellTool::new(),
            &context,
            json!({"command": "does-not-run", "args": [], "cwd": "junction"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(
            &GitTool::new(),
            &context,
            json!({"command": "status", "path": "junction/secret.txt"})
        ),
        ToolError::PermissionDenied(_)
    ));

    let listed = ok(
        &ListDirTool::new(),
        &context,
        json!({"path": ".", "recursive": true}),
    );
    assert!(listed.contains("junction@"), "{listed}");
    assert!(!listed.contains("secret.txt"), "{listed}");

    let globbed = ok(&GlobTool::new(), &context, json!({"pattern": "**/*.txt"}));
    assert!(globbed.contains("inside.txt"), "{globbed}");
    assert!(!globbed.contains("secret.txt"), "{globbed}");

    let found = ok(&GrepTool::new(), &context, json!({"pattern": "needle"}));
    assert!(found.contains("inside.txt:1: inside needle"), "{found}");
    assert!(!found.contains("secret.txt"), "{found}");
    assert_eq!(
        ok(&GrepTool::new(), &context, json!({"pattern": "SECRET"})),
        "(no matches)"
    );
}

#[test]
fn file_links_and_dangling_links_cannot_escape_the_workspace() {
    let ws = TempWorkspace::new("link-file");
    ws.write("inside.txt", "inside\n");
    ws.outside_write("secret.txt", "SECRET\n");
    let context = ws.context();
    let mut tested = false;

    // Symlink to an existing file outside the workspace.
    let link = ws.path("escape.txt");
    if try_link_file(&link, &ws.outside.join("secret.txt")).is_ok() {
        tested = true;
        assert!(matches!(
            tool_error(
                &ReadFileTool::new(),
                &context,
                json!({"path": "escape.txt"})
            ),
            ToolError::PermissionDenied(_)
        ));
        assert!(matches!(
            tool_error(
                &WriteFileTool::new(),
                &context,
                json!({"path": "escape.txt", "content": "evil"})
            ),
            ToolError::PermissionDenied(_)
        ));
        assert!(matches!(
            tool_error(
                &EditFileTool::new(),
                &context,
                json!({"path": "escape.txt", "old_string": "SECRET", "new_string": "PWNED"})
            ),
            ToolError::PermissionDenied(_)
        ));
        assert_eq!(
            fs::read_to_string(ws.outside.join("secret.txt")).unwrap(),
            "SECRET\n"
        );
    }

    // Dangling symlink pointing at a nonexistent file outside the workspace:
    // writing through it must not create the outside file.
    let dangling = ws.path("dangling.txt");
    let outside_target = ws.outside.join("new-outside.txt");
    if try_link_file(&dangling, &outside_target).is_ok() {
        tested = true;
        assert!(matches!(
            tool_error(
                &WriteFileTool::new(),
                &context,
                json!({"path": "dangling.txt", "content": "evil"})
            ),
            ToolError::PermissionDenied(_)
        ));
        assert!(!outside_target.exists());
        assert!(matches!(
            tool_error(
                &ReadFileTool::new(),
                &context,
                json!({"path": "dangling.txt"})
            ),
            ToolError::PermissionDenied(_)
        ));
    }

    // A symlink to a file inside the workspace is still usable and writes
    // resolve to the real inside target.
    ws.write("real.txt", "old");
    let inside_link = ws.path("inside-link.txt");
    if try_link_file(&inside_link, &ws.path("real.txt")).is_ok() {
        tested = true;
        assert_eq!(
            ok(
                &ReadFileTool::new(),
                &context,
                json!({"path": "inside-link.txt", "raw": true})
            ),
            "old"
        );
        ok(
            &WriteFileTool::new(),
            &context,
            json!({"path": "inside-link.txt", "content": "new"}),
        );
        assert_eq!(ws.read("real.txt"), "new");
    }

    if !tested {
        eprintln!("skipping file-link escape test: symlinks could not be created");
    }
}

#[test]
fn every_tool_honors_a_pre_cancelled_context() {
    let ws = TempWorkspace::new("cancelled");
    let context = ws.context();
    context.cancellation.cancel();
    for tool in all_tools() {
        let name = tool.spec().name;
        let result = tool.call(json!({}), &context);
        assert!(
            matches!(result, Err(ToolError::Cancelled)),
            "tool `{name}` did not return Cancelled: {result:?}"
        );
    }
}

#[test]
fn tools_are_object_safe_and_callable_through_the_trait() {
    let ws = TempWorkspace::new("dyn");
    let context = ws.context();
    let tools: Vec<Box<dyn Tool>> = all_tools();
    let mut names = Vec::new();
    for tool in &tools {
        names.push(tool.spec().name.clone());
        let result = tool.call(json!({}), &context);
        if tool.spec().name == "list_dir" {
            let result = result.expect("list_dir should accept no arguments");
            assert!(!result.is_error);
            assert_eq!(result.content, "(empty directory)");
        } else {
            assert!(
                matches!(result, Err(ToolError::InvalidArguments(_))),
                "tool `{}` should reject empty arguments: {result:?}",
                tool.spec().name
            );
        }
    }
    assert_eq!(
        names,
        vec![
            "read_file",
            "write_file",
            "edit_file",
            "list_dir",
            "glob",
            "grep",
            "shell",
            "git"
        ]
    );

    // The concrete tool types work through `&dyn Tool` too.
    let read: &dyn Tool = &ReadFileTool::new();
    ws.write("x.txt", "x\n");
    assert_eq!(
        ok(read, &context, json!({"path": "x.txt", "raw": true})),
        "x\n"
    );
    let write: &dyn Tool = &WriteFileTool::new();
    ok(write, &context, json!({"path": "y.txt", "content": "y"}));
    assert_eq!(ws.read("y.txt"), "y");
    let edit: &dyn Tool = &EditFileTool::new();
    ok(
        edit,
        &context,
        json!({"path": "y.txt", "old_string": "y", "new_string": "z"}),
    );
    assert_eq!(ws.read("y.txt"), "z");
}

#[test]
fn cancelled_context_does_not_modify_files() {
    let ws = TempWorkspace::new("cancel-write");
    ws.write("existing.txt", "original\n");
    let context = ws.context();
    context.cancellation.cancel();
    assert!(matches!(
        WriteFileTool::new().call(
            json!({"path": "existing.txt", "content": "changed"}),
            &context
        ),
        Err(ToolError::Cancelled)
    ));
    assert!(matches!(
        EditFileTool::new().call(
            json!({"path": "existing.txt", "old_string": "original", "new_string": "changed"}),
            &context
        ),
        Err(ToolError::Cancelled)
    ));
    assert_eq!(ws.read("existing.txt"), "original\n");
}
