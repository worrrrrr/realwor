//! Filesystem tools: contents, read, glob, grep, edit and write.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::time::new_id;
use agent_core::{AppError, Result};

use crate::globmatch::glob_matches;
use crate::regexlite::RegexLite;
use crate::{optional_str, required_str, Outcome, ToolContext};

const MAX_READ_BYTES: u64 = 20 * 1024 * 1024;
const MAX_GREP_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_WALK_ENTRIES: usize = 50_000;
const GREP_MATCH_LIMIT: usize = 250;

pub(crate) fn contents(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let raw = optional_str(input, "path").unwrap_or_else(|| ".".to_string());
    let root = resolve_path(context, &raw, true)?;
    if !root.is_dir() {
        return Err(AppError::tool(format!(
            "'{raw}' is not a directory; use read or glob for files"
        )));
    }
    let depth = input
        .get_i64("depth")
        .map(|value| value.clamp(0, 6) as usize)
        .unwrap_or(2);
    let limit = input
        .get_i64("limit")
        .map(|value| value.clamp(1, 1000) as usize)
        .unwrap_or(200);
    let include_hidden = input.get_bool("include_hidden").unwrap_or(false);
    let all = input.get_bool("all").unwrap_or(false);
    let mut entries = Vec::new();
    let mut truncated = false;
    collect_contents(
        context,
        &root,
        root.as_path(),
        depth,
        limit,
        include_hidden,
        all,
        &mut entries,
        &mut truncated,
    )?;
    let mut lines = vec![format!(
        "Contents of {} (depth {}, {} entr{}):",
        display_path(context, &root),
        depth,
        entries.len(),
        if entries.len() == 1 { "y" } else { "ies" }
    )];
    for entry in &entries {
        let indent = "  ".repeat(entry.depth);
        if entry.directory {
            lines.push(format!("{indent}{}/", entry.name));
        } else {
            lines.push(format!("{indent}{} ({} bytes)", entry.name, entry.size));
        }
    }
    if truncated {
        lines.push(format!("… output truncated at the {}-entry limit", limit));
    }
    let data_entries: Vec<Json> = entries
        .iter()
        .map(|entry| {
            Json::object_from([
                ("path", Json::from(&entry.path)),
                ("name", Json::from(&entry.name)),
                ("directory", Json::from(entry.directory)),
                ("depth", Json::from(entry.depth)),
                ("size", Json::from(entry.size as u64)),
            ])
        })
        .collect();
    Ok(Outcome::new(
        lines.join("\n"),
        Json::object_from([
            ("root", Json::from(display_path(context, &root))),
            ("entries", Json::Array(data_entries)),
            ("truncated", Json::from(truncated)),
        ]),
    ))
}

struct ContentEntry {
    path: String,
    name: String,
    directory: bool,
    depth: usize,
    size: u64,
}

#[allow(clippy::too_many_arguments)]
fn collect_contents(
    context: &ToolContext<'_>,
    root: &Path,
    directory: &Path,
    remaining_depth: usize,
    limit: usize,
    include_hidden: bool,
    all: bool,
    entries: &mut Vec<ContentEntry>,
    truncated: &mut bool,
) -> Result<()> {
    if entries.len() >= limit {
        *truncated = true;
        return Ok(());
    }
    let mut children = Vec::new();
    let read_dir = fs::read_dir(directory)
        .map_err(|error| AppError::tool(format!("cannot list {}: {error}", directory.display())))?;
    for child in read_dir {
        let child =
            child.map_err(|error| AppError::tool(format!("directory read failed: {error}")))?;
        let Ok(file_type) = child.file_type() else {
            continue;
        };
        let name = child.file_name().to_string_lossy().to_string();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        if name == ".git" {
            continue;
        }
        if file_type.is_dir() && !all && is_generated_dir(&name) {
            continue;
        }
        children.push((name, child.path(), file_type));
    }
    children.sort_by(|a, b| {
        b.2.is_dir()
            .cmp(&a.2.is_dir())
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            .then_with(|| a.0.cmp(&b.0))
    });
    for (name, path, file_type) in children {
        if entries.len() >= limit {
            *truncated = true;
            break;
        }
        if file_type.is_symlink() {
            continue;
        }
        let depth = path
            .strip_prefix(root)
            .map(|relative| relative.components().count())
            .unwrap_or(0);
        if file_type.is_dir() {
            entries.push(ContentEntry {
                path: display_path(context, &path),
                name: name.clone(),
                directory: true,
                depth,
                size: 0,
            });
            if remaining_depth > 0 {
                collect_contents(
                    context,
                    root,
                    &path,
                    remaining_depth - 1,
                    limit,
                    include_hidden,
                    all,
                    entries,
                    truncated,
                )?;
            }
        } else if file_type.is_file() {
            let size = fs::metadata(&path)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            entries.push(ContentEntry {
                path: display_path(context, &path),
                name,
                directory: false,
                depth,
                size,
            });
        }
    }
    Ok(())
}

