//! Git worktree management for the configured workspace repository.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};

use crate::files::{display_path, resolve_path, strip_verbatim};
use crate::process::{find_in_path, run_process, ProcessOutput};
use crate::{optional_str, required_str, Outcome, ToolContext};

pub(crate) fn worktrees(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let action = input
        .get_str("action")
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();
    let root = strip_verbatim(&resolve_path(context, ".", true)?);
    match action.as_str() {
        "list" | "ls" => {
            let output = run_git(&root, &["worktree", "list", "--porcelain"])?;
            let entries = parse_worktrees(&output.stdout);
            let mut content = if entries.is_empty() {
                "No git worktrees were reported.".to_string()
            } else {
                format!("{} worktree(s):", entries.len())
            };
            for entry in &entries {
                let path = entry.get("worktree").cloned().unwrap_or_default();
                let branch = entry
                    .get("branch")
                    .map(|branch| branch.trim_start_matches("refs/heads/").to_string())
                    .unwrap_or_else(|| {
                        if entry.contains_key("detached") {
                            "detached".to_string()
                        } else if entry.contains_key("bare") {
                            "bare".to_string()
                        } else {
                            "unknown".to_string()
                        }
                    });
                let head = entry
                    .get("HEAD")
                    .map(|head| truncate_chars(head, 12))
                    .unwrap_or_default();
                let flags: Vec<&str> = ["locked", "prunable"]
                    .into_iter()
                    .filter(|flag| entry.contains_key(*flag))
                    .collect();
                content.push_str(&format!(
                    "\n- {} [{}] {}{}",
                    path,
                    branch,
                    head,
                    if flags.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", flags.join(", "))
                    }
                ));
            }
            let data_entries: Vec<Json> = entries
                .iter()
                .map(|entry| {
                    Json::object_from([
                        (
                            "worktree",
                            Json::from(entry.get("worktree").map(String::as_str)),
                        ),
                        ("head", Json::from(entry.get("HEAD").map(String::as_str))),
                        (
                            "branch",
                            Json::from(entry.get("branch").map(String::as_str)),
                        ),
                        ("detached", Json::from(entry.contains_key("detached"))),
                        ("bare", Json::from(entry.contains_key("bare"))),
                        ("locked", Json::from(entry.contains_key("locked"))),
                        ("prunable", Json::from(entry.contains_key("prunable"))),
                    ])
                })
                .collect();
            Ok(Outcome::new(
                content,
                Json::object_from([("worktrees", Json::Array(data_entries))]),
            ))
        }
        "create" | "add" => {
            let raw_path = required_str(input, "path")?;
            let path = resolve_path(context, raw_path, false)?;
            if path.exists() {
                return Err(AppError::conflict(format!(
                    "worktree path '{}' already exists",
                    display_path(context, &path)
                )));
            }
            let branch = optional_str(input, "branch");
            let base = optional_str(input, "base");
            validate_ref("branch", branch.as_deref())?;
            validate_ref("base", base.as_deref())?;
            let path_text = strip_verbatim(&path).to_string_lossy().to_string();
            let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
            if let Some(branch) = &branch {
                args.push("-b".into());
                args.push(branch.clone());
                args.push(path_text.clone());
            } else {
                args.push("--detach".into());
                args.push(path_text.clone());
            }
            if let Some(base) = &base {
                args.push(base.clone());
            }
            let output = run_git_owned(&root, &args)?;
            let mut content = format!(
                "Created worktree at {}{}",
                display_path(context, &path),
                branch
                    .as_deref()
                    .map(|branch| format!(" on branch '{branch}'"))
                    .unwrap_or_else(|| " (detached)".to_string())
            );
            if !output.stdout.trim().is_empty() {
                content.push_str(&format!("\n{}", output.stdout.trim()));
            }
            Ok(Outcome::new(
                content,
                Json::object_from([
                    ("path", Json::from(display_path(context, &path))),
                    ("branch", Json::from(&branch)),
                    ("base", Json::from(&base)),
                ]),
            ))
        }
        "remove" | "rm" => {
            let raw_path = required_str(input, "path")?;
            let path = resolve_path(context, raw_path, true)?;
            let force = input.get_bool("force").unwrap_or(false);
            if force && !input.get_bool("confirm").unwrap_or(false) {
                return Err(AppError::invalid(
                    "force-removing a worktree requires confirm: true",
                ));
            }
            let path_text = strip_verbatim(&path).to_string_lossy().to_string();
            let mut args: Vec<String> = vec!["worktree".into(), "remove".into()];
            if force {
                args.push("--force".into());
            }
            args.push(path_text);
            let output = run_git_owned(&root, &args)?;
            let mut content = format!("Removed worktree {}.", display_path(context, &path));
            if !output.stdout.trim().is_empty() {
                content.push_str(&format!("\n{}", output.stdout.trim()));
            }
            Ok(Outcome::new(
                content,
                Json::object_from([
                    ("removed", Json::from(true)),
                    ("path", Json::from(display_path(context, &path))),
                    ("forced", Json::from(force)),
                ]),
            ))
        }
        "prune" => {
            let output = run_git(&root, &["worktree", "prune"])?;
            Ok(Outcome::new(
                if output.stdout.trim().is_empty() {
                    "Pruned stale git worktree metadata.".to_string()
                } else {
                    output.stdout.trim().to_string()
                },
                Json::object_from([("pruned", Json::from(true))]),
            ))
        }
        "lock" => {
            let raw_path = required_str(input, "path")?;
            let path = resolve_path(context, raw_path, true)?;
            let path_text = strip_verbatim(&path).to_string_lossy().to_string();
            let mut args: Vec<String> = vec!["worktree".into(), "lock".into()];
            if let Some(reason) = optional_str(input, "reason") {
                args.push("--reason".into());
                args.push(reason);
            }
            args.push(path_text);
            let output = run_git_owned(&root, &args)?;
            Ok(Outcome::new(
                format!("Locked worktree {}.", display_path(context, &path)),
                Json::object_from([
                    ("locked", Json::from(true)),
                    ("path", Json::from(display_path(context, &path))),
                    ("stdout", Json::from(output.stdout.trim())),
                ]),
            ))
        }
        "unlock" => {
            let raw_path = required_str(input, "path")?;
            let path = resolve_path(context, raw_path, true)?;
            let path_text = strip_verbatim(&path).to_string_lossy().to_string();
            let output = run_git_owned(
                &root,
                &["worktree".to_string(), "unlock".to_string(), path_text],
            )?;
            Ok(Outcome::new(
                format!("Unlocked worktree {}.", display_path(context, &path)),
                Json::object_from([
                    ("locked", Json::from(false)),
                    ("path", Json::from(display_path(context, &path))),
                    ("stdout", Json::from(output.stdout.trim())),
                ]),
            ))
        }
        other => Err(AppError::invalid(format!(
            "unknown worktrees action '{other}' (use list, create, remove, prune, lock or unlock)"
        ))),
    }
}

