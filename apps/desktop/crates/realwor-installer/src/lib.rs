//! Per-user installer and uninstaller for Realwor Desktop.
//!
//! This is a lightweight, unsigned, per-user installer: it copies the desktop
//! executable (plus optional docs), writes a launcher, and optionally copies
//! that launcher to the user's Desktop and Start Menu. It does not modify the
//! registry, create MSI packages, or request elevation; a signed installer is
//! still a packaging task. Uninstall removes only an install directory that
//! carries the `.realwor-installer` marker.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub mod update_apply;

/// Marker written into an installed directory.
pub const MARKER_FILE: &str = ".realwor-installer";
/// Marker string used in launcher files.
pub const LAUNCHER_MARKER: &str = "Realwor Desktop launcher";

/// Name of the desktop executable for this platform.
pub fn desktop_executable_name() -> &'static str {
    if cfg!(windows) {
        "realwor-desktop.exe"
    } else {
        "realwor-desktop"
    }
}

/// Name of the per-platform launcher file.
pub fn launcher_name() -> &'static str {
    if cfg!(windows) {
        "Realwor Desktop.cmd"
    } else {
        "Realwor Desktop.sh"
    }
}

/// Installer failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    MissingPayload(PathBuf),
    InvalidArgument(String),
    Io(String),
    NotInstalled(PathBuf),
    UnmarkedInstallDir(PathBuf),
    RefuseInstallIntoPayload,
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPayload(path) => write!(f, "missing payload file: {}", path.display()),
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::Io(message) => write!(f, "installer I/O error: {message}"),
            Self::NotInstalled(path) => {
                write!(f, "no Realwor Desktop install marker in {}", path.display())
            }
            Self::UnmarkedInstallDir(path) => write!(
                f,
                "refusing to replace unmarked/non-empty directory {} (pass --replace to override)",
                path.display()
            ),
            Self::RefuseInstallIntoPayload => {
                write!(
                    f,
                    "install directory must differ from the payload directory"
                )
            }
        }
    }
}

impl std::error::Error for InstallError {}

/// Configuration for [`install`].
#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub payload_dir: PathBuf,
    pub install_dir: PathBuf,
    pub shortcuts: bool,
    pub replace: bool,
}

impl InstallOptions {
    pub fn new(payload_dir: impl Into<PathBuf>, install_dir: impl Into<PathBuf>) -> Self {
        Self {
            payload_dir: payload_dir.into(),
            install_dir: install_dir.into(),
            shortcuts: true,
            replace: false,
        }
    }

    pub fn with_shortcuts(mut self, shortcuts: bool) -> Self {
        self.shortcuts = shortcuts;
        self
    }

    pub fn with_replace(mut self, replace: bool) -> Self {
        self.replace = replace;
        self
    }
}

/// Result of a successful install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub install_dir: PathBuf,
    pub executable: PathBuf,
    pub launcher: PathBuf,
    pub shortcuts: Vec<PathBuf>,
}

/// Whether `install_dir` carries a Realwor installer marker.
pub fn is_installed(install_dir: &Path) -> bool {
    install_dir.join(MARKER_FILE).is_file()
}

/// Default per-user install directory.
pub fn default_install_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Realwor Desktop");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("Realwor Desktop");
        }
    } else {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(data).join("realwor-desktop");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("realwor-desktop");
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("realwor-desktop")
}

