//! `read_file`: read a UTF-8 text file, optionally a line range and byte
//! budget, with line numbers or raw content.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{
    object, optional_bool, optional_u64, optional_u64_opt, reject_unknown, required_str,
};
use crate::fsutil::floor_char_boundary;
use crate::paths::{PathFailure, Workspace};

const TOOL: &str = "read_file";
const DEFAULT_MAX_BYTES: u64 = 64 * 1024;
const MAX_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Read a file from the workspace.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadFileTool;

impl ReadFileTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for ReadFileTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Read a UTF-8 text file from the workspace. Returns the file's lines numbered by default \
             (set raw=true for unnumbered content). Use start_line/end_line (1-based, inclusive) to \
             select a range and max_bytes to bound the returned content. Paths are relative to the \
             workspace root unless absolute, and must stay inside the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "File path, relative to the workspace root or absolute inside it."
                    },
                    "start_line": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "First line to return (1-based, inclusive). Defaults to 1."
                    },
                    "end_line": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Last line to return (1-based, inclusive). Defaults to end of file."
                    },
                    "max_bytes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_MAX_BYTES,
                        "description": "Maximum bytes of file content to return. Defaults to 65536."
                    },
                    "raw": {
                        "type": "boolean",
                        "description": "Return raw unnumbered content instead of numbered lines. Defaults to false."
                    }
                },
                "required": ["path"],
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
            &["path", "start_line", "end_line", "max_bytes", "raw"],
            TOOL,
        )?;
        let path = required_str(args, "path", TOOL)?;
        let start_line = optional_u64(args, "start_line", TOOL, 1, 1, u64::MAX)?;
        let end_line = optional_u64_opt(args, "end_line", TOOL, 1, u64::MAX)?;
        if let Some(end) = end_line {
            if end < start_line {
                return Err(ToolError::InvalidArguments(format!(
                    "`{TOOL}`: `end_line` ({end}) must be greater than or equal to `start_line` ({start_line})"
                )));
            }
        }
        let max_bytes =
            optional_u64(args, "max_bytes", TOOL, DEFAULT_MAX_BYTES, 1, MAX_MAX_BYTES)? as usize;
        let raw = optional_bool(args, "raw", TOOL, false)?;
        let workspace = Workspace::new(&context.workspace_root)?;
        let target = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        let metadata = fs::metadata(&target).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::NotFound(format!("file `{path}` does not exist"))
            } else {
                ToolError::Execution(format!("cannot inspect file `{path}`: {error}"))
            }
        })?;
        if !metadata.is_file() {
            return Err(ToolError::InvalidArguments(format!(
                "`{path}` is not a regular file"
            )));
        }
        let file = File::open(&target)
            .map_err(|error| ToolError::Execution(format!("cannot open file `{path}`: {error}")))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut buffer = Vec::new();
        let mut output = String::new();
        let mut used = 0usize;
        let mut line_number = 0u64;
        let mut found_any = false;
        let mut truncated = false;

        loop {
            if context.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            buffer.clear();
            let read = reader.read_until(b'\n', &mut buffer).map_err(|error| {
                ToolError::Execution(format!("cannot read file `{path}`: {error}"))
            })?;
            if read == 0 {
                break;
            }
            line_number += 1;
            if line_number < start_line {
                continue;
            }
            if let Some(end) = end_line {
                if line_number > end {
                    break;
                }
            }
            let text = std::str::from_utf8(&buffer).map_err(|_| {
                ToolError::Execution(format!(
                    "file `{path}` is not valid UTF-8 (at line {line_number})"
                ))
            })?;
            if text.contains('\0') {
                return Err(ToolError::Execution(format!(
                    "file `{path}` appears to be binary (it contains NUL bytes)"
                )));
            }
            // Strip a UTF-8 BOM from the first line so it does not pollute the
            // first numbered line.
            let text = if line_number == 1 {
                text.strip_prefix('\u{feff}').unwrap_or(text)
            } else {
                text
            };
            found_any = true;
            let remaining = max_bytes - used;

            if raw {
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                if text.len() <= remaining {
                    output.push_str(text);
                    used += text.len();
                } else {
                    if remaining > 0 {
                        let cut = floor_char_boundary(text, remaining);
                        output.push_str(&text[..cut]);
                    }
                    truncated = true;
                    break;
                }
            } else {
                let display = text.strip_suffix('\n').unwrap_or(text);
                let display = display.strip_suffix('\r').unwrap_or(display);
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                if text.len() <= remaining {
                    output.push_str(&format!("{line_number:>6}\t{display}\n"));
                    used += text.len();
                } else {
                    let cut = floor_char_boundary(display, remaining.min(display.len()));
                    output.push_str(&format!("{line_number:>6}\t{}\n", &display[..cut]));
                    truncated = true;
                    break;
                }
            }
        }

        if !found_any {
            if line_number == 0 {
                return Ok(ToolResult::success(String::new()));
            }
            return Ok(ToolResult::success(format!(
                "[no lines selected: start_line {start_line} is beyond the end of the file ({line_number} line(s))]"
            )));
        }
        if truncated {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&format!(
                "[truncated: output limited to max_bytes={max_bytes}]\n"
            ));
        }
        Ok(ToolResult::success(output))
    }
}
