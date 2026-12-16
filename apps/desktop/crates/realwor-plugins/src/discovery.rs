//! Plugin discovery.
//!
//! Discovery is read-only: it scans the immediate subdirectories of a plugins
//! directory, parses and validates each `plugin.json` and checks that the
//! declared entry resolves inside the plugin directory. It does **not** verify
//! signatures (that needs the host's trust store) and does not compile or
//! instantiate anything. Use [`crate::PluginHost::load_plugin`] for that.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::PluginError;
use crate::manifest::{Manifest, MANIFEST_FILE_NAME};

/// A plugin directory whose manifest and entry path validated.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    /// Directory containing the plugin.
    pub dir: PathBuf,
    /// Validated manifest.
    pub manifest: Manifest,
    /// Whether the manifest carries a signature. The signature is not checked
    /// by discovery; use the loader for that.
    pub signed: bool,
}

/// A directory that looked like a plugin but failed validation.
#[derive(Debug, Clone)]
pub struct DiscoveryIssue {
    /// Usually the offending `plugin.json` path.
    pub path: PathBuf,
    /// Human-readable description of the failure.
    pub message: String,
}

impl fmt::Display for DiscoveryIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

/// Result of scanning a plugins directory.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryReport {
    /// Valid plugins, sorted by plugin id.
    pub plugins: Vec<DiscoveredPlugin>,
    /// Invalid or duplicate plugin manifests, sorted by path.
    pub issues: Vec<DiscoveryIssue>,
}

/// Scan the immediate subdirectories of `root` for plugin manifests.
///
/// * Hidden directories (leading `.`) and symlinked directories are skipped.
/// * Directories without a `plugin.json` are ignored.
/// * A `plugin.json` that fails validation, or whose entry path is missing or
///   escapes the plugin directory, is reported in [`DiscoveryReport::issues`].
/// * Duplicate plugin ids are reported as an issue; only the first directory
///   (in sorted directory-name order) is kept.
///
/// Fails only when `root` itself cannot be read.
pub fn discover_plugins(root: &Path) -> Result<DiscoveryReport, PluginError> {
    let entries = fs::read_dir(root).map_err(|err| PluginError::io(root, err))?;
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| PluginError::io(root, err))?;
        let file_type = entry
            .file_type()
            .map_err(|err| PluginError::io(entry.path(), err))?;
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        dirs.push(entry.path());
    }
    dirs.sort();

    let mut report = DiscoveryReport::default();
    for dir in dirs {
        let manifest_path = dir.join(MANIFEST_FILE_NAME);
        if !manifest_path.is_file() {
            continue;
        }
        let loaded = Manifest::load(&dir).and_then(|manifest| {
            manifest.resolve_entry(&dir)?;
            Ok(manifest)
        });
        match loaded {
            Ok(manifest) => report.plugins.push(DiscoveredPlugin {
                dir,
                signed: manifest.signature.is_some(),
                manifest,
            }),
            Err(err) => report.issues.push(DiscoveryIssue {
                path: manifest_path,
                message: err.to_string(),
            }),
        }
    }

    // Reject duplicate ids deterministically. `plugins` is currently sorted by
    // directory path, so the first occurrence wins.
    let mut seen = BTreeSet::new();
    let mut duplicates = Vec::new();
    report.plugins.retain(|plugin| {
        if seen.insert(plugin.manifest.id.clone()) {
            true
        } else {
            duplicates.push(DiscoveryIssue {
                path: plugin.dir.join(MANIFEST_FILE_NAME),
                message: format!(
                    "duplicate plugin id `{}` (already discovered in another directory)",
                    plugin.manifest.id
                ),
            });
            false
        }
    });
    report.issues.extend(duplicates);

    report
        .plugins
        .sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    report.issues.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(report)
}