/// Install the payload into `options.install_dir`.
pub fn install(options: &InstallOptions) -> Result<InstallReport, InstallError> {
    let payload_dir = &options.payload_dir;
    let install_dir = &options.install_dir;
    let source_exe = payload_dir.join(desktop_executable_name());
    if !source_exe.is_file() {
        return Err(InstallError::MissingPayload(source_exe));
    }
    let same_dir = match (fs::canonicalize(payload_dir), fs::canonicalize(install_dir)) {
        (Ok(left), Ok(right)) => left == right,
        _ => payload_dir == install_dir,
    };
    if same_dir {
        return Err(InstallError::RefuseInstallIntoPayload);
    }
    if install_dir.exists() {
        if !install_dir.is_dir() {
            return Err(InstallError::Io(format!(
                "install path is not a directory: {}",
                install_dir.display()
            )));
        }
        let has_entries = fs::read_dir(install_dir)
            .map_err(|error| InstallError::Io(format!("reading install dir: {error}")))?
            .next()
            .is_some();
        if has_entries && !is_installed(install_dir) && !options.replace {
            return Err(InstallError::UnmarkedInstallDir(install_dir.clone()));
        }
    }

    let parent = install_dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| InstallError::Io(format!("creating {}: {error}", parent.display())))?;
    let staging = parent.join(format!(".realwor-install-staging-{}", std::process::id()));
    let backup = parent.join(format!(".realwor-install-old-{}", std::process::id()));
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|error| InstallError::Io(format!("clearing staging dir: {error}")))?;
    }
    fs::create_dir_all(&staging)
        .map_err(|error| InstallError::Io(format!("creating staging dir: {error}")))?;

    let target_exe = staging.join(desktop_executable_name());
    fs::copy(&source_exe, &target_exe)
        .map_err(|error| InstallError::Io(format!("copying executable: {error}")))?;
    for name in ["README.md", "FEATURES.md"] {
        let source = payload_dir.join(name);
        if source.is_file() {
            fs::copy(&source, staging.join(name))
                .map_err(|error| InstallError::Io(format!("copying {name}: {error}")))?;
        }
    }
    fs::write(staging.join(MARKER_FILE), "realwor-installer\nversion=1\n")
        .map_err(|error| InstallError::Io(format!("writing install marker: {error}")))?;
    let launcher = staging.join(launcher_name());
    fs::write(&launcher, launcher_script())
        .map_err(|error| InstallError::Io(format!("writing launcher: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755));
    }

    if install_dir.exists() {
        if backup.exists() {
            fs::remove_dir_all(&backup)
                .map_err(|error| InstallError::Io(format!("clearing old backup: {error}")))?;
        }
        fs::rename(install_dir, &backup)
            .map_err(|error| InstallError::Io(format!("backing up install dir: {error}")))?;
        if let Err(error) = fs::rename(&staging, install_dir) {
            let _ = fs::rename(&backup, install_dir);
            let _ = fs::remove_dir_all(&staging);
            return Err(InstallError::Io(format!("installing into target: {error}")));
        }
        let _ = fs::remove_dir_all(&backup);
    } else {
        fs::rename(&staging, install_dir)
            .map_err(|error| InstallError::Io(format!("installing into target: {error}")))?;
    }

    let installed_exe = install_dir.join(desktop_executable_name());
    let installed_launcher = install_dir.join(launcher_name());
    let shortcuts = if options.shortcuts {
        create_shortcuts(&installed_launcher)
    } else {
        Vec::new()
    };
    Ok(InstallReport {
        install_dir: install_dir.to_path_buf(),
        executable: installed_exe,
        launcher: installed_launcher,
        shortcuts,
    })
}

/// Remove a marker-bearing install directory and known launcher shortcuts.
pub fn uninstall(install_dir: &Path) -> Result<(), InstallError> {
    if !is_installed(install_dir) {
        return Err(InstallError::NotInstalled(install_dir.to_path_buf()));
    }
    remove_shortcuts();
    fs::remove_dir_all(install_dir)
        .map_err(|error| InstallError::Io(format!("removing install dir: {error}")))
}

fn launcher_script() -> String {
    if cfg!(windows) {
        format!(
            "rem {LAUNCHER_MARKER}\r\n@echo off\r\nstart \"\" \"%~dp0{}\" %*\r\n",
            desktop_executable_name()
        )
    } else {
        format!(
            "#!/bin/sh\n# {LAUNCHER_MARKER}\nexec \"$(dirname \"$0\")/{}\" \"$@\"\n",
            desktop_executable_name()
        )
    }
}

fn shortcut_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if cfg!(windows) {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let desktop = PathBuf::from(&profile).join("Desktop");
            if desktop.is_dir() {
                dirs.push(desktop);
            }
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let programs = PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if programs.is_dir() {
                dirs.push(programs);
            }
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        let desktop = PathBuf::from(home).join("Desktop");
        if desktop.is_dir() {
            dirs.push(desktop);
        }
    }
    dirs
}

fn create_shortcuts(launcher: &Path) -> Vec<PathBuf> {
    let mut created = Vec::new();
    for dir in shortcut_dirs() {
        let destination = dir.join(launcher_name());
        if fs::copy(launcher, &destination).is_ok() {
            created.push(destination);
        }
    }
    created
}

fn remove_shortcuts() {
    for dir in shortcut_dirs() {
        let candidate = dir.join(launcher_name());
        if let Ok(content) = fs::read_to_string(&candidate) {
            if content.contains(LAUNCHER_MARKER) {
                let _ = fs::remove_file(candidate);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("realwor-installer-tests")
            .join(format!("{label}-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn payload(base: &Path) -> PathBuf {
        let dir = base.join("payload");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(desktop_executable_name()), b"fake exe").unwrap();
        fs::write(dir.join("README.md"), b"readme").unwrap();
        dir
    }

    #[test]
    fn installs_files_and_marker_and_uninstalls() {
        let base = temp_dir("install");
        let source = payload(&base);
        let install_dir = base.join("installed");
        let options = InstallOptions::new(&source, &install_dir).with_shortcuts(false);
        let report = install(&options).unwrap();
        assert_eq!(report.install_dir, install_dir);
        assert_eq!(fs::read(&report.executable).unwrap(), b"fake exe");
        assert_eq!(fs::read(install_dir.join("README.md")).unwrap(), b"readme");
        assert!(is_installed(&install_dir));
        assert!(report.launcher.is_file());
        assert!(report.shortcuts.is_empty());
        let launcher = fs::read_to_string(&report.launcher).unwrap();
        assert!(launcher.contains(LAUNCHER_MARKER));
        uninstall(&install_dir).unwrap();
        assert!(!install_dir.exists());
    }

    #[test]
    fn refuses_missing_payload_and_unsafe_replace() {
        let base = temp_dir("refuse");
        let source = payload(&base);
        let missing = base.join("missing");
        let install_dir = base.join("target");
        assert!(matches!(
            install(&InstallOptions::new(&missing, &install_dir).with_shortcuts(false)),
            Err(InstallError::MissingPayload(_))
        ));
        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("keep.txt"), b"keep").unwrap();
        assert!(matches!(
            install(&InstallOptions::new(&source, &install_dir).with_shortcuts(false)),
            Err(InstallError::UnmarkedInstallDir(_))
        ));
        let report = install(
            &InstallOptions::new(&source, &install_dir)
                .with_shortcuts(false)
                .with_replace(true),
        )
        .unwrap();
        assert!(report.executable.is_file());
        assert!(!install_dir.join("keep.txt").exists());
        assert!(matches!(
            install(&InstallOptions::new(&source, &install_dir).with_shortcuts(false)),
            Ok(_)
        ));
        assert!(matches!(
            uninstall(&base.join("nothing")),
            Err(InstallError::NotInstalled(_))
        ));
    }

    #[test]
    fn refuses_install_into_payload_directory() {
        let base = temp_dir("same");
        let source = payload(&base);
        assert!(matches!(
            install(&InstallOptions::new(&source, &source).with_shortcuts(false)),
            Err(InstallError::RefuseInstallIntoPayload)
        ));
    }
}
