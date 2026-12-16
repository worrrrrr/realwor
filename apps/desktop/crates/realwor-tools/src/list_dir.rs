//! `list_dir`: bounded, deterministic directory listing.

use std::fs;
use std::path::Path;

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{object, optional_bool, optional_str, optional_u64, reject_unknown};
use crate::fsutil::read_dir_sorted;
use crate::paths::{path_within, same_path, strip_verbatim, PathFailure, Workspace};

const TOOL: &str = "list_dir";
const DEFAULT_MAX_ENTRIES: u64 = 500;
const MAX_ENTRIES_LIMIT: u64 = 5000;
const DEFAULT_MAX_DEPTH: u64 = 5;
const MAX_DEPTH_LIMIT: u64 = 20;

/// List a directory inside the workspace.
#[derive(Clone, Copy, Debug, Default)]
pub struct ListDirTool;

impl ListDirTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for ListDirTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "List a directory inside the workspace. Output paths are relative to the workspace root; \
             directories end with `/` and symlinks/junctions are marked with `@` and never followed. \
             Non-recursive listing is the default. Recursive listings are bounded by max_depth \
             (default 5) and the whole listing is bounded by max_entries (default 500).",
            json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Directory path, relative to the workspace root or absolute inside it. Defaults to `.`."
                    },
                    "recursive": {
                        "type": "boolean",
                        "description": "Descend into subdirectories. Defaults to false."
                    },
                    "max_depth": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_DEPTH_LIMIT,
                        "description": "Maximum depth below `path` when recursive (1 = direct children). Defaults to 5."
                    },
                    "max_entries": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_ENTRIES_LIMIT,
                        "description": "Maximum number of entries to return. Defaults to 500."
                    }
                },
                "additionalProperties": false
            }),
        )
    }

    fn call(
        &self,
        arguments: serde_json::Value,
        context: &ToolContext,
    ) -> Result<ToolResult, ToolError> {
        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let args = object(&arguments, TOOL)?;
        reject_unknown(
            args,
            &["path", "recursive", "max_depth", "max_entries"],
            TOOL,
        )?;
        let path = optional_str(args, "path", TOOL)?.unwrap_or(".");
        let recursive = optional_bool(args, "recursive", TOOL, false)?;
        let default_depth = if recursive { DEFAULT_MAX_DEPTH } else { 1 };
        let max_depth = optional_u64(args, "max_depth", TOOL, default_depth, 1, MAX_DEPTH_LIMIT)?;
        let max_entries = optional_u64(
            args,
            "max_entries",
            TOOL,
            DEFAULT_MAX_ENTRIES,
            1,
            MAX_ENTRIES_LIMIT,
        )? as usize;

        let workspace = Workspace::new(&context.workspace_root)?;
        let root = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        let metadata = fs::metadata(&root).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::NotFound(format!("directory `{path}` does not exist"))
            } else {
                ToolError::Execution(format!("cannot inspect directory `{path}`: {error}"))
            }
        })?;
        if !metadata.is_dir() {
            return Err(ToolError::InvalidArguments(format!(
                "`{path}` is not a directory"
            )));
        }

        let mut state = ListState {
            lines: Vec::new(),
            count: 0,
            truncated: false,
            max_entries,
            max_depth: max_depth as usize,
            recursive,
        };
        walk_directory(&workspace, &root, 1, &mut state, context)?;

        let mut output = if state.lines.is_empty() {
            "(empty directory)".to_owned()
        } else {
            state.lines.join("\n")
        };
        if state.truncated {
            output.push_str("\n[truncated: list_dir limit reached]");
        }
        Ok(ToolResult::success(output))
    }
}

struct ListState {
    lines: Vec<String>,
    count: usize,
    truncated: bool,
    max_entries: usize,
    max_depth: usize,
    recursive: bool,
}

fn walk_directory(
    workspace: &Workspace,
    directory: &Path,
    depth: usize,
    state: &mut ListState,
    context: &ToolContext,
) -> Result<(), ToolError> {
    if context.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let display_dir = workspace.relative(directory);
    let (entries, scan_truncated) = read_dir_sorted(directory).map_err(|error| {
        ToolError::Execution(format!("cannot read directory `{display_dir}`: {error}"))
    })?;
    if scan_truncated {
        state.truncated = true;
    }
    let mut subdirectories = Vec::new();

    for entry in entries {
        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if state.count >= state.max_entries {
            state.truncated = true;
            return Ok(());
        }
        let absolute = entry.path();
        let relative = workspace.relative(&absolute);
        let file_type = entry.file_type().map_err(|error| {
            ToolError::Execution(format!("cannot inspect `{relative}`: {error}"))
        })?;
        if file_type.is_symlink() {
            state.lines.push(format!("{relative}@"));
            state.count += 1;
            continue;
        }
        if file_type.is_dir() {
            // Windows junctions may or may not be reported as symlinks by
            // `file_type`; canonicalizing guards both junctions and symlinks.
            let canonical = match fs::canonicalize(&absolute) {
                Ok(path) => strip_verbatim(path),
                Err(_) => {
                    state.lines.push(format!("{relative}@"));
                    state.count += 1;
                    continue;
                }
            };
            if !path_within(workspace.root(), &canonical) || !same_path(&canonical, &absolute) {
                state.lines.push(format!("{relative}@"));
                state.count += 1;
                continue;
            }
            state.lines.push(format!("{relative}/"));
            state.count += 1;
            if state.recursive && depth < state.max_depth {
                subdirectories.push(absolute);
            }
        } else {
            state.lines.push(relative);
            state.count += 1;
        }
    }

    if state.recursive && depth < state.max_depth {
        for subdirectory in subdirectories {
            if state.count >= state.max_entries {
                state.truncated = true;
                break;
            }
            walk_directory(workspace, &subdirectory, depth + 1, state, context)?;
        }
    }
    Ok(())
}