fn is_generated_dir(name: &str) -> bool {
    matches!(
        name,
        "target" | "node_modules" | "dist" | "build" | "__pycache__" | ".venv" | "venv"
    )
}

pub(crate) fn read(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let raw = required_str(input, "file_path")?;
    let path = resolve_path(context, raw, true)?;
    if path.is_dir() {
        return Err(AppError::tool(format!(
            "'{raw}' is a directory; use contents, glob or grep"
        )));
    }
    let metadata = fs::metadata(&path)
        .map_err(|error| AppError::tool(format!("cannot inspect {raw}: {error}")))?;
    if metadata.len() > MAX_READ_BYTES {
        return Err(AppError::tool(format!(
            "file is too large to read ({:.1} MB; limit is {:.1} MB)",
            metadata.len() as f64 / 1_048_576.0,
            MAX_READ_BYTES as f64 / 1_048_576.0
        )));
    }
    let text = read_text(&path)?;
    let lines: Vec<&str> = text.lines().collect();
    let offset = input
        .get_i64("offset")
        .map(|value| value.max(1) as usize)
        .unwrap_or(1);
    let limit = input
        .get_i64("limit")
        .map(|value| value.clamp(1, 5000) as usize)
        .unwrap_or(2000);
    let start = offset.saturating_sub(1);
    let total_lines = lines.len();
    let mut output = String::new();
    let mut returned = 0usize;
    if start >= total_lines && !(total_lines == 0 && start == 0) {
        output.push_str(&format!(
            "(offset {offset} is beyond the end of the file; {total_lines} lines total)"
        ));
    } else {
        let end = (start + limit).min(total_lines);
        for (index, line) in lines[start..end].iter().enumerate() {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(&format!(
                "{:>5}\t{}",
                offset + index,
                truncate_chars(line, 4000)
            ));
            returned += 1;
        }
        if end < total_lines {
            output.push_str(&format!(
                "\n… ({} more lines not shown; use offset/limit to continue)",
                total_lines - end
            ));
        }
    }
    Ok(Outcome::new(
        output,
        Json::object_from([
            ("path", Json::from(display_path(context, &path))),
            ("offset", Json::from(offset)),
            ("total_lines", Json::from(total_lines)),
            ("returned_lines", Json::from(returned)),
            ("truncated", Json::from(start + returned < total_lines)),
        ]),
    ))
}

