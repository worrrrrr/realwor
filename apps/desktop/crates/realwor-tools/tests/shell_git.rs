mod support;

use std::process::Command;
use std::time::{Duration, Instant};

use realwor_agent_core::{CancellationToken, Tool, ToolError};
use realwor_tools::{GitTool, ShellTool};
use serde_json::json;
use support::*;

// ---------------------------------------------------------------------------
// Helper "tests"
//
// When this integration-test executable is invoked by the shell/git tests with
// `--exact <name> --nocapture`, the matching helper performs a deterministic
// child-process action. During a normal `cargo test` run these return
// immediately and pass. Using the test executable itself avoids depending on
// platform-specific commands or timing utilities.
// ---------------------------------------------------------------------------

fn invoked_for_helper(name: &str) -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    args.iter().any(|arg| arg == "--exact")
        && args.iter().any(|arg| arg == "--nocapture")
        && args.iter().any(|arg| arg == name)
}

fn helper_args(name: &str) -> serde_json::Value {
    json!(["--exact", name, "--nocapture"])
}

#[test]
fn helper_emit_output() {
    if !invoked_for_helper("helper_emit_output") {
        return;
    }
    use std::io::Write;
    println!("helper-out");
    eprintln!("helper-err");
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(3);
}

#[test]
fn helper_large_output() {
    if !invoked_for_helper("helper_large_output") {
        return;
    }
    use std::io::Write;
    let chunk = "x".repeat(4096);
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    for _ in 0..64 {
        lock.write_all(chunk.as_bytes()).unwrap();
    }
    lock.write_all(b"\n").unwrap();
    lock.flush().unwrap();
}

#[test]
fn helper_sleep() {
    if !invoked_for_helper("helper_sleep") {
        return;
    }
    std::thread::sleep(Duration::from_secs(30));
}

// ---------------------------------------------------------------------------
// shell
// ---------------------------------------------------------------------------

#[test]
fn shell_reports_exit_code_stdout_and_stderr() {
    let ws = TempWorkspace::new("shell-io");
    let context = ws.context();
    let tool = ShellTool::new();
    let exe = current_test_exe();

    // Non-zero exit with both streams populated.
    let content = in_band_error(
        &tool,
        &context,
        json!({
            "command": exe,
            "args": helper_args("helper_emit_output"),
            "timeout_secs": 20
        }),
    );
    assert!(content.contains("exit_code: 3"), "{content}");
    assert!(content.contains("stdout:\n"), "{content}");
    assert!(content.contains("helper-out"), "{content}");
    assert!(content.contains("stderr:\n"), "{content}");
    assert!(content.contains("helper-err"), "{content}");

    // Zero exit through a direct command on each platform.
    #[cfg(windows)]
    let success_args = json!({"command": "cmd", "args": ["/C", "echo", "direct-ok"]});
    #[cfg(not(windows))]
    let success_args = json!({"command": "sh", "args": ["-c", "printf direct-ok"]});
    let success = ok(&tool, &context, success_args);
    assert!(success.contains("exit_code: 0"), "{success}");
    assert!(success.contains("direct-ok"), "{success}");
}

#[test]
fn shell_direct_mode_keeps_arguments_intact() {
    let ws = TempWorkspace::new("shell-args");
    let context = ws.context();
    let tool = ShellTool::new();

    #[cfg(not(windows))]
    {
        let content = ok(
            &tool,
            &context,
            json!({
                "command": "printf",
                "args": ["%s|%s", "a b", "c; echo injected"]
            }),
        );
        assert!(
            content.contains("stdout:\na b|c; echo injected\n"),
            "{content}"
        );
        assert!(!content.contains("injected\n"), "{content}");
    }
    #[cfg(windows)]
    {
        let content = ok(
            &tool,
            &context,
            json!({
                "command": "cmd",
                "args": ["/C", "echo", "a b; c"]
            }),
        );
        assert!(content.contains("a b; c"), "{content}");
    }

    // A shell cannot be combined with explicit args (except auto/none).
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "args": ["x"], "shell": "powershell"})
        ),
        ToolError::InvalidArguments(_)
    ));
}

