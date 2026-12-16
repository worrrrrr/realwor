//! `shell`: run a command with a working directory, timeout and bounded output.
//!
//! Two execution modes are supported:
//!
//! * **Direct** — when `args` is supplied (even an empty array) or `shell` is
//!   `"none"`, `command` is executed as a program with the given argument
//!   vector. No shell is involved and no argument is parsed or interpolated.
//! * **Shell** — otherwise `command` is passed as the single script argument to
//!   the selected shell (`cmd.exe /D /C`, `powershell.exe -NoProfile
//!   -NonInteractive -Command`, `pwsh ...`, `sh -c`, or `bash -c`). This
//!   deliberately enables shell syntax in the caller-supplied command string;
//!   the tool never concatenates other arguments into a command line.

use std::ffi::OsString;
use std::fs;
use std::time::Duration;

use realwor_agent_core::{Tool, ToolContext, ToolError, ToolResult, ToolSpec};
use serde_json::json;

use crate::args::{
    object, optional_str, optional_string_array, optional_u64, reject_unknown, required_str,
};
use crate::paths::{PathFailure, Workspace};
use crate::process::{exit_code_text, run_process, CommandSpec, ProcessRunError};

const TOOL: &str = "shell";
const DEFAULT_TIMEOUT_SECS: u64 = 60;
const MAX_TIMEOUT_SECS: u64 = 3600;
const DEFAULT_MAX_OUTPUT_BYTES: u64 = 64 * 1024;
const MAX_MAX_OUTPUT_BYTES: u64 = 1024 * 1024;

/// Run a command in the workspace.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShellTool;

