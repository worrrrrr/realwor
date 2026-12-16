//! Concrete filesystem, shell and git tools for the Realwor agent runtime.
//!
//! Every type here implements the synchronous, object-safe
//! [`realwor_agent_core::Tool`] contract and advertises a JSON schema through
//! [`ToolSpec`]. The runtime is expected to evaluate permissions *before*
//! calling a tool; these tools contain no permission prompts and no approval
//! policy. They do, however, defend their own workspace boundary: every
//! filesystem path, glob/grep search root, shell working directory and git
//! path is resolved against [`ToolContext::workspace_root`] and rejected when
//! it escapes (including via `..`, symlinks, dangling symlinks and Windows
//! junctions).
//!
//! # Tools
//!
//! | Name | Type | Purpose |
//! | --- | --- | --- |
//! | `read_file` | [`ReadFileTool`] | Read a UTF-8 text file, with line range and byte budget |
//! | `write_file` | [`WriteFileTool`] | Atomically create or replace a file (creates parent dirs) |
//! | `edit_file` | [`EditFileTool`] | Exact string replacement with a uniqueness check |
//! | `list_dir` | [`ListDirTool`] | Bounded, deterministic directory listing |
//! | `glob` | [`GlobTool`] | Bounded glob over workspace files |
//! | `grep` | [`GrepTool`] | Literal or pure-Rust regex search over text files |
//! | `shell` | [`ShellTool`] | Run a command with cwd, timeout and bounded output |
//! | `git` | [`GitTool`] | Read-only `status` / `diff` / `log` via the git CLI |
//!
//! [`all_tools`] returns one boxed instance of each tool; [`tool_specs`]
//! returns their schemas. Individual tools are cheap, stateless values (except
//! [`GitTool`], which stores the git program name and is still cheap to
//! clone).
//!
//! # Error conventions
//!
//! * Malformed arguments and cancellation are returned as
//!   [`ToolError::InvalidArguments`] and [`ToolError::Cancelled`].
//! * Workspace escape is [`ToolError::PermissionDenied`]; missing files
//!   referenced directly are [`ToolError::NotFound`].
//! * Operational failures the model can react to are returned in-band as
//!   `Ok(ToolResult { is_error: true, .. })`: non-zero shell/git exit codes,
//!   timeouts, missing `git`, failed edits, unreadable or binary files in
//!   snapshot searches.
//!
//! # Limitations
//!
//! * File tools only handle UTF-8 text; `read_file`/`edit_file` reject invalid
//!   UTF-8 and NUL bytes. `write_file` writes the exact bytes of its string.
//! * `write_file`/`edit_file` use a sibling temporary file plus rename. That is
//!   atomic on Unix and replaces the destination on Windows, but a crash leaves
//!   a temporary file behind and the parent directory fsync is Unix-only.
//! * Path containment is checked immediately before use; a hostile process
//!   concurrently replacing workspace directories is outside the threat model
//!   (there is no OS sandbox or directory handle pinning). Pre-existing hard
//!   links inside the workspace cannot be detected by path resolution and are
//!   outside the threat model as well.
//! * `read_file` bounds returned output with `max_bytes`, but it buffers one
//!   line at a time; an extremely long single line is read fully before it is
//!   truncated. `grep` buffers up to 8 MiB per file and `edit_file` up to
//!   16 MiB.
//! * `shell` and `git` kill only the direct child on timeout/cancellation. On
//!   Windows a shell command that spawned grandchildren may leave them running;
//!   output reader threads are detached after a grace period so the tool call
//!   cannot hang on inherited pipe handles. Commands are not OS-sandboxed once
//!   started.
//! * `glob` and `grep` do not follow symlinks or junctions and skip `.git`
//!   directories in recursive searches, but they do not implement `.gitignore`
//!   filtering or hidden-file rules.
//! * `git` requires git on `PATH` (or a configured program); when it is missing
//!   the call returns an in-band error result. `git` searches upward for a
//!   repository from the workspace root, like the CLI itself.

mod args;
mod fsutil;
mod paths;
mod process;

pub mod edit_file;
pub mod git;
pub mod glob;
pub mod grep;
pub mod list_dir;
pub mod read_file;
pub mod shell;
pub mod write_file;

pub use edit_file::EditFileTool;
pub use git::GitTool;
pub use glob::GlobTool;
pub use grep::GrepTool;
pub use list_dir::ListDirTool;
pub use read_file::ReadFileTool;
pub use shell::ShellTool;
pub use write_file::WriteFileTool;

use realwor_agent_core::{Tool, ToolSpec};

/// Create one instance of every built-in tool.
///
/// The returned vector is ordered `read_file`, `write_file`, `edit_file`,
/// `list_dir`, `glob`, `grep`, `shell`, `git`.
pub fn all_tools() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(ReadFileTool::new()),
        Box::new(WriteFileTool::new()),
        Box::new(EditFileTool::new()),
        Box::new(ListDirTool::new()),
        Box::new(GlobTool::new()),
        Box::new(GrepTool::new()),
        Box::new(ShellTool::new()),
        Box::new(GitTool::new()),
    ]
}

/// The [`ToolSpec`] (name, description, JSON schema) of every built-in tool.
pub fn tool_specs() -> Vec<ToolSpec> {
    all_tools().iter().map(|tool| tool.spec()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_tools_have_expected_names_in_order() {
        let tools = all_tools();
        let names: Vec<String> = tools.iter().map(|tool| tool.spec().name).collect();
        assert_eq!(
            names,
            vec![
                "read_file",
                "write_file",
                "edit_file",
                "list_dir",
                "glob",
                "grep",
                "shell",
                "git"
            ]
        );
        let specs = tool_specs();
        assert_eq!(specs.len(), 8);
        for spec in specs {
            assert_eq!(spec.parameters["type"], "object");
            assert_eq!(spec.parameters["additionalProperties"], false);
            assert!(spec.parameters["properties"].is_object());
            assert!(!spec.description.is_empty());
        }
    }
}