#[test]
fn shell_mode_uses_the_platform_shell() {
    let ws = TempWorkspace::new("shell-mode");
    let context = ws.context();
    let tool = ShellTool::new();

    #[cfg(not(windows))]
    {
        let auto = ok(&tool, &context, json!({"command": "printf 'auto-%s' ok"}));
        assert!(auto.contains("auto-ok"), "{auto}");
        let sh = ok(
            &tool,
            &context,
            json!({"command": "printf 'sh-%s' ok", "shell": "sh"}),
        );
        assert!(sh.contains("sh-ok"), "{sh}");

        assert!(matches!(
            tool_error(
                &tool,
                &context,
                json!({"command": "echo hi", "shell": "cmd"})
            ),
            ToolError::InvalidArguments(_)
        ));
        assert!(matches!(
            tool_error(
                &tool,
                &context,
                json!({"command": "echo hi", "shell": "powershell"})
            ),
            ToolError::InvalidArguments(_)
        ));
    }
    #[cfg(windows)]
    {
        let auto = ok(&tool, &context, json!({"command": "echo auto-ok"}));
        assert!(auto.contains("auto-ok"), "{auto}");
        let cmd = ok(
            &tool,
            &context,
            json!({"command": "echo cmd-ok", "shell": "cmd"}),
        );
        assert!(cmd.contains("cmd-ok"), "{cmd}");
        let powershell = ok(
            &tool,
            &context,
            json!({"command": "Write-Output 'ps-ok'", "shell": "powershell"}),
        );
        assert!(powershell.contains("ps-ok"), "{powershell}");

        assert!(matches!(
            tool_error(
                &tool,
                &context,
                json!({"command": "echo hi", "shell": "sh"})
            ),
            ToolError::InvalidArguments(_)
        ));
        assert!(matches!(
            tool_error(
                &tool,
                &context,
                json!({"command": "echo hi", "shell": "bash"})
            ),
            ToolError::InvalidArguments(_)
        ));
    }
}

#[test]
fn shell_cwd_is_honored_and_confined() {
    let ws = TempWorkspace::new("shell-cwd");
    ws.write("sub/file.txt", "x");
    ws.outside_write("secret.txt", "s");
    let context = ws.context();
    let tool = ShellTool::new();

    #[cfg(windows)]
    let cwd_cmd = json!({"command": "cd", "cwd": "sub"});
    #[cfg(not(windows))]
    let cwd_cmd = json!({"command": "pwd", "cwd": "sub"});
    let content = ok(&tool, &context, cwd_cmd);
    let expected_dir = ws.path("sub").to_string_lossy().into_owned();
    assert!(content.contains(&expected_dir), "{content}");

    // An absolute cwd inside the workspace is accepted too.
    #[cfg(windows)]
    let absolute_cmd = json!({"command": "cd", "cwd": ws.path("sub").to_string_lossy()});
    #[cfg(not(windows))]
    let absolute_cmd = json!({"command": "pwd", "cwd": ws.path("sub").to_string_lossy()});
    let absolute = ok(&tool, &context, absolute_cmd);
    assert!(absolute.contains(&expected_dir), "{absolute}");

    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "pwd", "cwd": "../outside"})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "pwd", "cwd": ws.outside.to_string_lossy()})
        ),
        ToolError::PermissionDenied(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "pwd", "cwd": "sub/file.txt"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"command": "pwd", "cwd": "missing"})),
        ToolError::NotFound(_)
    ));
}

#[test]
fn shell_times_out_and_kills_the_process() {
    let ws = TempWorkspace::new("shell-timeout");
    let context = ws.context();
    let exe = current_test_exe();
    let started = Instant::now();
    let content = in_band_error(
        &ShellTool::new(),
        &context,
        json!({
            "command": exe,
            "args": helper_args("helper_sleep"),
            "timeout_secs": 1,
            "max_output_bytes": 4096
        }),
    );
    let elapsed = started.elapsed();
    assert!(content.contains("timed out after 1s"), "{content}");
    assert!(content.contains("exit_code:"), "{content}");
    assert!(
        elapsed < Duration::from_secs(10),
        "timeout took {elapsed:?}"
    );
}

#[test]
fn shell_output_is_bounded() {
    let ws = TempWorkspace::new("shell-output-limit");
    let context = ws.context();
    let exe = current_test_exe();
    let content = ok(
        &ShellTool::new(),
        &context,
        json!({
            "command": exe,
            "args": helper_args("helper_large_output"),
            "timeout_secs": 20,
            "max_output_bytes": 2048
        }),
    );
    assert!(content.contains("exit_code: 0"), "{content}");
    assert!(
        content.contains("[stdout truncated at max_output_bytes]"),
        "{content}"
    );
    assert!(
        content.len() < 4096,
        "captured output should be bounded, got {} bytes",
        content.len()
    );
}

