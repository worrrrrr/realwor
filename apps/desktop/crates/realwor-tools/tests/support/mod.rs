//! Shared test support.
//!
//! Temporary workspaces live under the Cargo target directory (never the
//! system temp directory), so tests stay inside the repository workspace.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use realwor_agent_core::{Tool, ToolContext, ToolError};
use serde_json::Value;

static NEXT_WORKSPACE: AtomicU64 = AtomicU64::new(0);

fn normalize(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest.to_owned());
        }
    }
    path
}

/// Cargo target directory for the desktop workspace.
pub fn target_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("CARGO_TARGET_DIR") {
        let configured = PathBuf::from(value);
        if configured.is_absolute() {
            return configured;
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
}

/// A temporary workspace plus a sibling directory outside of it.
pub struct TempWorkspace {
    pub base: PathBuf,
    pub workspace: PathBuf,
    pub outside: PathBuf,
}

impl TempWorkspace {
    pub fn new(label: &str) -> Self {
        let unique = NEXT_WORKSPACE.fetch_add(1, Ordering::Relaxed);
        let base = target_dir()
            .join("realwor-tools-tests")
            .join(format!("{}-{label}-{unique}", std::process::id()));
        let workspace = base.join("ws");
        let outside = base.join("outside");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let base = normalize(fs::canonicalize(&base).unwrap());
        let workspace = base.join("ws");
        let outside = base.join("outside");
        Self {
            base,
            workspace,
            outside,
        }
    }

    pub fn context(&self) -> ToolContext {
        ToolContext::new(&self.workspace)
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.workspace.join(relative)
    }

    pub fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }

    pub fn write_bytes(&self, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    pub fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.path(relative)).unwrap()
    }

    pub fn outside_write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.outside.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// Call a tool and require a successful result, returning its content.
pub fn ok(tool: &dyn Tool, context: &ToolContext, arguments: Value) -> String {
    let result = tool
        .call(arguments, context)
        .expect("expected a ToolResult, got a ToolError");
    assert!(
        !result.is_error,
        "expected success, got in-band error: {}",
        result.content
    );
    result.content
}

/// Call a tool and require an in-band error result, returning its content.
pub fn in_band_error(tool: &dyn Tool, context: &ToolContext, arguments: Value) -> String {
    let result = tool
        .call(arguments, context)
        .expect("expected an in-band error ToolResult, got a ToolError");
    assert!(
        result.is_error,
        "expected an in-band error, got success: {}",
        result.content
    );
    result.content
}

/// Call a tool and require a `ToolError`.
pub fn tool_error(tool: &dyn Tool, context: &ToolContext, arguments: Value) -> ToolError {
    match tool.call(arguments, context) {
        Ok(result) => panic!(
            "expected ToolError, got ToolResult(is_error={}): {}",
            result.is_error, result.content
        ),
        Err(error) => error,
    }
}

/// Path of the currently running integration-test executable. Tests use it as
/// a portable child process with deterministic stdout/stderr/exit behavior.
pub fn current_test_exe() -> String {
    std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// Create a directory symlink (Unix) or symlink/junction (Windows).
pub fn try_link_dir(link: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => Ok(()),
            Err(symlink_error) => {
                // Junctions do not require the symlink privilege on Windows.
                let output = std::process::Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .arg(link)
                    .arg(target)
                    .output()?;
                if output.status.success() {
                    Ok(())
                } else {
                    Err(std::io::Error::other(format!(
                        "symlink_dir failed: {symlink_error}; mklink /J failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    )))
                }
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (link, target);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks are not supported on this platform",
        ))
    }
}

/// Create a Windows directory junction explicitly with `mklink /J`.
#[cfg(windows)]
pub fn try_create_junction(link: &Path, target: &Path) -> std::io::Result<()> {
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "mklink /J failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// Create a file symlink (may require privileges on Windows).
pub fn try_link_file(link: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (link, target);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks are not supported on this platform",
        ))
    }
}
