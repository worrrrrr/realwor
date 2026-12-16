//! `grep`: bounded literal-substring or pure-Rust-regex search inside the
//! workspace.

use std::fs;
use std::path::Path;

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use regex::RegexBuilder;
use serde_json::json;

use crate::args::{
    object, optional_bool, optional_str, optional_u64, reject_unknown, required_str,
};
use crate::fsutil::{read_dir_sorted, truncate_chars};
use crate::paths::{path_within, same_path, strip_verbatim, PathFailure, Workspace};

const TOOL: &str = "grep";
const DEFAULT_MAX_MATCHES: u64 = 200;
const MAX_MATCHES_LIMIT: u64 = 2000;
const MAX_GREP_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_VISITED_ENTRIES: usize = 200_000;
/// Longest matching line snippet included in the output (characters).
const MAX_SNIPPET_CHARS: usize = 500;

/// Search text files in the workspace for a pattern.
#[derive(Clone, Copy, Debug, Default)]
pub struct GrepTool;

impl GrepTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for GrepTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Search UTF-8 text files in the workspace for a pattern and return matching lines as \
             `path:line: text`. By default the pattern is a literal substring (regex=false); set \
             regex=true for a pure-Rust regular expression. Case-sensitive by default. A file \
             `path` searches just that file; a directory is walked recursively (symlinks and \
             junctions are not followed, `.git` directories are skipped, and binary, non-UTF-8, \
             or larger-than-8-MiB files are skipped). Results are bounded by max_matches.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": {
                        "type": "string",
                        "description": "Text to search for. A literal substring unless regex=true."
                    },
                    "path": {
                        "type": "string",
                        "description": "File or directory to search, relative to the workspace root or absolute inside it. Defaults to `.`."
                    },
                    "case_sensitive": {
                        "type": "boolean",
                        "description": "Match case-sensitively. Defaults to true."
                    },
                    "regex": {
                        "type": "boolean",
                        "description": "Treat `pattern` as a regular expression. Defaults to false."
                    },
                    "max_matches": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_MATCHES_LIMIT,
                        "description": "Maximum number of matching lines to return. Defaults to 200."
                    }
                },
                "required": ["pattern"],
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
            &["pattern", "path", "case_sensitive", "regex", "max_matches"],
            TOOL,
        )?;
        let pattern = required_str(args, "pattern", TOOL)?;
        let path = optional_str(args, "path", TOOL)?.unwrap_or(".");
        let case_sensitive = optional_bool(args, "case_sensitive", TOOL, true)?;
        let use_regex = optional_bool(args, "regex", TOOL, false)?;
        let max_matches = optional_u64(
            args,
            "max_matches",
            TOOL,
            DEFAULT_MAX_MATCHES,
            1,
            MAX_MATCHES_LIMIT,
        )? as usize;
        if pattern.is_empty() {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must not be empty"
            )));
        }
        if pattern.contains('\0') {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must not contain a NUL byte"
            )));
        }
        let matcher = if use_regex {
            Matcher::Regex(
                RegexBuilder::new(pattern)
                    .case_insensitive(!case_sensitive)
                    .build()
                    .map_err(|error| {
                        ToolError::InvalidArguments(format!(
                            "`{TOOL}`: invalid regular expression `{pattern}`: {error}"
                        ))
                    })?,
            )
        } else {
            Matcher::Literal {
                needle: if case_sensitive {
                    pattern.to_owned()
                } else {
                    pattern.to_lowercase()
                },
                case_sensitive,
            }
        };

        let workspace = Workspace::new(&context.workspace_root)?;
        let search_root = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        let metadata = fs::metadata(&search_root).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::NotFound(format!("path `{path}` does not exist"))
            } else {
                ToolError::Execution(format!("cannot inspect path `{path}`: {error}"))
            }
        })?;
        let mut state = GrepState {
            lines: Vec::new(),
            truncated: false,
            stop: false,
            visited: 0,
            max_matches,
            matcher,
        };
        if metadata.is_dir() {
            walk_directory(&workspace, &search_root, &mut state, context)?;
        } else if metadata.is_file() {
            search_file(
                &search_root,
                &workspace.relative(&search_root),
                &mut state,
                context,
            )?;
        } else {
            return Err(ToolError::InvalidArguments(format!(
                "`{path}` is neither a regular file nor a directory"
            )));
        }

        let mut output = if state.lines.is_empty() {
            "(no matches)".to_owned()
        } else {
            state.lines.join("\n")
        };
        if state.truncated {
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str("[truncated: grep match or directory-walk limit reached]");
        }
        Ok(ToolResult::success(output))
    }
}

