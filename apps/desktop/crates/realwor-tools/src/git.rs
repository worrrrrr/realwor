//! `git`: read-only `status`, `diff` and `log` through the git CLI.
//!
//! Only these three fixed, non-destructive operations are supported. No
//! arbitrary git arguments are accepted, so the tool cannot commit, reset,
//! checkout, clean, push or otherwise modify a repository. If the `git`
//! executable is missing, the tool returns an in-band error result explaining
//! that git was not found (it never panics).

use std::ffi::OsString;
use std::time::Duration;

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{
    object, optional_bool, optional_str, optional_u64, reject_unknown, required_str,
};
use crate::paths::{PathFailure, Workspace};
use crate::process::{exit_code_text, run_process, CommandSpec, ProcessRunError};

const TOOL: &str = "git";
const DEFAULT_MAX_COUNT: u64 = 20;
const MAX_MAX_COUNT: u64 = 200;
const DEFAULT_MAX_OUTPUT_BYTES: u64 = 64 * 1024;
const MAX_MAX_OUTPUT_BYTES: u64 = 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 600;

/// Run read-only git commands in the workspace.
#[derive(Clone, Debug)]
pub struct GitTool {
    program: OsString,
}

impl Default for GitTool {
    fn default() -> Self {
        Self::new()
    }
}

impl GitTool {
    /// Create the tool using `git` from `PATH`.
    pub fn new() -> Self {
        Self {
            program: OsString::from("git"),
        }
    }

    /// Create the tool with a specific git executable (mainly for testing the
    /// missing-git behavior).
    pub fn with_program(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitCommand {
    Status,
    Diff,
    Log,
}

impl GitCommand {
    fn parse(text: &str) -> Result<Self, ToolError> {
        match text {
            "status" => Ok(Self::Status),
            "diff" => Ok(Self::Diff),
            "log" => Ok(Self::Log),
            other => Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: unknown command `{other}`; expected one of: status, diff, log"
            ))),
        }
    }
}