fn validate_ref(label: &str, value: Option<&str>) -> Result<()> {
    if let Some(value) = value {
        if value.is_empty()
            || value.starts_with('-')
            || value.chars().any(char::is_control)
            || value.chars().any(char::is_whitespace)
        {
            return Err(AppError::invalid(format!(
                "invalid {label} '{value}': refs must not start with '-' or contain whitespace/control characters"
            )));
        }
    }
    Ok(())
}

fn git_program() -> Result<std::path::PathBuf> {
    find_in_path("git")
        .ok_or_else(|| AppError::tool("git is not installed or not available on PATH"))
}

fn run_git(root: &Path, args: &[&str]) -> Result<ProcessOutput> {
    let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
    run_git_owned(root, &owned)
}

fn run_git_owned(root: &Path, args: &[String]) -> Result<ProcessOutput> {
    let git = git_program()?;
    let mut command = Command::new(git);
    command.arg("-C").arg(root).args(args);
    let output = run_process(&mut command, Duration::from_secs(60), 256_000)?;
    if !output.success {
        let detail = output
            .stderr
            .lines()
            .chain(output.stdout.lines())
            .take(8)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(AppError::tool(format!(
            "git {} failed: {}",
            args.first().map(String::as_str).unwrap_or("command"),
            if detail.trim().is_empty() {
                "no output".to_string()
            } else {
                detail
            }
        )));
    }
    Ok(output)
}

fn parse_worktrees(output: &str) -> Vec<BTreeMap<String, String>> {
    let mut entries = Vec::new();
    let mut current: BTreeMap<String, String> = BTreeMap::new();
    for line in output.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                entries.push(std::mem::take(&mut current));
            }
            continue;
        }
        let (key, value) = match line.split_once(' ') {
            Some((key, value)) => (key, value),
            None => (line, ""),
        };
        current.insert(key.to_string(), value.to_string());
    }
    if !current.is_empty() {
        entries.push(current);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_worktree_porcelain_output() {
        let output = "worktree C:/repo\nHEAD 1234567890abcdef\nbranch refs/heads/main\n\nworktree C:/repo-wt\nHEAD abcdef\nbranch refs/heads/feature\nlocked testing\nprunable gone\n\n";
        let entries = parse_worktrees(output);
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0].get("branch").map(String::as_str),
            Some("refs/heads/main")
        );
        assert!(entries[1].contains_key("locked"));
        assert!(entries[1].contains_key("prunable"));
    }

    #[test]
    fn validates_refs() {
        assert!(validate_ref("branch", Some("feature/x")).is_ok());
        assert!(validate_ref("branch", Some("-bad")).is_err());
        assert!(validate_ref("base", Some("a b")).is_err());
    }
}
