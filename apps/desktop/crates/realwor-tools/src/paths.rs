//! Workspace path resolution and containment checks.
//!
//! Every filesystem and command tool in this crate resolves its path arguments
//! through [`Workspace`]. Resolution relies on
//! [`PermissionPolicy::canonicalize_path`], which canonicalizes every existing
//! path prefix before applying `..`, follows dangling symlinks manually, and
//! therefore also follows Windows junctions. The resolved path is then checked
//! component-wise against the canonical workspace root (case-insensitively on
//! Windows). Tools operate on the resolved path, not on the raw argument, so a
//! symlink or junction component can never redirect a write outside the
//! workspace.
//!
//! This mirrors (and deliberately reuses) the resolution rules of the
//! permission layer. It is a defense-in-depth boundary inside the tools, not a
//! replacement for the runtime's permission policy.

use std::fs;
use std::path::{Component, Path, PathBuf};

use realwor_agent_core::{PermissionMode, PermissionPolicy, ToolError};

/// Reason a requested path was rejected or could not be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PathFailure {
    /// The argument is syntactically unusable.
    Invalid(String),
    /// The resolved path escapes the workspace.
    Outside(String),
    /// The filesystem failed while resolving or inspecting the path.
    Io(String),
}

impl PathFailure {
    /// Convert into the tool error surfaced to the runtime/model.
    pub(crate) fn into_tool_error(self) -> ToolError {
        match self {
            Self::Invalid(message) => ToolError::InvalidArguments(message),
            Self::Outside(message) => ToolError::PermissionDenied(message),
            Self::Io(message) => ToolError::Execution(message),
        }
    }
}

/// Canonical workspace root plus resolution helpers.
#[derive(Clone, Debug)]
pub(crate) struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// Resolve the workspace root. It must exist and be a directory.
    pub(crate) fn new(root: &Path) -> Result<Self, ToolError> {
        let canonical = fs::canonicalize(root).map_err(|error| {
            ToolError::Execution(format!(
                "cannot resolve workspace root {}: {error}",
                root.display()
            ))
        })?;
        let root = strip_verbatim(canonical);
        let metadata = fs::metadata(&root).map_err(|error| {
            ToolError::Execution(format!(
                "cannot read workspace root {}: {error}",
                root.display()
            ))
        })?;
        if !metadata.is_dir() {
            return Err(ToolError::Execution(format!(
                "workspace root {} is not a directory",
                root.display()
            )));
        }
        Ok(Self { root })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a user-supplied path against the workspace root.
    ///
    /// Relative paths are joined to the root. The final path does not need to
    /// exist, but every existing prefix is canonicalized first. Escaping the
    /// workspace (directly, via `..`, via symlink, via Windows junction, or via
    /// a dangling symlink) is rejected with [`PathFailure::Outside`].
    pub(crate) fn resolve(&self, requested: &str) -> Result<PathBuf, PathFailure> {
        if requested.is_empty() {
            return Err(PathFailure::Invalid("path must not be empty".into()));
        }
        if requested.contains('\0') {
            return Err(PathFailure::Invalid(
                "path must not contain a NUL byte".into(),
            ));
        }
        let raw = Path::new(requested);
        // On Windows a path such as `C:foo` or `\foo` has a prefix/root but is
        // not absolute; `PathBuf::join` would silently swap roots. Reject those
        // forms instead of guessing what the caller meant.
        if !raw.is_absolute()
            && raw
                .components()
                .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
        {
            return Err(PathFailure::Invalid(format!(
                "path `{requested}` is root-relative or drive-relative; use a relative path or a fully absolute path"
            )));
        }

        let policy =
            PermissionPolicy::new(PermissionMode::ReadOnly, &self.root).map_err(|error| {
                PathFailure::Io(format!(
                    "cannot prepare workspace root {}: {error}",
                    self.root.display()
                ))
            })?;
        let resolved = policy.canonicalize_path(raw).map_err(|error| {
            PathFailure::Invalid(format!("cannot resolve path `{requested}`: {error}"))
        })?;
        if !path_within(&self.root, &resolved) {
            return Err(PathFailure::Outside(format!(
                "path `{requested}` resolves to {} which is outside the workspace root {}",
                resolved.display(),
                self.root.display()
            )));
        }
        Ok(resolved)
    }

    /// Display a resolved path relative to the workspace root, using `/` as the
    /// separator. The root itself is displayed as `.`.
    pub(crate) fn relative(&self, resolved: &Path) -> String {
        match resolved.strip_prefix(&self.root) {
            Ok(relative) if relative.as_os_str().is_empty() => ".".into(),
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => resolved.to_string_lossy().replace('\\', "/"),
        }
    }
}

/// Remove the Windows verbatim (`\\?\`) prefix that `canonicalize` returns.
pub(crate) fn strip_verbatim(path: PathBuf) -> PathBuf {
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

#[cfg(windows)]
fn component_key(component: Component<'_>) -> String {
    component.as_os_str().to_string_lossy().to_lowercase()
}

/// Component-wise containment check (case-insensitive on Windows).
pub(crate) fn path_within(root: &Path, candidate: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut root_components = root.components().map(component_key);
        let mut candidate_components = candidate.components().map(component_key);
        loop {
            match root_components.next() {
                None => return true,
                Some(root_component) => {
                    if candidate_components.next().as_deref() != Some(root_component.as_str()) {
                        return false;
                    }
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        candidate.starts_with(root)
    }
}

/// Path equality that matches platform semantics (case-insensitive on
/// Windows). Used to detect whether a directory entry resolved through a
/// symlink or junction.
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        path_within(left, right) && path_within(right, left)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn containment_is_component_wise() {
        assert!(path_within(Path::new("/ws"), Path::new("/ws/a/b")));
        assert!(path_within(Path::new("/ws"), Path::new("/ws")));
        assert!(!path_within(Path::new("/ws"), Path::new("/ws2/a")));
        assert!(!path_within(Path::new("/ws"), Path::new("/other")));
    }

    #[test]
    #[cfg(windows)]
    fn verbatim_prefix_is_stripped() {
        assert_eq!(
            strip_verbatim(PathBuf::from(r"\\?\C:\work")),
            PathBuf::from(r"C:\work")
        );
    }
}
