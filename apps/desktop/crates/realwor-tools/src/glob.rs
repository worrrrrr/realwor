//! `glob`: bounded, deterministic file globbing inside the workspace.

use std::fs;
use std::path::{Component, Path, PathBuf};

use glob_pattern::{MatchOptions, Pattern};
use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{object, optional_str, optional_u64, reject_unknown, required_str};
use crate::fsutil::read_dir_sorted;
use crate::paths::{path_within, same_path, strip_verbatim, PathFailure, Workspace};

const TOOL: &str = "glob";
const DEFAULT_MAX_RESULTS: u64 = 500;
const MAX_RESULTS_LIMIT: u64 = 5000;
const MAX_VISITED_ENTRIES: usize = 200_000;

/// Find files by glob pattern inside the workspace.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlobTool;

impl GlobTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for GlobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Find files inside the workspace whose path matches a glob pattern relative to `path`. \
             Supports `*` and `?` within a path segment, `**` as a whole segment matching any \
             number of directories (including none), and `[...]` character classes. Patterns are \
             matched case-sensitively against `/`-separated relative paths; `*.rs` only matches \
             files directly in `path`, while `**/*.rs` matches at any depth. Only regular files \
             are returned; symlinks and junctions are not followed. Results are bounded by \
             max_results (default 500).",
            json!({
                "type": "object",
                "properties": {
                    "pattern": {
                        "type": "string",
                        "description": "Glob pattern relative to `path` (for example `**/*.rs` or `src/*.toml`)."
                    },
                    "path": {
                        "type": "string",
                        "description": "Directory to search, relative to the workspace root or absolute inside it. Defaults to `.`."
                    },
                    "max_results": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_RESULTS_LIMIT,
                        "description": "Maximum number of paths to return. Defaults to 500."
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
        reject_unknown(args, &["pattern", "path", "max_results"], TOOL)?;
        let pattern_text = required_str(args, "pattern", TOOL)?;
        let path = optional_str(args, "path", TOOL)?.unwrap_or(".");
        let max_results = optional_u64(
            args,
            "max_results",
            TOOL,
            DEFAULT_MAX_RESULTS,
            1,
            MAX_RESULTS_LIMIT,
        )? as usize;

        let pattern = GlobPattern::compile(pattern_text)?;
        let workspace = Workspace::new(&context.workspace_root)?;
        let search_root = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        let metadata = fs::metadata(&search_root).map_err(|error| {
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

        let mut state = GlobState {
            matches: Vec::new(),
            truncated: false,
            stop: false,
            visited: 0,
            max_results,
            pattern,
        };
        walk(&workspace, &search_root, &search_root, &mut state, context)?;

        let mut output = if state.matches.is_empty() {
            "(no matches)".to_owned()
        } else {
            state.matches.join("\n")
        };
        if state.truncated {
            if !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str("[truncated: glob result or directory-walk limit reached]");
        }
        Ok(ToolResult::success(output))
    }
}

#[derive(Clone)]
enum GlobSegment {
    /// A whole `**` segment: zero or more path segments.
    Recursive,
    /// A normal segment matched with the `glob` crate's pattern syntax.
    Segment(Pattern),
}

#[derive(Clone)]
struct GlobPattern {
    segments: Vec<GlobSegment>,
}

impl GlobPattern {
    fn compile(text: &str) -> Result<Self, ToolError> {
        if text.is_empty() {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must not be empty"
            )));
        }
        if text.contains('\0') {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must not contain a NUL byte"
            )));
        }
        let raw_path = Path::new(text);
        if raw_path.is_absolute()
            || raw_path
                .components()
                .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
        {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must be relative to `path`, not absolute"
            )));
        }
        let normalized = text.replace('\\', "/");
        let mut segments = Vec::new();
        for segment in normalized.split('/') {
            if segment.is_empty() || segment == "." {
                continue;
            }
            if segment == ".." {
                return Err(ToolError::InvalidArguments(format!(
                    "`{TOOL}`: `pattern` must not contain `..`"
                )));
            }
            if segment == "**" {
                if !matches!(segments.last(), Some(GlobSegment::Recursive)) {
                    segments.push(GlobSegment::Recursive);
                }
                continue;
            }
            if segment.contains("**") {
                return Err(ToolError::InvalidArguments(format!(
                    "`{TOOL}`: `**` must be a whole path segment in `{text}`"
                )));
            }
            let pattern = Pattern::new(segment).map_err(|error| {
                ToolError::InvalidArguments(format!(
                    "`{TOOL}`: invalid glob pattern `{text}`: {error}"
                ))
            })?;
            segments.push(GlobSegment::Segment(pattern));
        }
        if segments.is_empty() {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `pattern` must not be empty"
            )));
        }
        Ok(Self { segments })
    }

    fn matches(&self, relative: &str) -> bool {
        let parts: Vec<&str> = relative
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let mut memo = vec![vec![None; parts.len() + 1]; self.segments.len() + 1];
        self.matches_from(0, 0, &parts, &mut memo)
    }

    fn matches_from(
        &self,
        pattern_index: usize,
        part_index: usize,
        parts: &[&str],
        memo: &mut [Vec<Option<bool>>],
    ) -> bool {
        if let Some(cached) = memo[pattern_index][part_index] {
            return cached;
        }
        let result = if pattern_index == self.segments.len() {
            part_index == parts.len()
        } else {
            match &self.segments[pattern_index] {
                GlobSegment::Recursive => {
                    self.matches_from(pattern_index + 1, part_index, parts, memo)
                        || (part_index < parts.len()
                            && self.matches_from(pattern_index, part_index + 1, parts, memo))
                }
                GlobSegment::Segment(pattern) => {
                    part_index < parts.len()
                        && pattern.matches_with(
                            parts[part_index],
                            MatchOptions {
                                case_sensitive: true,
                                require_literal_separator: true,
                                require_literal_leading_dot: false,
                            },
                        )
                        && self.matches_from(pattern_index + 1, part_index + 1, parts, memo)
                }
            }
        };
        memo[pattern_index][part_index] = Some(result);
        result
    }
}