pub(crate) fn glob(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let pattern = required_str(input, "pattern")?;
    if pattern.starts_with('/') || pattern.starts_with('\\') || pattern.contains(":\\") {
        return Err(AppError::invalid(
            "glob pattern must be relative to the workspace",
        ));
    }
    if pattern.contains("..") && pattern.split(['/', '\\']).any(|part| part == "..") {
        return Err(AppError::invalid("glob pattern must not contain '..'"));
    }
    let raw_path = optional_str(input, "path");
    let root = match &raw_path {
        Some(raw) => resolve_path(context, raw, true)?,
        None => resolve_path(context, ".", true)?,
    };
    let max_results = input
        .get_i64("max_results")
        .map(|value| value.clamp(1, 1000) as usize)
        .unwrap_or(100);
    let mut files = Vec::new();
    let mut walk_truncated = false;
    if root.is_file() {
        files.push(root.clone());
    } else if root.is_dir() {
        let mut visited = 0usize;
        walk_files(&root, &mut visited, &mut walk_truncated, &mut |path| {
            files.push(path.to_path_buf());
            files.len() < 20_000
        })?;
    } else {
        return Err(AppError::not_found(format!(
            "path '{}' does not exist",
            root.display()
        )));
    }
    let mut matches = Vec::new();
    let mut truncated = walk_truncated;
    let relative_base = if root.is_file() {
        root.parent().unwrap_or(Path::new("."))
    } else {
        root.as_path()
    };
    for path in files {
        let relative_to_search = path
            .strip_prefix(relative_base)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if !glob_matches(pattern, &relative_to_search) {
            continue;
        }
        if matches.len() >= 5000 {
            truncated = true;
            break;
        }
        let modified = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        matches.push((modified, path));
    }
    matches.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| display_path(context, &a.1).cmp(&display_path(context, &b.1)))
    });
    let total = matches.len();
    if total > max_results {
        matches.truncate(max_results);
        truncated = true;
    }
    let results: Vec<Json> = matches
        .iter()
        .map(|(_, path)| Json::from(display_path(context, path)))
        .collect();
    let mut content = String::new();
    if matches.is_empty() {
        content.push_str(&format!("No files matched '{pattern}'."));
    } else {
        for (index, (_, path)) in matches.iter().enumerate() {
            if index > 0 {
                content.push('\n');
            }
            content.push_str(&display_path(context, path));
        }
        if truncated {
            content.push_str(&format!(
                "\n… (showing {} of {total} matches)",
                matches.len()
            ));
        }
    }
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("pattern", Json::from(pattern)),
            ("results", Json::Array(results)),
            ("total", Json::from(total.min(5000))),
            ("truncated", Json::from(truncated)),
        ]),
    ))
}

pub(crate) fn grep(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let pattern = required_str(input, "pattern")?;
    let regex = RegexLite::compile_with(pattern, input.get_bool("ignore_case").unwrap_or(false))?;
    let include = optional_str(input, "include");
    let raw_path = optional_str(input, "path");
    let root = match &raw_path {
        Some(raw) => resolve_path(context, raw, true)?,
        None => resolve_path(context, ".", true)?,
    };
    let mut files = Vec::new();
    let mut walk_truncated = false;
    if root.is_file() {
        files.push(root.clone());
    } else if root.is_dir() {
        let mut visited = 0usize;
        walk_files(&root, &mut visited, &mut walk_truncated, &mut |path| {
            files.push(path.to_path_buf());
            files.len() < 20_000
        })?;
    } else {
        return Err(AppError::not_found(format!(
            "path '{}' does not exist",
            root.display()
        )));
    }
    files.sort();
    let mut matches = Vec::new();
    let mut files_searched = 0usize;
    let mut files_skipped = 0usize;
    let mut truncated = walk_truncated;
    for path in files {
        let display = display_path(context, &path);
        if let Some(include) = include.as_deref() {
            if !glob_matches(include, &display) {
                continue;
            }
        }
        let Ok(metadata) = fs::metadata(&path) else {
            files_skipped += 1;
            continue;
        };
        if !metadata.is_file() || metadata.len() > MAX_GREP_FILE_BYTES {
            files_skipped += 1;
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            files_skipped += 1;
            continue;
        };
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            files_skipped += 1;
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            files_skipped += 1;
            continue;
        };
        files_searched += 1;
        for (line_index, line) in text.lines().enumerate() {
            if regex.is_match(line) {
                if matches.len() >= GREP_MATCH_LIMIT {
                    truncated = true;
                    break;
                }
                matches.push((display.clone(), line_index + 1, truncate_chars(line, 500)));
            }
        }
        if truncated {
            break;
        }
    }
    let mut grouped: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    for (file, line, text) in &matches {
        if let Some((_, lines)) = grouped.iter_mut().find(|(name, _)| name == file) {
            lines.push((*line, text.clone()));
        } else {
            grouped.push((file.clone(), vec![(*line, text.clone())]));
        }
    }
    let mut content = String::new();
    if matches.is_empty() {
        content.push_str(&format!("No matches for '{pattern}'."));
    } else {
        for (file_index, (file, lines)) in grouped.iter().enumerate() {
            if file_index > 0 {
                content.push('\n');
            }
            content.push_str(file);
            content.push('\n');
            for (line, text) in lines {
                content.push_str(&format!("  {line}: {text}\n"));
            }
        }
        if truncated {
            content.push_str(&format!(
                "\n… results truncated at {GREP_MATCH_LIMIT} matches"
            ));
        }
    }
    let data_matches: Vec<Json> = matches
        .iter()
        .map(|(file, line, text)| {
            Json::object_from([
                ("file", Json::from(file)),
                ("line", Json::from(*line)),
                ("text", Json::from(text)),
            ])
        })
        .collect();
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("pattern", Json::from(pattern)),
            ("matches", Json::Array(data_matches)),
            ("files_searched", Json::from(files_searched)),
            ("files_skipped", Json::from(files_skipped)),
            ("truncated", Json::from(truncated)),
        ]),
    ))
}