#[test]
fn shell_cancellation_kills_the_process() {
    let ws = TempWorkspace::new("shell-cancel");
    let token = CancellationToken::new();
    let context = ws.context().with_cancellation(token.clone());
    let exe = current_test_exe();
    let args = helper_args("helper_sleep");
    let started = Instant::now();
    let handle = std::thread::spawn(move || {
        let result = ShellTool::new().call(
            json!({
                "command": exe,
                "args": args,
                "timeout_secs": 30
            }),
            &context,
        );
        (result, started.elapsed())
    });
    std::thread::sleep(Duration::from_millis(500));
    token.cancel();
    let (result, elapsed) = handle.join().unwrap();
    assert!(
        matches!(result, Err(ToolError::Cancelled)),
        "expected Cancelled, got {result:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "cancellation took {elapsed:?}"
    );
}

#[test]
fn shell_rejects_bad_arguments_and_missing_programs() {
    let ws = TempWorkspace::new("shell-errors");
    let context = ws.context();
    let tool = ShellTool::new();

    assert!(matches!(
        tool_error(&tool, &context, json!({})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"command": "   "})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"command": "echo", "args": [1]})),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "shell": "bogus"})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "timeout_secs": 0})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "timeout_secs": 3601})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "max_output_bytes": 0})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "echo", "max_output_bytes": 1048577})
        ),
        ToolError::InvalidArguments(_)
    ));
    assert!(matches!(
        tool_error(&tool, &context, json!({"command": "echo", "unknown": 1})),
        ToolError::InvalidArguments(_)
    ));

    let missing = in_band_error(
        &tool,
        &context,
        json!({"command": "realwor-definitely-missing-program-xyz", "args": []}),
    );
    assert!(missing.contains("failed to start program"), "{missing}");
    assert!(missing.contains("not found"), "{missing}");
}

// ---------------------------------------------------------------------------
// git
// ---------------------------------------------------------------------------

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn git_run(ws: &TempWorkspace, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(&ws.workspace)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("failed to run git")
}

