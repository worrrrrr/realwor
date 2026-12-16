//! `write_file`: atomically create or replace a workspace file.

use std::fs;

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{object, reject_unknown, required_str};
use crate::fsutil::atomic_write;
use crate::paths::{path_within, same_path, strip_verbatim, PathFailure, Workspace};

const TOOL: &str = "write_file";

/// Create or overwrite a file inside the workspace.
#[derive(Clone, Copy, Debug, Default)]
pub struct WriteFileTool;

impl WriteFileTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

impl Tool for WriteFileTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Create or replace a UTF-8 text file inside the workspace. Parent directories are \
             created automatically. The write goes to a sibling temporary file first and is then \
             renamed over the target, so readers never see a partially written file. The resolved \
             path must stay inside the workspace root, including after following symlinks and \
             Windows junctions.",
            json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "File path, relative to the workspace root or absolute inside it."
                    },
                    "content": {
                        "type": "string",
                        "description": "Complete new contents of the file (UTF-8)."
                    }
                },
                "required": ["path", "content"],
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
        reject_unknown(args, &["path", "content"], TOOL)?;
        let path = required_str(args, "path", TOOL)?;
        let content = required_str(args, "content", TOOL)?;

        let workspace = Workspace::new(&context.workspace_root)?;
        let target = workspace
            .resolve(path)
            .map_err(PathFailure::into_tool_error)?;
        if same_path(&target, workspace.root()) {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: cannot write to the workspace root itself"
            )));
        }
        if let Ok(metadata) = fs::metadata(&target) {
            if metadata.is_dir() {
                return Err(ToolError::InvalidArguments(format!(
                    "`{path}` is an existing directory, not a file"
                )));
            }
        }
        let parent = target.parent().ok_or_else(|| {
            ToolError::InvalidArguments(format!("`{path}` has no parent directory"))
        })?;
        fs::create_dir_all(parent).map_err(|error| {
            ToolError::Execution(format!(
                "cannot create parent directories for `{path}`: {error}"
            ))
        })?;

        // Re-check after creating directories: a component could have been
        // swapped for a symlink/junction in the meantime.
        let canonical_parent = fs::canonicalize(parent).map_err(|error| {
            ToolError::Execution(format!(
                "cannot resolve parent directory for `{path}`: {error}"
            ))
        })?;
        let canonical_parent = strip_verbatim(canonical_parent);
        if !path_within(workspace.root(), &canonical_parent) {
            return Err(ToolError::PermissionDenied(format!(
                "parent directory of `{path}` resolves outside the workspace root"
            )));
        }
        let file_name = target
            .file_name()
            .ok_or_else(|| ToolError::InvalidArguments(format!("`{path}` does not name a file")))?;
        let final_target = canonical_parent.join(file_name);

        if context.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        atomic_write(&final_target, content.as_bytes()).map_err(|error| {
            ToolError::Execution(format!("cannot write file `{path}`: {error}"))
        })?;
        Ok(ToolResult::success(format!(
            "wrote {} byte(s) to {}",
            content.len(),
            workspace.relative(&final_target)
        )))
    }
}