impl ShellTool {
    /// Create the tool.
    pub fn new() -> Self {
        Self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShellKind {
    Auto,
    None,
    Cmd,
    PowerShell,
    Pwsh,
    Sh,
    Bash,
}

impl ShellKind {
    fn parse(text: &str) -> Result<Self, ToolError> {
        match text {
            "auto" => Ok(Self::Auto),
            "none" => Ok(Self::None),
            "cmd" => Ok(Self::Cmd),
            "powershell" => Ok(Self::PowerShell),
            "pwsh" => Ok(Self::Pwsh),
            "sh" => Ok(Self::Sh),
            "bash" => Ok(Self::Bash),
            other => Err(ToolError::InvalidArguments(format!(
                "`{TOOL}`: unknown `shell` value `{other}`; expected one of: auto, none, cmd, \
                 powershell, pwsh, sh, bash"
            ))),
        }
    }
}

fn invalid(message: impl Into<String>) -> ToolError {
    ToolError::InvalidArguments(format!("`{TOOL}`: {}", message.into()))
}

impl Tool for ShellTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL,
            "Run a command in the workspace and return its exit code, stdout and stderr. If `args` \
             is supplied (even as an empty array), `command` is executed directly with that \
             argument vector and no shell is involved. Without `args`, `command` is run through \
             the platform shell: cmd.exe on Windows by default, sh on Unix, or the shell selected \
             by `shell` (cmd, powershell, pwsh, sh, bash, or none for direct execution with no \
             arguments). `cwd` must stay inside the workspace. The command is terminated after \
             `timeout_secs` (default 60) and output is capped at `max_output_bytes` (default \
             65536) across stdout and stderr combined. Note that this is not an OS sandbox: once \
             started, the child process is not restricted to the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "command": {
                        "type": "string",
                        "description": "Program name/path (when args is supplied, or shell=none), or a shell command line (otherwise)."
                    },
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Arguments passed directly to `command` without a shell. When present, `shell` must be omitted, `auto`, or `none`."
                    },
                    "cwd": {
                        "type": "string",
                        "description": "Working directory, relative to the workspace root or absolute inside it. Defaults to the workspace root."
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_TIMEOUT_SECS,
                        "description": "Kill the command after this many seconds. Defaults to 60."
                    },
                    "max_output_bytes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_MAX_OUTPUT_BYTES,
                        "description": "Maximum captured stdout+stderr bytes (truncated beyond this). Defaults to 65536."
                    },
                    "shell": {
                        "type": "string",
                        "enum": ["auto", "none", "cmd", "powershell", "pwsh", "sh", "bash"],
                        "description": "Shell used when `args` is absent. `auto` uses cmd.exe on Windows and sh elsewhere. Defaults to auto."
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
                "args",
                "cwd",
                "timeout_secs",
                "max_output_bytes",
                "shell",
            ],
            TOOL,
        )?;
        let command = required_str(args, "command", TOOL)?;
        if command.trim().is_empty() {
            return Err(invalid("`command` must not be empty"));
        }
        let explicit_args = optional_string_array(args, "args", TOOL)?;
        let cwd_arg = optional_str(args, "cwd", TOOL)?.unwrap_or(".");
        let timeout_secs = optional_u64(
            args,
            "timeout_secs",
            TOOL,
            DEFAULT_TIMEOUT_SECS,
            1,
            MAX_TIMEOUT_SECS,
        )?;
        let max_output_bytes = optional_u64(
            args,
            "max_output_bytes",
            TOOL,
            DEFAULT_MAX_OUTPUT_BYTES,
            1,
            MAX_MAX_OUTPUT_BYTES,
        )? as usize;
        let shell = match optional_str(args, "shell", TOOL)? {
            Some(text) => ShellKind::parse(text)?,
            None => ShellKind::Auto,
        };

        let (program, program_args) = match (explicit_args, shell) {
            (Some(list), ShellKind::Auto | ShellKind::None) => (
                command.to_owned(),
                list.into_iter().map(OsString::from).collect::<Vec<_>>(),
            ),
            (Some(_), other) => {
                return Err(invalid(format!(
                    "`shell` is `{other:?}`, but when `args` is supplied the command is executed \
                     directly; omit `shell` or set it to `none`"
                )))
            }
            (None, ShellKind::None) => (command.to_owned(), Vec::new()),
            (None, ShellKind::Auto) => {
                if cfg!(windows) {
                    (
                        String::from("cmd.exe"),
                        vec![
                            OsString::from("/D"),
                            OsString::from("/C"),
                            OsString::from(command),
                        ],
                    )
                } else {
                    (
                        String::from("sh"),
                        vec![OsString::from("-c"), OsString::from(command)],
                    )
                }
            }
            (None, ShellKind::Cmd) => {
                if cfg!(windows) {
                    (
                        String::from("cmd.exe"),
                        vec![
                            OsString::from("/D"),
                            OsString::from("/C"),
                            OsString::from(command),
                        ],
                    )
                } else {
                    return Err(invalid(
                        "`shell: \"cmd\"` is only supported on Windows; use `sh` or `bash`",
                    ));
                }
            }
            (None, ShellKind::PowerShell) => {
                if cfg!(windows) {
                    (
                        String::from("powershell.exe"),
                        vec![
                            OsString::from("-NoLogo"),
                            OsString::from("-NoProfile"),
                            OsString::from("-NonInteractive"),
                            OsString::from("-Command"),
                            OsString::from(command),
                        ],
                    )
                } else {
                    return Err(invalid(
                        "`shell: \"powershell\"` is only supported on Windows; use `sh` or `bash`",
                    ));
                }
            }
            (None, ShellKind::Pwsh) => {
                if cfg!(windows) {
                    (
                        String::from("pwsh"),
                        vec![
                            OsString::from("-NoLogo"),
                            OsString::from("-NoProfile"),
                            OsString::from("-NonInteractive"),
                            OsString::from("-Command"),
                            OsString::from(command),
                        ],
                    )
                } else {
                    return Err(invalid(
                        "`shell: \"pwsh\"` is only supported on Windows; use `sh` or `bash`",
                    ));
                }
            }
            (None, ShellKind::Sh) => {
                if cfg!(windows) {
                    return Err(invalid(
                        "`shell: \"sh\"` is not supported on Windows; use `cmd` or `powershell`",
                    ));
                }
                (
                    String::from("sh"),
                    vec![OsString::from("-c"), OsString::from(command)],
                )
            }
            (None, ShellKind::Bash) => {
                if cfg!(windows) {
                    return Err(invalid(
                        "`shell: \"bash\"` is not supported on Windows; use `cmd` or `powershell`",
                    ));
                }
                (
                    String::from("bash"),
                    vec![OsString::from("-c"), OsString::from(command)],
                )
            }
        };

        let workspace = Workspace::new(&context.workspace_root)?;
        let cwd = workspace
            .resolve(cwd_arg)
            .map_err(PathFailure::into_tool_error)?;
        let metadata = fs::metadata(&cwd).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolError::NotFound(format!("working directory `{cwd_arg}` does not exist"))
            } else {
                ToolError::Execution(format!(
                    "cannot inspect working directory `{cwd_arg}`: {error}"
                ))
            }
        })?;
        if !metadata.is_dir() {
            return Err(invalid(format!(
                "working directory `{cwd_arg}` is not a directory"
            )));
        }

        let spec = CommandSpec {
            program: OsString::from(&program),
            args: program_args,
            cwd,
            envs: Vec::new(),
            timeout: Duration::from_secs(timeout_secs),
            max_output_bytes,
        };
        let output = match run_process(&spec, &context.cancellation) {
            Ok(output) => output,
            Err(ProcessRunError::Cancelled) => return Err(ToolError::Cancelled),
            Err(ProcessRunError::Spawn { program, source }) => {
                let hint = if source.kind() == std::io::ErrorKind::NotFound {
                    " (program not found; check the command name and PATH)"
                } else {
                    ""
                };
                return Ok(ToolResult::error(format!(
                    "failed to start program `{program}`: {source}{hint}"
                )));
            }
            Err(ProcessRunError::Wait { program, source }) => {
                return Err(ToolError::Execution(format!(
                    "failed waiting for program `{program}`: {source}"
                )))
            }
        };

        let mut content = String::new();
        if output.timed_out {
            content.push_str(&format!(
                "command timed out after {timeout_secs}s; the process was terminated\n"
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
