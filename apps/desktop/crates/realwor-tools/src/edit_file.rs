//! `edit_file`: deterministic exact-string replacement in a workspace file.

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{object, optional_bool, reject_unknown, required_str};
use crate::fsutil::{atomic_write, read_editable_text};
use crate::paths::{PathFailure, Workspace};

const TOOL: &str = "edit_file";

/// Replace an exact string in a workspace file.
#[derive(Clone, Copy, Debug, Default)]
pub struct EditFileTool;

impl EditFileTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for EditFileTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Edit a UTF-8 text file by replacing an exact literal string. By default `old_string` \
             must occur exactly once in the file; if it occurs more than once the edit is rejected \
             unless replace_all=true. No fuzzy matching or regular expressions are used. The file \
             is written atomically and a UTF-8 BOM is preserved. The resolved path must stay \
             inside the workspace root.",
            json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "File path, relative to the workspace root or absolute inside it."
                    },
                    "old_string": {
                        "type": "string",
                        "description": "Exact text to find, including whitespace and line breaks."
                    },
                    "new_string": {
                        "type": "string",
                        "description": "Replacement text. Must differ from old_string."
                    },
                    "replace_all": {
                        "type": "boolean",
                        "description": "Replace every occurrence instead of requiring a unique match. Defaults to false."
                    }
                },
                "required": ["path", "old_string", "new_string"],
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
            &["path", "old_string", "new_string", "replace_all"],
            TOOL,
        )?;
        let path = required_str(args, "path", TOOL)?;
        let old_string = required_str(args, "old_string", TOOL)?;
        let new_string = required_str(args, "new_string", TOOL)?;
        let replace_all = optional_bool(args, "replace_all", TOOL, false)?;

        if old_string.is_empty() {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `old_string` must not be empty"
            )));
        }
        if old_string == new_string {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `old_string` and `new_string` are identical; nothing to change"
            )));
        }

        let workspace = Workspace::new(&context.workspace_root)?;
        let target = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        let file = read_editable_text(&target, path)?;
        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }

        let occurrences = file.text.matches(old_string).count();
        if occurrences == 0 {
            return Ok(ToolResult::error(format!(
                "`old_string` was not found in `{path}`; no changes were made"
            )));
        }
        if occurrences > 1 && !replace_all {
            return Ok(ToolResult::error(format!(
                "`old_string` occurs {occurrences} times in `{path}`; include more surrounding \
                 context to make it unique, or set replace_all=true"
            )));
        }
        let replaced = if replace_all { occurrences } else { 1 };
        let updated = if replace_all {
            file.text.replace(old_string, new_string)
        } else {
            file.text.replacen(old_string, new_string, 1)
        };

        let mut bytes = Vec::with_capacity(updated.len() + if file.bom { 3 } else { 0 });
        if file.bom {
            bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        bytes.extend_from_slice(updated.as_bytes());

        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        atomic_write(&target, &bytes).map_err(|error| {
            ToolError::Execution(format!("cannot write file `{path}`: {error}"))
        })?;
        Ok(ToolResult::success(format!(
            "replaced {replaced} occurrence(s) in {path}"
        )))
    }
}