pub(crate) fn edit(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let raw = required_str(input, "file_path")?;
    let old_string = required_str(input, "old_string")?;
    let new_string = input
        .get_str("new_string")
        .ok_or_else(|| AppError::invalid("missing required field 'new_string'"))?;
    let replace_all = input.get_bool("replace_all").unwrap_or(false);
    let path = resolve_path(context, raw, true)?;
    if path.is_dir() {
        return Err(AppError::tool("cannot edit a directory"));
    }
    let text = read_text(&path)?;
    let (updated, replacements) = apply_literal_edit(&text, old_string, new_string, replace_all)?;
    atomic_write(&path, &updated)?;
    Ok(Outcome::new(
        format!(
            "Updated {} ({} replacement{}).",
            display_path(context, &path),
            replacements,
            if replacements == 1 { "" } else { "s" }
        ),
        Json::object_from([
            ("path", Json::from(display_path(context, &path))),
            ("replacements", Json::from(replacements)),
            ("bytes", Json::from(updated.len())),
        ]),
    ))
}

pub(crate) fn write(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let raw = required_str(input, "file_path")?;
    let content = input
        .get_str("content")
        .ok_or_else(|| AppError::invalid("missing required field 'content'"))?;
    if content.len() > 20 * 1024 * 1024 {
        return Err(AppError::invalid("content is too large (maximum 20 MB)"));
    }
    let path = resolve_path(context, raw, false)?;
    if path.is_dir() {
        return Err(AppError::tool(format!("'{raw}' is a directory")));
    }
    if input.get_bool("create_dirs").unwrap_or(true) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                AppError::tool(format!("cannot create parent directory: {error}"))
            })?;
        }
    }
    atomic_write(&path, content)?;
    Ok(Outcome::new(
        format!(
            "Wrote {} bytes to {}.",
            content.len(),
            display_path(context, &path)
        ),
        Json::object_from([
            ("path", Json::from(display_path(context, &path))),
            ("bytes", Json::from(content.len())),
        ]),
    ))
}

pub(crate) fn resolve_path(
    context: &ToolContext<'_>,
    raw: &str,
    must_exist: bool,
) -> Result<PathBuf> {
    if raw.contains('\0') {
        return Err(AppError::invalid("path contains a NUL character"));
    }
    let root = fs::canonicalize(context.workspace_root).map_err(|error| {
        AppError::tool(format!(
            "workspace '{}' is unavailable: {error}",
            context.workspace_root.display()
        ))
    })?;
    let requested = Path::new(raw);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    };
    let normalized = lexical_normalize(&candidate);
    let canonical = canonicalize_with_missing(&normalized)?;
    let allow_outside = matches!(
        std::env::var("PERSONAL_AGENT_ALLOW_OUTSIDE_WORKSPACE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    );
    if !allow_outside && !canonical.starts_with(&root) {
        return Err(AppError::tool(format!(
            "path '{raw}' is outside the workspace '{}'",
            root.display()
        )));
    }
    if must_exist && !canonical.exists() {
        return Err(AppError::not_found(format!(
            "path '{}' does not exist",
            display_path(context, &canonical)
        )));
    }
    Ok(canonical)
}

fn canonicalize_with_missing(path: &Path) -> Result<PathBuf> {
    if let Ok(canonical) = fs::canonicalize(path) {
        return Ok(canonical);
    }
    let mut existing = path.to_path_buf();
    let mut suffix = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(name) => {
                suffix.push(name.to_os_string());
                if !existing.pop() {
                    break;
                }
            }
            None => break,
        }
    }
    let mut canonical = fs::canonicalize(&existing)
        .map_err(|error| AppError::tool(format!("cannot resolve '{}': {error}", path.display())))?;
    for component in suffix.iter().rev() {
        canonical.push(component);
    }
    Ok(canonical)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

