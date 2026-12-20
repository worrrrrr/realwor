//! `patch` tool: apply a multi-file text patch or a JSON list of literal edits.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};

use crate::files::{apply_literal_edit, atomic_write, display_path, read_text, resolve_path};
use crate::{Outcome, ToolContext};

#[derive(Debug, Clone)]
enum RawOp {
    Add {
        path: String,
        content: String,
    },
    Delete {
        path: String,
    },
    Update {
        path: String,
        move_to: Option<String>,
        hunks: Vec<Hunk>,
    },
}

#[derive(Debug, Clone, Default)]
struct Hunk {
    old: Vec<String>,
    new: Vec<String>,
}

pub(crate) fn patch(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    if let Some(edits) = input.get("edits") {
        return apply_json_edits(context, edits);
    }
    let text = input
        .get_str("input")
        .ok_or_else(|| AppError::invalid("provide 'input' patch text or an 'edits' array"))?;
    let ops = parse_patch(text)?;
    apply_ops(context, ops)
}

fn apply_json_edits(context: &ToolContext<'_>, edits: &Json) -> Result<Outcome> {
    let edits = edits
        .as_array()
        .ok_or_else(|| AppError::invalid("'edits' must be an array"))?;
    if edits.is_empty() {
        return Err(AppError::invalid("'edits' must not be empty"));
    }
    if edits.len() > 100 {
        return Err(AppError::invalid("too many edits (maximum 100)"));
    }
    let mut stage: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    let mut operations = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        if edit.as_object().is_none() {
            return Err(AppError::invalid(format!(
                "edit {} must be an object",
                index + 1
            )));
        }
        let raw = edit
            .get_str("file_path")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::invalid(format!("edit {} requires a file_path", index + 1)))?;
        let old_string = edit
            .get_str("old_string")
            .ok_or_else(|| AppError::invalid(format!("edit {} requires old_string", index + 1)))?;
        let new_string = edit
            .get_str("new_string")
            .ok_or_else(|| AppError::invalid(format!("edit {} requires new_string", index + 1)))?;
        let replace_all = edit.get_bool("replace_all").unwrap_or(false);
        let path = resolve_path(context, raw, true)?;
        if path.is_dir() {
            return Err(AppError::tool(format!("'{raw}' is a directory")));
        }
        let current = staged_read(&path, &stage)?;
        let (updated, replacements) =
            apply_literal_edit(&current, old_string, new_string, replace_all)?;
        stage.insert(path.clone(), Some(updated));
        operations.push(Json::object_from([
            ("op", Json::from("edit")),
            ("path", Json::from(display_path(context, &path))),
            ("replacements", Json::from(replacements)),
        ]));
    }
    commit_stage(&stage)?;
    Ok(Outcome::new(
        format!("Applied {} edit(s).", operations.len()),
        Json::object_from([
            ("applied", Json::from(true)),
            ("operations", Json::Array(operations)),
        ]),
    ))
}

