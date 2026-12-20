//! OS-appropriate app data and workspace directories for the desktop app.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::cli::Args;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub workspace: PathBuf,
    pub log_file: PathBuf,
    pub lock_file: PathBuf,
    pub browser_profile: PathBuf,
}

impl AppPaths {
    pub fn resolve(args: &Args) -> Result<Self, String> {
        let data_dir = args
            .data_dir
            .clone()
            .or_else(|| env_path("PERSONAL_AGENT_HOME"))
            .unwrap_or_else(default_data_dir);
        let workspace = args
            .workspace
            .clone()
            .or_else(|| env_path("PERSONAL_AGENT_WORKSPACE"))
            .unwrap_or_else(default_workspace);

        let data_dir = ensure_directory(&data_dir, "data directory")?;
        let workspace = ensure_directory(&workspace, "workspace")?;
        let log_file = data_dir.join("desktop.log");
        let lock_file = data_dir.join("desktop.lock");
        let browser_profile = data_dir.join("browser-profile");
        Ok(AppPaths {
            data_dir,
            workspace,
            log_file,
            lock_file,
            browser_profile,
        })
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn ensure_directory(path: &Path, label: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(path)
        .map_err(|error| format!("cannot create {label} {}: {error}", path.display()))?;
    let canonical = fs::canonicalize(path)
        .map_err(|error| format!("cannot resolve {label} {}: {error}", path.display()))?;
    Ok(strip_verbatim(canonical))
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(home) = env_path("USERPROFILE") {
            return Some(home);
        }
        if let (Some(drive), Some(path)) = (env_path("HOMEDRIVE"), env_path("HOMEPATH")) {
            return Some(drive.join(path));
        }
        None
    }
    #[cfg(not(windows))]
    {
        env_path("HOME")
    }
}

fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(base) = env_path("LOCALAPPDATA").or_else(|| env_path("APPDATA")) {
            return base.join("PersonalAgent");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home_dir() {
            return home.join("Library/Application Support/PersonalAgent");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(base) = env_path("XDG_DATA_HOME") {
            return base.join("personal-agent");
        }
        if let Some(home) = home_dir() {
            return home.join(".local/share/personal-agent");
        }
    }
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".personal-agent")
}

fn default_workspace() -> PathBuf {
    if let Some(home) = home_dir() {
        let documents = home.join("Documents");
        if documents.is_dir() {
            return documents;
        }
        return home;
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::time::new_id;

    #[test]
    fn resolves_explicit_directories_and_creates_them() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("desktop-paths-{}", new_id("case")));
        let data = root.join("data");
        let workspace = root.join("workspace");
        let args = Args {
            data_dir: Some(data.clone()),
            workspace: Some(workspace.clone()),
            ..Args::default()
        };
        let paths = AppPaths::resolve(&args).unwrap();
        assert!(paths.data_dir.is_dir());
        assert!(paths.workspace.is_dir());
        assert_eq!(paths.log_file.file_name().unwrap(), "desktop.log");
        assert_eq!(paths.lock_file.file_name().unwrap(), "desktop.lock");
        assert!(paths.data_dir.ends_with("data"));
        assert!(paths.workspace.ends_with("workspace"));
        let _ = fs::remove_dir_all(&root);
    }
}