pub(crate) fn display_path(context: &ToolContext<'_>, path: &Path) -> String {
    let root = fs::canonicalize(context.workspace_root)
        .unwrap_or_else(|_| context.workspace_root.to_path_buf());
    let clean = strip_verbatim(path);
    let relative = clean
        .strip_prefix(&root)
        .or_else(|_| path.strip_prefix(&root));
    match relative {
        Ok(relative) if relative.as_os_str().is_empty() => ".".to_string(),
        Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
        Err(_) => clean.to_string_lossy().replace('\\', "/"),
    }
}

pub(crate) fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
    PathBuf::from(stripped)
}

pub(crate) fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidData {
            AppError::tool(format!("{} is not valid UTF-8 text", path.display()))
        } else {
            AppError::tool(format!("cannot read {}: {error}", path.display()))
        }
    })
}

pub(crate) fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| AppError::tool("file path has no parent directory"))?;
    fs::create_dir_all(directory).map_err(|error| {
        AppError::tool(format!("cannot create {}: {error}", directory.display()))
    })?;
    let temp = directory.join(format!(".{}.tmp", new_id("write")));
    fs::write(&temp, content.as_bytes())
        .map_err(|error| AppError::tool(format!("cannot write temporary file: {error}")))?;
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(AppError::tool(format!(
            "cannot replace {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn apply_literal_edit(
    text: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> Result<(String, usize)> {
    if old_string.is_empty() {
        return Err(AppError::invalid("old_string must not be empty"));
    }
    let crlf = text.contains("\r\n");
    let mut candidates: Vec<(String, String)> = Vec::new();
    if crlf && !old_string.contains('\r') {
        candidates.push((
            old_string.replace('\n', "\r\n"),
            new_string.replace("\r\n", "\n").replace('\n', "\r\n"),
        ));
    } else if !crlf && old_string.contains("\r\n") {
        candidates.push((
            old_string.replace("\r\n", "\n"),
            new_string.replace("\r\n", "\n"),
        ));
    } else {
        candidates.push((old_string.to_string(), new_string.to_string()));
    }
    // Also try the literal strings if line-ending adaptation did not match.
    if candidates[0].0 != old_string {
        candidates.push((old_string.to_string(), new_string.to_string()));
    }
    for (old, new) in candidates {
        let count = text.match_indices(&old).count();
        if count == 0 {
            continue;
        }
        if !replace_all && count != 1 {
            return Err(AppError::tool(format!(
                "old_string occurs {count} times; provide more context or set replace_all"
            )));
        }
        let updated = if replace_all {
            text.replace(&old, &new)
        } else {
            text.replacen(&old, &new, 1)
        };
        return Ok((updated, if replace_all { count } else { 1 }));
    }
    Err(AppError::tool(
        "old_string was not found in the file (matching is literal)",
    ))
}

pub(crate) fn walk_files(
    root: &Path,
    visited: &mut usize,
    truncated: &mut bool,
    callback: &mut dyn FnMut(&Path) -> bool,
) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let mut entries = Vec::new();
        let Ok(read_dir) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            entries.push((entry.file_name(), entry.path(), file_type));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut directories = Vec::new();
        for (name, path, file_type) in entries {
            if file_type.is_symlink() {
                continue;
            }
            if name == ".git" {
                continue;
            }
            *visited += 1;
            if *visited > MAX_WALK_ENTRIES {
                *truncated = true;
                return Ok(());
            }
            if file_type.is_dir() {
                directories.push(path);
            } else if file_type.is_file() && !callback(&path) {
                *truncated = true;
                return Ok(());
            }
        }
        directories.reverse();
        stack.extend(directories);
    }
    Ok(())
}