fn parse_patch(text: &str) -> Result<Vec<RawOp>> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == "*** Begin Patch")
        .ok_or_else(|| AppError::invalid("patch text must start with '*** Begin Patch'"))?;
    let end = lines
        .iter()
        .rposition(|line| line.trim() == "*** End Patch")
        .ok_or_else(|| AppError::invalid("patch text must end with '*** End Patch'"))?;
    if end <= start {
        return Err(AppError::invalid("patch has no operations"));
    }
    let body = &lines[start + 1..end];
    let mut ops = Vec::new();
    let mut index = 0usize;
    while index < body.len() {
        let line = body[index];
        if let Some(rest) = line.strip_prefix("*** Add File:") {
            let path = clean_path(rest)?;
            index += 1;
            let block_start = index;
            while index < body.len() && !body[index].starts_with("*** ") {
                index += 1;
            }
            let mut content_lines = Vec::new();
            for raw in &body[block_start..index] {
                if raw.is_empty() {
                    content_lines.push(String::new());
                } else if let Some(rest) = raw.strip_prefix('+') {
                    content_lines.push(rest.to_string());
                } else if raw.starts_with('\\') {
                    continue;
                } else {
                    return Err(AppError::invalid(format!(
                        "invalid Add File line '{}'",
                        truncate_chars(raw, 120)
                    )));
                }
            }
            ops.push(RawOp::Add {
                path,
                content: content_lines.join("\n"),
            });
        } else if let Some(rest) = line.strip_prefix("*** Delete File:") {
            ops.push(RawOp::Delete {
                path: clean_path(rest)?,
            });
            index += 1;
        } else if let Some(rest) = line.strip_prefix("*** Update File:") {
            let path = clean_path(rest)?;
            index += 1;
            let mut move_to = None;
            if index < body.len() {
                if let Some(rest) = body[index].strip_prefix("*** Move to:") {
                    move_to = Some(clean_path(rest)?);
                    index += 1;
                }
            }
            let block_start = index;
            while index < body.len() && !body[index].starts_with("*** ") {
                index += 1;
            }
            let hunks = parse_hunks(&body[block_start..index])?;
            if hunks.is_empty() && move_to.is_none() {
                return Err(AppError::invalid(format!(
                    "Update File '{path}' has no hunks or Move to"
                )));
            }
            ops.push(RawOp::Update {
                path,
                move_to,
                hunks,
            });
        } else if line.trim().is_empty() {
            index += 1;
        } else {
            return Err(AppError::invalid(format!(
                "unexpected patch line '{}'",
                truncate_chars(line, 120)
            )));
        }
    }
    if ops.is_empty() {
        return Err(AppError::invalid("patch has no operations"));
    }
    Ok(ops)
}

fn clean_path(raw: &str) -> Result<String> {
    let path = raw.trim();
    if path.is_empty() {
        return Err(AppError::invalid("patch file path must not be empty"));
    }
    Ok(path.to_string())
}