enum Matcher {
    Literal {
        needle: String,
        case_sensitive: bool,
    },
    Regex(regex::Regex),
}

impl Matcher {
    fn is_match(&self, line: &str) -> bool {
        match self {
            Self::Literal {
                needle,
                case_sensitive,
            } => {
                if *case_sensitive {
                    line.contains(needle)
                } else {
                    line.to_lowercase().contains(needle)
                }
            }
            Self::Regex(regex) => regex.is_match(line),
        }
    }
}

struct GrepState {
    lines: Vec<String>,
    truncated: bool,
    stop: bool,
    visited: usize,
    max_matches: usize,
    matcher: Matcher,
}

fn search_file(
    absolute: &Path,
    display: &str,
    state: &mut GrepState,
    context: &ToolContext,
) -> Result<(), ToolError> {
    if state.stop {
        return Ok(());
    }
    if context.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let metadata = fs::metadata(absolute)
        .map_err(|error| ToolError::Execution(format!("cannot inspect `{display}`: {error}")))?;
    if metadata.len() > MAX_GREP_FILE_BYTES {
        return Ok(());
    }
    let bytes = fs::read(absolute)
        .map_err(|error| ToolError::Execution(format!("cannot read `{display}`: {error}")))?;
    // Skip binary and non-UTF-8 files.
    if bytes.contains(&0) {
        return Ok(());
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => return Ok(()),
    };
    for (index, line) in text.lines().enumerate() {
        if state.stop {
            break;
        }
        if index % 512 == 0 && context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !state.matcher.is_match(line) {
            continue;
        }
        if state.lines.len() >= state.max_matches {
            state.truncated = true;
            state.stop = true;
            break;
        }
        let snippet = truncate_chars(line, MAX_SNIPPET_CHARS);
        state
            .lines
            .push(format!("{display}:{}: {snippet}", index + 1));
    }
    Ok(())
}

fn walk_directory(
    workspace: &Workspace,
    directory: &Path,
    state: &mut GrepState,
    context: &ToolContext,
) -> Result<(), ToolError> {
    if state.stop {
        return Ok(());
    }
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
        if state.stop {
            break;
        }
        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        state.visited += 1;
        if state.visited > MAX_VISITED_ENTRIES {
            state.truncated = true;
            state.stop = true;
            break;
        }
        let absolute = entry.path();
        let file_type = entry.file_type().map_err(|error| {
            ToolError::Execution(format!(
                "cannot inspect `{}`: {error}",
                workspace.relative(&absolute)
            ))
        })?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(".git")
            {
                continue;
            }
            let canonical = match fs::canonicalize(&absolute) {
                Ok(path) => strip_verbatim(path),
                Err(_) => continue,
            };
            if !path_within(workspace.root(), &canonical) || !same_path(&canonical, &absolute) {
                continue;
            }
            subdirectories.push(absolute);
        } else if file_type.is_file() {
            let relative = workspace.relative(&absolute);
            search_file(&absolute, &relative, state, context)?;
        }
    }
    if state.stop {
        return Ok(());
    }
    for subdirectory in subdirectories {
        if state.stop {
            break;
        }
        walk_directory(workspace, &subdirectory, state, context)?;
    }
    Ok(())
}