fn git_ok(ws: &TempWorkspace, args: &[&str]) {
    let output = git_run(ws, args);
    assert!(
        output.status.success(),
        "git {:?} failed with {}\nstdout: {}\nstderr: {}",
        args,
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_test_repo(ws: &TempWorkspace) {
    git_ok(ws, &["init", "-q"]);
    git_ok(ws, &["config", "user.name", "Realwor Test"]);
    git_ok(ws, &["config", "user.email", "realwor@example.invalid"]);
    git_ok(ws, &["config", "commit.gpgsign", "false"]);
    git_ok(ws, &["config", "core.autocrlf", "false"]);
}

#[test]
fn git_tool_runs_read_only_status_diff_and_log() {
    if !git_available() {
        eprintln!("skipping git test: git executable is not available");
        return;
    }
    let ws = TempWorkspace::new("git-repo");
    init_test_repo(&ws);
    ws.write("tracked.txt", "one\n");
    git_ok(&ws, &["add", "tracked.txt"]);
    git_ok(&ws, &["commit", "-q", "-m", "initial commit"]);
    ws.write("tracked.txt", "one\ntwo\n");
    git_ok(&ws, &["add", "tracked.txt"]);
    git_ok(&ws, &["commit", "-q", "-m", "second commit"]);
    ws.write("tracked.txt", "one\ntwo\nthree\n");
    ws.write("untracked.txt", "new\n");

    let context = ws.context();
    let tool = GitTool::new();

    // status over the whole workspace
    let status = ok(&tool, &context, json!({"command": "status"}));
    assert!(status.contains("exit_code: 0"), "{status}");
    assert!(status.contains("## "), "{status}");
    assert!(status.contains("tracked.txt"), "{status}");
    assert!(status.contains("untracked.txt"), "{status}");

    // status restricted to one path
    let restricted = ok(
        &tool,
        &context,
        json!({"command": "status", "path": "tracked.txt"}),
    );
    assert!(restricted.contains("tracked.txt"), "{restricted}");
    assert!(!restricted.contains("untracked.txt"), "{restricted}");

    // path "." must still work as a pathspec
    let dot = ok(&tool, &context, json!({"command": "status", "path": "."}));
    assert!(dot.contains("tracked.txt"), "{dot}");
    assert!(dot.contains("untracked.txt"), "{dot}");

    // unstaged diff
    let diff = ok(&tool, &context, json!({"command": "diff"}));
    assert!(diff.contains("tracked.txt"), "{diff}");
    assert!(diff.contains("+three"), "{diff}");
    assert!(!diff.contains("untracked.txt"), "{diff}");
    let file_diff = ok(
        &tool,
        &context,
        json!({"command": "diff", "path": "tracked.txt"}),
    );
    assert!(file_diff.contains("+three"), "{file_diff}");

    // staged diff shows the same change, and the unstaged diff becomes empty
    git_ok(&ws, &["add", "tracked.txt"]);
    let staged = ok(&tool, &context, json!({"command": "diff", "staged": true}));
    assert!(staged.contains("+three"), "{staged}");
    let unstaged_after_stage = ok(&tool, &context, json!({"command": "diff"}));
    assert!(
        !unstaged_after_stage.contains("+three"),
        "{unstaged_after_stage}"
    );

    // log
    let log = ok(&tool, &context, json!({"command": "log"}));
    assert!(log.contains("initial commit"), "{log}");
    assert!(log.contains("second commit"), "{log}");
    let log_one = ok(&tool, &context, json!({"command": "log", "max_count": 1}));
    assert!(log_one.contains("second commit"), "{log_one}");
    assert!(!log_one.contains("initial commit"), "{log_one}");
    let log_path = ok(
        &tool,
        &context,
        json!({"command": "log", "path": "tracked.txt"}),
    );
    assert!(log_path.contains("second commit"), "{log_path}");
}

#[test]
fn git_tool_missing_git_is_an_explained_error_result() {
    let ws = TempWorkspace::new("git-missing");
    let context = ws.context();
    let tool = GitTool::with_program("realwor-missing-git-program-xyz");
    let content = in_band_error(&tool, &context, json!({"command": "status"}));
    assert!(content.contains("git is not available"), "{content}");
    assert!(content.contains("was not found"), "{content}");
}

#[test]
fn git_tool_reports_git_failures_in_band() {
    if !git_available() {
        eprintln!("skipping git test: git executable is not available");
        return;
    }
    let ws = TempWorkspace::new("git-empty");
    init_test_repo(&ws);
    // A fresh repository without commits makes `git log` fail with a non-zero
    // exit code. The tool must return that failure in-band, with stderr.
    let content = in_band_error(&GitTool::new(), &ws.context(), json!({"command": "log"}));
    assert!(content.contains("exit_code: 128"), "{content}");
    assert!(content.contains("stderr:"), "{content}");
    assert!(content.contains("fatal"), "{content}");
}

#[test]
fn git_tool_rejects_mutating_or_malformed_commands() {
    let ws = TempWorkspace::new("git-errors");
    let context = ws.context();
    let tool = GitTool::new();

    // Only the three fixed read-only commands are accepted.
    for command in ["commit", "push", "reset", "checkout", "clean", "STATUS"] {
        assert!(
            matches!(
                tool_error(&tool, &context, json!({"command": command})),
                ToolError::InvalidArguments(_)
            ),
            "command `{command}` should be rejected"
        );
    }
    for bad in [
        json!({}),
        json!({"command": "status", "staged": true}),
        json!({"command": "log", "staged": true}),
        json!({"command": "status", "max_count": 1}),
        json!({"command": "log", "max_count": 0}),
        json!({"command": "log", "max_count": 201}),
        json!({"command": "status", "timeout_secs": 0}),
        json!({"command": "status", "max_output_bytes": 0}),
        json!({"command": "status", "extra": true}),
        json!({"command": "status", "path": 7}),
    ] {
        assert!(
            matches!(
                tool_error(&tool, &context, bad.clone()),
                ToolError::InvalidArguments(_)
            ),
            "arguments should be rejected: {bad}"
        );
    }
    assert!(matches!(
        tool_error(
            &tool,
            &context,
            json!({"command": "status", "path": "../outside"})
        ),
        ToolError::PermissionDenied(_)
    ));
}
