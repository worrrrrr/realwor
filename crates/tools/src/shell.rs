//! Shell command execution with a timeout and bounded output.

use std::process::Command;
use std::time::Duration;

use agent_core::json::Json;
use agent_core::{AppError, Result};

use crate::files::{display_path, resolve_path};
use crate::process::{find_in_path, run_process};
use crate::{optional_str, required_str, Outcome, ToolContext};

const MAX_OUTPUT_PER_STREAM: usize = 32_000;

pub(crate) fn shell(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    if matches!(
        std::env::var("PERSONAL_AGENT_DISABLE_SHELL")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    ) {
        return Err(AppError::tool(
            "shell is disabled by PERSONAL_AGENT_DISABLE_SHELL",
        ));
    }
    let command = required_str(input, "command")?;
    let workdir = match optional_str(input, "workdir") {
        Some(raw) => resolve_path(context, &raw, true)?,
        None => resolve_path(context, ".", true)?,
    };
    if !workdir.is_dir() {
        return Err(AppError::tool(format!(
            "workdir '{}' is not a directory",
            display_path(context, &workdir)
        )));
    }
    let timeout_ms = input
        .get_i64("timeout_ms")
        .map(|value| value.clamp(100, 600_000) as u64)
        .unwrap_or(30_000);
    let shell = input
        .get_str("shell")
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase();
    let candidates = shell_candidates(&shell, command)?;
    let mut last_error = None;
    let mut output = None;
    for (program, args) in candidates {
        let mut command_builder = Command::new(&program);
        command_builder.args(&args).current_dir(&workdir);
        match run_process(
            &mut command_builder,
            Duration::from_millis(timeout_ms),
            MAX_OUTPUT_PER_STREAM,
        ) {
            Ok(result) => {
                output = Some((program, result));
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let Some((program, output)) = output else {
        return Err(last_error.unwrap_or_else(|| {
            AppError::tool(
                "no usable shell was found (try shell: pwsh, powershell, cmd, bash or sh)",
            )
        }));
    };

    let mut content = String::new();
    content.push_str(&format!("$ {command}\n"));
    if output.timed_out {
        content.push_str(&format!(
            "timed out after {timeout_ms} ms (process killed)\n"
        ));
    }
    content.push_str(&format!(
        "exit code: {}\n",
        output
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "none".to_string())
    ));
    content.push_str(&format!(
        "cwd: {}\nshell: {}\n",
        display_path(context, &workdir),
        program
    ));
    if !output.stdout.is_empty() {
        content.push_str("\nstdout:\n");
        content.push_str(&output.stdout);
        if !output.stdout.ends_with('\n') {
            content.push('\n');
        }
        if output.stdout_truncated {
            content.push_str("… stdout truncated\n");
        }
    }
    if !output.stderr.is_empty() {
        content.push_str("\nstderr:\n");
        content.push_str(&output.stderr);
        if !output.stderr.ends_with('\n') {
            content.push('\n');
        }
        if output.stderr_truncated {
            content.push_str("… stderr truncated\n");
        }
    }
    if output.stdout.is_empty() && output.stderr.is_empty() {
        content.push_str("\n(no output)\n");
    }
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("command", Json::from(command)),
            ("cwd", Json::from(display_path(context, &workdir))),
            ("shell", Json::from(program)),
            (
                "exit_code",
                output.exit_code.map(Json::from).unwrap_or(Json::Null),
            ),
            ("timed_out", Json::from(output.timed_out)),
            ("stdout", Json::from(truncate_output(&output.stdout))),
            ("stderr", Json::from(truncate_output(&output.stderr))),
            ("stdout_truncated", Json::from(output.stdout_truncated)),
            ("stderr_truncated", Json::from(output.stderr_truncated)),
        ]),
    ))
}

fn truncate_output(value: &str) -> String {
    agent_core::text::truncate_chars(value, MAX_OUTPUT_PER_STREAM)
}

fn shell_candidates(shell: &str, command: &str) -> Result<Vec<(String, Vec<String>)>> {
    let windows = cfg!(windows);
    let names: Vec<&str> = match shell {
        "pwsh" => vec!["pwsh"],
        "powershell" => vec!["powershell"],
        "cmd" if windows => vec!["cmd"],
        "cmd" => return Err(AppError::invalid("cmd shell is only available on Windows")),
        "bash" => vec!["bash"],
        "sh" => vec!["sh"],
        "auto" if windows => vec!["pwsh", "powershell", "cmd"],
        "auto" => vec!["sh"],
        other => {
            return Err(AppError::invalid(format!(
                "unknown shell '{other}' (use auto, pwsh, powershell, cmd, bash or sh)"
            )))
        }
    };
    let mut candidates = Vec::new();
    for name in names {
        if find_in_path(name).is_some() {
            candidates.push((name.to_string(), build_arguments(name, command)));
        }
    }
    if candidates.is_empty() {
        return Err(AppError::tool(format!(
            "no usable shell found for '{shell}'"
        )));
    }
    Ok(candidates)
}

// The placeholder approach above is intentionally replaced here: commands are
// assembled as args with the real command inserted in the correct position.
fn build_arguments(program: &str, command: &str) -> Vec<String> {
    match program {
        "pwsh" | "powershell" => vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            command.to_string(),
        ],
        "cmd" => vec!["/C".into(), command.to_string()],
        "bash" => vec!["-lc".into(), command.to_string()],
        "sh" => vec!["-c".into(), command.to_string()],
        _ => vec!["-c".into(), command.to_string()],
    }
}