impl Tool for GitTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Run a read-only git command in the workspace and return its exit code, stdout and \
             stderr. `status` runs `git status --short --branch`; `diff` runs `git diff` (with \
             `--cached` when staged=true); `log` runs `git log --oneline --decorate -n \
             <max_count>`. An optional `path` restricts the command to that file or directory \
             (inside the workspace). Destructive or mutating git operations are not available. If \
             git is not installed, the result is an error explaining that git was not found.",
            json!({
                "type": "object",
                "properties": {
                    "command": {
                        "type": "string",
                        "enum": ["status", "diff", "log"],
                        "description": "Read-only git operation to run."
                    },
                    "path": {
                        "type": "string",
                        "description": "Optional file or directory (inside the workspace) to restrict the command to."
                    },
                    "staged": {
                        "type": "boolean",
                        "description": "For `diff` only: show staged changes (`--cached`). Defaults to false."
                    },
                    "max_count": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_MAX_COUNT,
                        "description": "For `log` only: number of commits to show. Defaults to 20."
                    },
                    "max_output_bytes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_MAX_OUTPUT_BYTES,
                        "description": "Maximum captured stdout+stderr bytes. Defaults to 65536."
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_TIMEOUT_SECS,
                        "description": "Kill git after this many seconds. Defaults to 30."
                    }
                },
                "required": ["command"],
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
            &[
                "command",
                "path",
                "staged",
                "max_count",
                "max_output_bytes",
                "timeout_secs",
            ],
            TOOL,
        )?;
        let command = GitCommand::parse(required_str(args, "command", TOOL)?)?;
        let path_arg = optional_str(args, "path", TOOL)?;
        let staged = optional_bool(args, "staged", TOOL, false)?;
        if staged && command != GitCommand::Diff {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `staged` is only valid with `command: \"diff\"`"
            )));
        }
        let max_count = optional_u64(args, "max_count", TOOL, DEFAULT_MAX_COUNT, 1, MAX_MAX_COUNT)?;
        if args.contains_key("max_count") && command != GitCommand::Log {
            return Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: `max_count` is only valid with `command: \"log\"`"
            )));
        }
        let max_output_bytes = optional_u64(
            args,
            "max_output_bytes",
            TOOL,
            DEFAULT_MAX_OUTPUT_BYTES,
            1,
            MAX_MAX_OUTPUT_BYTES,
        )? as usize;
        let timeout_secs = optional_u64(
            args,
            "timeout_secs",
            TOOL,
            DEFAULT_TIMEOUT_SECS,
            1,
            MAX_TIMEOUT_SECS,
        )?;

        let workspace = Workspace::new(&context.workspace_root)?;
        let pathspec = match path_arg {
            None => None,
            Some(path) => {
                let resolved = workspace
                    .resolve(path)
                    .map_err(PathFailure::into_tool_error)?;
                let relative = resolved.strip_prefix(workspace.root()).map_err(|_| {
                    ToolError::PermissionDenied(format!(
                        "path `{path}` is outside the workspace root"
                    ))
                })?;
                if relative.as_os_str().is_empty() {
                    Some(".".to_owned())
                } else {
                    Some(relative.to_string_lossy().replace('\\', "/"))
                }
            }
        };

        let mut git_args: Vec<OsString> = vec![
            OsString::from("-c"),
            OsString::from("color.ui=false"),
            OsString::from("-c"),
            OsString::from("log.showSignature=false"),
            OsString::from("--no-pager"),
        ];
        match command {
            GitCommand::Status => {
                git_args.push(OsString::from("status"));
                git_args.push(OsString::from("--short"));
                git_args.push(OsString::from("--branch"));
            }
            GitCommand::Diff => {
                git_args.push(OsString::from("diff"));
                git_args.push(OsString::from("--no-ext-diff"));
                git_args.push(OsString::from("--no-textconv"));
                git_args.push(OsString::from("--no-color"));
                if staged {
                    git_args.push(OsString::from("--cached"));
                }
            }
            GitCommand::Log => {
                git_args.push(OsString::from("log"));
                git_args.push(OsString::from("--no-color"));
                git_args.push(OsString::from("--oneline"));
                git_args.push(OsString::from("--decorate=short"));
                git_args.push(OsString::from("-n"));
                git_args.push(OsString::from(max_count.to_string()));
            }
        }
        if let Some(pathspec) = &pathspec {
            git_args.push(OsString::from("--"));
            git_args.push(OsString::from(pathspec));
        }

        let spec = CommandSpec {
            program: self.program.clone(),
            args: git_args,
            cwd: workspace.root().to_path_buf(),
            envs: vec![
                (OsString::from("GIT_OPTIONAL_LOCKS"), OsString::from("0")),
                (OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0")),
                (OsString::from("GIT_PAGER"), OsString::from("cat")),
            ],
            timeout: Duration::from_secs(timeout_secs),
            max_output_bytes,
        };
        let output = match run_process(&spec, &context.cancellation) {
            Ok(output) => output,
            Err(ProcessRunError::Cancelled) => return Err(ToolError::Cancelled),
            Err(ProcessRunError::Spawn { program, source }) => {
                if source.kind() == std::io::ErrorKind::NotFound {
                    return Ok(ToolResult::error(format!(
                        "git is not available: executable `{program}` was not found. Install git \
                         and make sure it is on PATH."
                    )));
                }
                return Ok(ToolResult::error(format!(
                    "failed to start git executable `{program}`: {source}"
                )));
            }
            Err(ProcessRunError::Wait { program, source }) => {
                return Err(ToolError::Execution(format!(
                    "failed waiting for git executable `{program}`: {source}"
                )))
            }
        };

        let mut content = String::new();
        if output.timed_out {
            content.push_str(&format!(
                "git timed out after {timeout_secs}s; the process was terminated\n"
            ));
        }
        content.push_str(&format!("exit_code: {}\n", exit_code_text(&output.status)));
        content.push_str("stdout:\n");
        content.push_str(&output.stdout);
        if !output.stdout.is_empty() && !output.stdout.ends_with('\n') {
            content.push('\n');
        }
        if output.stdout_truncated {
            content.push_str("[stdout truncated at max_output_bytes]\n");
        }
        content.push_str("stderr:\n");
        content.push_str(&output.stderr);
        if !output.stderr.is_empty() && !output.stderr.ends_with('\n') {
            content.push('\n');
        }
        if output.stderr_truncated {
            content.push_str("[stderr truncated at max_output_bytes]\n");
        }
        if output.timed_out || !output.status.success() {
            Ok(ToolResult::error(content))
        } else {
            Ok(ToolResult::success(content))
        }
    }
}