struct GlobState {
    matches: Vec<String>,
    truncated: bool,
    stop: bool,
    visited: usize,
    max_results: usize,
    pattern: GlobPattern,
}

fn walk(
    workspace: &Workspace,
    search_root: &Path,
    directory: &Path,
    state: &mut GlobState,
    context: &ToolContext,
) -> Result<(), ToolError> {
    if context.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    if state.stop {
        return Ok(());
    }
    let display_dir = workspace.relative(directory);
    let (entries, scan_truncated) = read_dir_sorted(directory).map_err(|error| {
        ToolError::Execution(format!("cannot read directory `{display_dir}`: {error}"))
    })?;
    if scan_truncated {
        state.truncated = true;
    }
    let mut subdirectories: Vec<PathBuf> = Vec::new();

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
            let canonical = match fs::canonicalize(&absolute) {
                Ok(path) => strip_verbatim(path),
                Err(_) => continue,
            };
            if !path_within(workspace.root(), &canonical) || !same_path(&canonical, &absolute) {
                continue;
            }
            subdirectories.push(absolute);
        } else if file_type.is_file() {
            let relative_to_search = match absolute.strip_prefix(search_root) {
                Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if !state.pattern.matches(&relative_to_search) {
                continue;
            }
            if state.matches.len() >= state.max_results {
                state.truncated = true;
                state.stop = true;
                break;
            }
            state.matches.push(workspace.relative(&absolute));
        }
    }

    if state.stop {
        return Ok(());
    }
    for subdirectory in subdirectories {
        if state.stop {
            break;
        }
        walk(workspace, search_root, &subdirectory, state, context)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_patterns_match_expected_paths() {
        let recursive = GlobPattern::compile("**/*.rs").unwrap();
        assert!(recursive.matches("main.rs"));
        assert!(recursive.matches("src/main.rs"));
        assert!(recursive.matches("src/deep/nested/main.rs"));
        assert!(!recursive.matches("main.txt"));
        assert!(!recursive.matches("src/main.rs.bak"));

        let direct = GlobPattern::compile("*.rs").unwrap();
        assert!(direct.matches("main.rs"));
        assert!(!direct.matches("src/main.rs"));

        let question = GlobPattern::compile("src/?.rs").unwrap();
        assert!(question.matches("src/a.rs"));
        assert!(!question.matches("src/ab.rs"));

        let class = GlobPattern::compile("src/[ab]*.rs").unwrap();
        assert!(class.matches("src/apple.rs"));
        assert!(!class.matches("src/cat.rs"));

        let prefix = GlobPattern::compile("src/**").unwrap();
        assert!(prefix.matches("src/a.rs"));
        assert!(prefix.matches("src/deep/a.rs"));
        assert!(!prefix.matches("tests/a.rs"));
    }

    #[test]
    fn glob_patterns_reject_absolute_and_parent_segments() {
        for bad in ["", "../*.rs", "src/../*.rs", "/abs/*.rs", "C:/abs/*.rs"] {
            let result = GlobPattern::compile(bad);
            #[cfg(not(windows))]
            let expect_error = bad != "C:/abs/*.rs";
            #[cfg(windows)]
            let expect_error = true;
            assert_eq!(result.is_err(), expect_error, "pattern `{bad}`");
        }
    }
}