fn parse_hunks(lines: &[&str]) -> Result<Vec<Hunk>> {
    let mut hunks = Vec::new();
    let mut current: Option<Hunk> = None;
    for line in lines {
        if line.starts_with("@@") {
            if let Some(hunk) = current.take() {
                validate_hunk(&hunk)?;
                hunks.push(hunk);
            }
            current = Some(Hunk::default());
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        let hunk = current.get_or_insert_with(Hunk::default);
        if let Some(rest) = line.strip_prefix(' ') {
            hunk.old.push(rest.to_string());
            hunk.new.push(rest.to_string());
        } else if let Some(rest) = line.strip_prefix('-') {
            hunk.old.push(rest.to_string());
        } else if let Some(rest) = line.strip_prefix('+') {
            hunk.new.push(rest.to_string());
        } else if line.is_empty() {
            hunk.old.push(String::new());
            hunk.new.push(String::new());
        } else {
            return Err(AppError::invalid(format!(
                "invalid patch hunk line '{}'",
                truncate_chars(line, 120)
            )));
        }
    }
    if let Some(hunk) = current.take() {
        validate_hunk(&hunk)?;
        hunks.push(hunk);
    }
    Ok(hunks)
}

fn validate_hunk(hunk: &Hunk) -> Result<()> {
    if hunk.old.is_empty() && !hunk.new.is_empty() {
        return Err(AppError::invalid(
            "patch hunk adds lines without any context; include a context line",
        ));
    }
    Ok(())
}

fn apply_ops(context: &ToolContext<'_>, ops: Vec<RawOp>) -> Result<Outcome> {
    let mut stage: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    let mut operations = Vec::new();
    for op in ops {
        match op {
            RawOp::Add { path, content } => {
                let path = resolve_path(context, &path, false)?;
                if staged_exists(&path, &stage) {
                    return Err(AppError::conflict(format!(
                        "cannot add '{}': it already exists",
                        display_path(context, &path)
                    )));
                }
                stage.insert(path.clone(), Some(content));
                operations.push(Json::object_from([
                    ("op", Json::from("add")),
                    ("path", Json::from(display_path(context, &path))),
                ]));
            }
            RawOp::Delete { path } => {
                let path = resolve_path(context, &path, true)?;
                if path.is_dir() {
                    return Err(AppError::tool(format!(
                        "cannot delete directory '{}'",
                        display_path(context, &path)
                    )));
                }
                if !staged_exists(&path, &stage) {
                    return Err(AppError::not_found(format!(
                        "'{}' does not exist",
                        display_path(context, &path)
                    )));
                }
                stage.insert(path.clone(), None);
                operations.push(Json::object_from([
                    ("op", Json::from("delete")),
                    ("path", Json::from(display_path(context, &path))),
                ]));
            }
            RawOp::Update {
                path,
                move_to,
                hunks,
            } => {
                let path = resolve_path(context, &path, true)?;
                if path.is_dir() {
                    return Err(AppError::tool(format!(
                        "cannot update directory '{}'",
                        display_path(context, &path)
                    )));
                }
                let current = staged_read(&path, &stage)?;
                let updated = apply_hunks(&current, &hunks)?;
                let mut operation = Json::object_from([
                    ("op", Json::from("update")),
                    ("path", Json::from(display_path(context, &path))),
                ]);
                if let Some(move_to) = move_to {
                    let destination = resolve_path(context, &move_to, false)?;
                    if destination == path {
                        return Err(AppError::invalid("Move to must be a different path"));
                    }
                    if staged_exists(&destination, &stage) {
                        return Err(AppError::conflict(format!(
                            "cannot move to '{}': it already exists",
                            display_path(context, &destination)
                        )));
                    }
                    stage.insert(path.clone(), None);
                    stage.insert(destination.clone(), Some(updated));
                    operation.set("move_to", Json::from(display_path(context, &destination)));
                } else {
                    stage.insert(path.clone(), Some(updated));
                }
                operations.push(operation);
            }
        }
    }
    commit_stage(&stage)?;
    Ok(Outcome::new(
        format!("Applied patch with {} operation(s).", operations.len()),
        Json::object_from([
            ("applied", Json::from(true)),
            ("operations", Json::Array(operations)),
        ]),
    ))
}

fn staged_exists(path: &Path, stage: &BTreeMap<PathBuf, Option<String>>) -> bool {
    match stage.get(path) {
        Some(value) => value.is_some(),
        None => path.exists(),
    }
}

fn staged_read(path: &Path, stage: &BTreeMap<PathBuf, Option<String>>) -> Result<String> {
    match stage.get(path) {
        Some(Some(content)) => Ok(content.clone()),
        Some(None) => Err(AppError::not_found(format!(
            "{} does not exist (it was deleted by an earlier operation)",
            path.display()
        ))),
        None => read_text(path),
    }
}

fn apply_hunks(text: &str, hunks: &[Hunk]) -> Result<String> {
    let crlf = text.contains("\r\n");
    let normalized = if crlf {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    };
    let mut lines: Vec<String> = normalized.split('\n').map(ToOwned::to_owned).collect();
    let mut cursor = 0usize;
    for hunk in hunks {
        if hunk.old.is_empty() {
            if hunk.new.is_empty() {
                continue;
            }
            return Err(AppError::invalid(
                "patch hunk needs context before it can be applied",
            ));
        }
        let old_len = hunk.old.len();
        let max_start = lines.len().saturating_sub(old_len);
        let mut found = None;
        if cursor <= max_start {
            for start in cursor..=max_start {
                if lines[start..start + old_len] == hunk.old[..] {
                    found = Some(start);
                    break;
                }
            }
        }
        let Some(position) = found else {
            return Err(AppError::tool(format!(
                "patch hunk did not match near line {}",
                cursor + 1
            )));
        };
        let new_len = hunk.new.len();
        lines.splice(position..position + old_len, hunk.new.iter().cloned());
        cursor = position + new_len;
    }
    let mut output = lines.join("\n");
    if crlf {
        output = output.replace('\n', "\r\n");
    }
    Ok(output)
}

fn commit_stage(stage: &BTreeMap<PathBuf, Option<String>>) -> Result<()> {
    for (path, state) in stage {
        match state {
            Some(content) => atomic_write(path, content)?,
            None => {
                if path.exists() {
                    fs::remove_file(path).map_err(|error| {
                        AppError::tool(format!("cannot delete {}: {error}", path.display()))
                    })?;
                }
            }
        }
    }
    Ok(())
}
