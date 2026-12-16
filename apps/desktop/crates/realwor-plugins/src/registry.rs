//! Plugin registry and installer.
//!
//! This module adds a managed plugin directory on top of the existing manifest
//! validation, signature verification and [`PluginHost`]. It is the backend
//! an app will use to install, enable, disable, list and uninstall plugins.
//!
//! # Registry layout
//!
//! ```text
//! registry/
//!   registry.json            <- schema_version + enabled/disabled flags
//!   com.example.hello/
//!     plugin.json            <- copied verbatim from the source
//!     hello.wasm             <- copied entry module (may live in a subdirectory)
//! ```
//!
//! The directory name of every installed plugin is its manifest `id`. The
//! `registry.json` control file only stores the enabled flag per id; everything
//! else (name, version, capabilities, signature) is always read from the
//! plugin's own `plugin.json`, so the two can never disagree about what is
//! installed. `registry.json` is a regular file at the registry root, so
//! [`crate::discover_plugins`] ignores it.
//!
//! # Installing
//!
//! [`PluginRegistry::install_from_source`] performs, in order:
//!
//! 1. Load and strictly validate the source `plugin.json` (the source manifest
//!    must be a regular file inside the source directory).
//! 2. Enforce the same signature policy as [`PluginHost`]: a signed manifest
//!    is always verified against the caller's [`TrustedKeys`]; an unsigned
//!    manifest is only accepted with [`InstallOptions::allow_unsigned`].
//! 3. Resolve the declared entry inside the source directory (canonicalized,
//!    symlink escapes rejected) and enforce `max_module_bytes`.
//! 4. Apply the optional capability policy ([`InstallOptions::allowed_capabilities`])
//!    and, for a replacement, reject capability escalation unless
//!    [`InstallOptions::allow_capability_escalation`] is set.
//! 5. Copy `plugin.json` and the entry module into a hidden `.staging-*`
//!    directory under the registry root, then rename the whole directory to
//!    `<registry>/<id>`. Only the manifest and the entry module are copied;
//!    any other files in the source directory are ignored.
//! 6. Update `registry.json` atomically (write temp file, `sync_all`, rename).
//!    If any earlier step fails, or this metadata write fails, the new
//!    directory is rolled back and the previous installation (if any) is
//!    restored.
//!
//! New installs are **disabled** unless [`InstallOptions::enable_on_install`]
//! is set. An existing installation is never overwritten unless
//! [`InstallOptions::replace`] is set. On replacement the previous enabled
//! state is preserved.
//!
//! # Enable/disable and hosts
//!
//! [`PluginRegistry::set_enabled`] persists a flag; it does not touch the
//! plugin files. [`PluginRegistry::open_host`] creates a [`PluginHost`] and
//! loads **only enabled** plugins (disabled plugins are skipped). Note that
//! the low-level [`crate::discover_plugins`] function, when pointed directly
//! at the registry root, still reports every valid plugin directory, enabled
//! or not; use the registry API to get the filtered view. Disabling is a
//! registry policy, not filesystem isolation: the files remain on disk.
//!
//! # Safety properties
//!
//! * Plugin ids are validated with [`Manifest::validate_id`] plus a check for
//!   Windows reserved device names (`con`, `nul`, `com1`, ...); an id is
//!   always a single safe directory name.
//! * Registry operations never follow a symlink at `<registry>/<id>` (or at
//!   `<registry>/<id>/plugin.json`); such entries yield
//!   [`PluginError::RegistryPathEscape`] or [`PluginError::InvalidRegistryState`].
//!   [`PluginRegistry::remove`] renames the directory to a hidden trash name
//!   before deleting it, so it cannot recurse through a swapped path.
//! * The registry metadata file is versioned (`schema_version`). Unknown
//!   fields, invalid JSON, invalid ids and unsupported versions are rejected
//!   when the registry is opened and before every operation.
//! * Replacing an installation is refused unless the existing directory is a
//!   valid plugin with the same id, so an unrelated directory can never be
//!   clobbered.
//!
//! # Limitations
//!
//! * **Single-writer assumption.** There is no cross-process lock; two
//!   processes mutating the same registry concurrently can race. The atomic
//!   renames prevent a partially written file or directory from being
//!   observed, but not lost updates to `registry.json`.
//! * **Crash recovery.** If the process dies mid-operation, a hidden
//!   `.staging-*`, `.backup-*` or `.trash-*` directory (and possibly a
//!   `.registry.json.tmp-*` file) can remain. They are ignored by scanning and
//!   loading, but are not automatically cleaned up.
//! * **Metadata durability.** Files are `sync_all`ed before rename; syncing
//!   the containing directory is best effort on Unix and skipped on Windows.
//! * **No compile at install time.** The module is compiled when the host
//!   loads it; an installed plugin with invalid wasm stays installed but fails
//!   [`PluginRegistry::open_host`].
//! * **Already-loaded plugins survive removal.** A host that has already
//!   compiled a plugin keeps it in memory; unload it (or drop the host) before
//!   removing the plugin from the registry.
//! * **Trust is the caller's key list.** There is no revocation, key rotation
//!   or transparency log; installing with `allow_unsigned` and then opening a
//!   host that requires signatures will fail at load time, by design.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::PluginError;
use crate::host::{HostConfig, PluginHost, PluginInfo, DEFAULT_MAX_MODULE_BYTES};
use crate::manifest::{Capability, Manifest, MANIFEST_FILE_NAME};
use crate::signature::TrustedKeys;

/// Name of the registry metadata file inside the registry root.
pub const REGISTRY_FILE_NAME: &str = "registry.json";

/// Schema version written to, and required from, the registry metadata file.
pub const REGISTRY_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted size of a `plugin.json` read by the registry or installer.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// Hidden prefixes used for in-progress work. All of them start with `.`, so
/// discovery and registry scanning ignore them.
const STAGING_PREFIX: &str = "staging";
const BACKUP_PREFIX: &str = "backup";
const TRASH_PREFIX: &str = "trash";
const TEMP_FILE_PREFIX: &str = "registry.json.tmp";

/// Options for [`PluginRegistry::install_from_source`].
///
/// The defaults are the secure ones: unsigned plugins are rejected, there is
/// no trusted key, overwriting is refused, capability escalation on replace
/// is refused and new plugins are disabled.
#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// Keys trusted for manifest signature verification. A signed manifest is
    /// always verified; this option never lets an invalid signature through.
    pub trusted_keys: TrustedKeys,
    /// Accept manifests without a signature. Defaults to `false`.
    pub allow_unsigned: bool,
    /// Replace an existing installation with the same id. Defaults to `false`.
    pub replace: bool,
    /// Enable the plugin as part of a fresh install. Defaults to `false`.
    /// Ignored when replacing: the existing enabled state is preserved.
    pub enable_on_install: bool,
    /// If set, the plugin may only declare capabilities in this list. Any
    /// other declared capability fails the install with
    /// [`PluginError::CapabilityNotAllowed`]. `None` means no extra
    /// restriction (the host still intersects declared capabilities with its
    /// own grant). Defaults to `None`.
    pub allowed_capabilities: Option<Vec<Capability>>,
    /// Allow a replacement to declare capabilities the installed version did
    /// not. Without this, such a replacement fails with
    /// [`PluginError::CapabilityEscalation`]. Defaults to `false`.
    pub allow_capability_escalation: bool,
    /// Maximum accepted entry module size in bytes. Defaults to
    /// [`DEFAULT_MAX_MODULE_BYTES`].
    pub max_module_bytes: usize,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            trusted_keys: TrustedKeys::new(),
            allow_unsigned: false,
            replace: false,
            enable_on_install: false,
            allowed_capabilities: None,
            allow_capability_escalation: false,
            max_module_bytes: DEFAULT_MAX_MODULE_BYTES,
        }
    }
}

/// Metadata for a plugin installed in the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPlugin {
    /// Validated manifest read from the installed `plugin.json`.
    pub manifest: Manifest,
    /// Canonical directory of the installed plugin inside the registry.
    pub dir: PathBuf,
    /// Persisted enabled flag from `registry.json` (`false` when no entry
    /// exists yet).
    pub enabled: bool,
    /// Whether the manifest carries a signature. The signature was verified at
    /// install time; the host verifies it again when loading.
    pub signed: bool,
}

impl InstalledPlugin {
    /// Plugin id (same as `manifest.id`).
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// Whether the manifest carries a signature.
    pub fn is_signed(&self) -> bool {
        self.signed
    }

    /// Resolve the declared entry inside the installed plugin directory.
    pub fn entry_path(&self) -> Result<PathBuf, PluginError> {
        self.manifest.resolve_entry(&self.dir)
    }
}

/// A directory under the registry root that looked like an installed plugin
/// but could not be used.
#[derive(Debug, Clone)]
pub struct RegistryIssue {
    /// Path of the offending entry (usually the plugin directory or its
    /// `plugin.json`).
    pub path: PathBuf,
    /// Human-readable description of the problem.
    pub message: String,
}

impl std::fmt::Display for RegistryIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

/// Result of [`PluginRegistry::scan`]: usable installed plugins plus issues
/// found in the registry directory.
#[derive(Debug, Clone, Default)]
pub struct RegistryListing {
    /// Installed plugins whose directory name, manifest and entry validated,
    /// sorted by plugin id.
    pub plugins: Vec<InstalledPlugin>,
    /// Invalid or unexpected entries, sorted by path.
    pub issues: Vec<RegistryIssue>,
}

/// Parsed `registry.json`. Only enable state is persisted; all other metadata
/// is read from each plugin's `plugin.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryFile {
    schema_version: u32,
    #[serde(default)]
    plugins: std::collections::BTreeMap<String, PluginState>,
}

impl Default for RegistryFile {
    fn default() -> Self {
        Self {
            schema_version: REGISTRY_SCHEMA_VERSION,
            plugins: std::collections::BTreeMap::new(),
        }
    }
}

/// Per-plugin persisted state.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginState {
    enabled: bool,
}

/// A managed plugin registry rooted at one directory.
///
/// The registry holds no in-memory plugin state: every operation re-reads
/// `registry.json` and the plugin manifests from disk, so reopening the
/// registry (or creating a second handle to the same root) sees the persisted
/// enabled flags. See the module documentation for the layout, safety
/// properties and limitations.
#[derive(Debug, Clone)]
pub struct PluginRegistry {
    root: PathBuf,
}

impl PluginRegistry {
    /// Open (creating it if needed) the registry rooted at `root`.
    ///
    /// The root is canonicalized. Fails if the root cannot be created, is not
    /// a directory, or if an existing `registry.json` is invalid, contains
    /// unknown fields, an unsupported `schema_version`, or an invalid plugin
    /// id.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, PluginError> {
        let root = root.as_ref();
        fs::create_dir_all(root).map_err(|err| PluginError::io(root, err))?;
        let root = root
            .canonicalize()
            .map_err(|err| PluginError::io(root, err))?;
        let metadata = fs::metadata(&root).map_err(|err| PluginError::io(&root, err))?;
        if !metadata.is_dir() {
            return Err(PluginError::InvalidRegistryState(format!(
                "registry root `{}` is not a directory",
                root.display()
            )));
        }
        let registry = Self { root };
        // Fail fast on corrupt or unsupported metadata.
        registry.load_metadata()?;
        Ok(registry)
    }

    /// Canonical registry root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of the versioned registry metadata file.
    pub fn metadata_path(&self) -> PathBuf {
        self.root.join(REGISTRY_FILE_NAME)
    }

    /// Install a plugin from a source directory.
    ///
    /// The manifest and signature are validated exactly as when loading a
    /// plugin, the entry is confined to the source directory, and only
    /// `plugin.json` and the entry module are copied. The copy is staged in a
    /// hidden directory under the registry and renamed into
    /// `<registry>/<plugin-id>`; the enabled state is then written to
    /// `registry.json`. On any failure the registry is left as it was (see
    /// the module documentation for the exact ordering and the crash
    /// limitation).
    ///
    /// Fails with:
    /// * [`PluginError::MissingSignature`] / signature errors — manifest does
    ///   not satisfy the signature policy;
    /// * [`PluginError::InvalidEntryPath`] / [`PluginError::EntryEscape`] /
    ///   [`PluginError::EntryNotFound`] / [`PluginError::EntryNotFile`] — entry
    ///   is unsafe or missing;
    /// * [`PluginError::ModuleTooLarge`] — entry exceeds `max_module_bytes`;
    /// * [`PluginError::PluginAlreadyInstalled`] — target exists and
    ///   `replace` is false;
    /// * [`PluginError::CapabilityNotAllowed`] /
    ///   [`PluginError::CapabilityEscalation`] — capability policy;
    /// * [`PluginError::InvalidRegistryState`] — the target directory exists
    ///   but is not a valid plugin with the same id;
    /// * [`PluginError::RegistryPathEscape`] — the target is a symlink;
    /// * [`PluginError::InvalidInstallSource`] — source directory/manifest is
    ///   not a regular, usable source;
    /// * other manifest, signature, I/O and registry metadata errors.
    pub fn install_from_source(
        &mut self,
        source_dir: &Path,
        options: &InstallOptions,
    ) -> Result<InstalledPlugin, PluginError> {
        let source = SourcePlugin::load(source_dir, options)?;
        let id = source.manifest.id.clone();
        let signed = source.manifest.signature.is_some();

        // Capability allow-list policy.
        let declared: BTreeSet<Capability> = source.manifest.capabilities.iter().copied().collect();
        if let Some(allowed) = &options.allowed_capabilities {
            let allowed: BTreeSet<Capability> = allowed.iter().copied().collect();
            if let Some(capability) = declared.difference(&allowed).next().copied() {
                return Err(PluginError::CapabilityNotAllowed {
                    plugin: id,
                    capability,
                });
            }
        }

        let metadata = self.load_metadata()?;
        let target = self.root.join(&id);

        // Inspect the target without following symlinks.
        let existing: Option<Manifest> = match fs::symlink_metadata(&target) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(PluginError::io(&target, err)),
            Ok(existing_meta) => {
                if existing_meta.file_type().is_symlink() {
                    return Err(PluginError::RegistryPathEscape(target));
                }
                if !existing_meta.is_dir() {
                    return Err(PluginError::InvalidRegistryState(format!(
                        "registry entry `{}` exists but is not a directory",
                        target.display()
                    )));
                }
                // Refuse directory junctions / other reparse points that
                // resolve somewhere other than `<registry>/<id>`.
                let canonical = target
                    .canonicalize()
                    .map_err(|err| PluginError::io(&target, err))?;
                if canonical != target || !canonical.starts_with(&self.root) {
                    return Err(PluginError::RegistryPathEscape(target));
                }
                if !options.replace {
                    return Err(PluginError::PluginAlreadyInstalled(id));
                }
                // Only replace a valid plugin with the same id. This prevents
                // an installer from clobbering a directory that merely happens
                // to share the target name (or a corrupted leftover).
                let existing_manifest = self.load_registry_manifest(&target).map_err(|err| {
                    PluginError::InvalidRegistryState(format!(
                        "refusing to replace registry entry `{id}`: {err}"
                    ))
                })?;
                if existing_manifest.id != id {
                    return Err(PluginError::InvalidRegistryState(format!(
                        "registry directory `{id}` contains plugin `{}`; refusing to replace it",
                        existing_manifest.id
                    )));
                }
                Some(existing_manifest)
            }
        };

        // Capability escalation on replace.
        if let (Some(existing_manifest), false) = (&existing, options.allow_capability_escalation) {
            let previous: BTreeSet<Capability> =
                existing_manifest.capabilities.iter().copied().collect();
            let added: Vec<Capability> = declared.difference(&previous).copied().collect();
            if !added.is_empty() {
                return Err(PluginError::CapabilityEscalation { plugin: id, added });
            }
        }

        // A fresh install honours `enable_on_install`; a replacement keeps the
        // state the user already chose. Stale metadata for a fresh install is
        // deliberately not inherited (it must not enable a new plugin).
        let enabled = if existing.is_some() {
            metadata
                .plugins
                .get(&id)
                .map(|state| state.enabled)
                .unwrap_or(false)
        } else {
            options.enable_on_install
        };

        // Populate a hidden staging directory fully before touching anything.
        let staging = self.create_unique_dir(STAGING_PREFIX)?;
        if let Err(err) = populate_staging(&staging, &source) {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }

        // Replacement: move the old directory aside first.
        let backup = if existing.is_some() {
            let backup = match self.unique_unused_path(BACKUP_PREFIX) {
                Ok(path) => path,
                Err(err) => {
                    let _ = fs::remove_dir_all(&staging);
                    return Err(err);
                }
            };
            if let Err(err) = fs::rename(&target, &backup) {
                let _ = fs::remove_dir_all(&staging);
                return Err(PluginError::io(&target, err));
            }
            Some(backup)
        } else {
            None
        };

        // Publish the staged directory under its final name.
        if let Err(err) = fs::rename(&staging, &target) {
            if let Some(backup) = &backup {
                let _ = fs::rename(backup, &target);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(PluginError::io(&target, err));
        }

        // Persist the enabled state last; if that fails, undo the directory
        // swap so no partial install remains.
        let mut next_metadata = metadata;
        next_metadata
            .plugins
            .insert(id.clone(), PluginState { enabled });
        if let Err(err) = self.save_metadata(&next_metadata) {
            let _ = fs::remove_dir_all(&target);
            if let Some(backup) = &backup {
                let _ = fs::rename(backup, &target);
            }
            return Err(err);
        }

        // Success: the previous copy is no longer reachable. Cleanup is best
        // effort; a hidden leftover is ignored by all registry operations.
        if let Some(backup) = &backup {
            let _ = fs::remove_dir_all(backup);
        }
        sync_dir(&self.root);

        Ok(InstalledPlugin {
            manifest: source.manifest,
            dir: target,
            enabled,
            signed,
        })
    }

    /// Persist the enabled/disabled flag for an installed plugin.
    ///
    /// The plugin must be installed with a valid manifest. The metadata file
    /// is rewritten atomically. Fails with
    /// [`PluginError::PluginNotInstalled`] when the id is not installed.
    pub fn set_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
    ) -> Result<InstalledPlugin, PluginError> {
        validate_registry_id(plugin_id)?;
        let metadata = self.load_metadata()?;
        let mut installed = self.read_installed(plugin_id, &metadata)?;
        let mut next_metadata = metadata;
        next_metadata
            .plugins
            .insert(plugin_id.to_owned(), PluginState { enabled });
        self.save_metadata(&next_metadata)?;
        installed.enabled = enabled;
        Ok(installed)
    }

    /// Uninstall a plugin: move its directory out of the way, drop its metadata
    /// entry, then delete the moved directory.
    ///
    /// The path is confined to the registry; a symlinked plugin directory is
    /// refused with [`PluginError::RegistryPathEscape`]. Fails with
    /// [`PluginError::PluginNotInstalled`] if no valid plugin with this id is
    /// installed, and [`PluginError::InvalidRegistryState`] if the registry
    /// directory does not match its manifest. A host that already loaded the
    /// plugin keeps the compiled module until it is unloaded or dropped.
    pub fn remove(&mut self, plugin_id: &str) -> Result<InstalledPlugin, PluginError> {
        validate_registry_id(plugin_id)?;
        let metadata = self.load_metadata()?;
        let installed = self.read_installed(plugin_id, &metadata)?;
        let target = installed.dir.clone();

        // Move the directory away before deleting anything, so deletion never
        // recurses through a path that could have been swapped.
        let trash = self.unique_unused_path(TRASH_PREFIX)?;
        fs::rename(&target, &trash).map_err(|err| PluginError::io(&target, err))?;

        let mut next_metadata = metadata;
        next_metadata.plugins.remove(plugin_id);
        if let Err(err) = self.save_metadata(&next_metadata) {
            // Metadata failed: put the plugin back.
            let _ = fs::rename(&trash, &target);
            return Err(err);
        }
        // The plugin is uninstalled at this point. Deleting the moved copy is
        // best effort; a hidden leftover is ignored by scanning.
        let _ = fs::remove_dir_all(&trash);
        sync_dir(&self.root);
        Ok(installed)
    }

    /// List installed plugins without the diagnostics; equivalent to
    /// `self.scan()?.plugins`.
    ///
    /// Directory entries that fail validation are skipped here; call
    /// [`PluginRegistry::scan`] to see them as [`RegistryIssue`]s. Disabled
    /// plugins are included with `enabled == false`.
    pub fn list(&self) -> Result<Vec<InstalledPlugin>, PluginError> {
        Ok(self.scan()?.plugins)
    }

    /// Scan the registry and return usable installed plugins together with
    /// issues for invalid entries.
    ///
    /// Hidden entries (`.staging-*`, `.backup-*`, `.trash-*` and
    /// `.registry.json.tmp-*`) and non-directory files (including
    /// `registry.json`) are ignored. Symlinked directories, directories whose
    /// manifest id does not match the directory name, malformed manifests and
    /// invalid entries are reported as issues and never listed as installed
    /// plugins.
    pub fn scan(&self) -> Result<RegistryListing, PluginError> {
        let metadata = self.load_metadata()?;
        let entries = fs::read_dir(&self.root).map_err(|err| PluginError::io(&self.root, err))?;
        let mut listing = RegistryListing::default();
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();

        for entry in entries {
            let entry = entry.map_err(|err| PluginError::io(&self.root, err))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|err| PluginError::io(&path, err))?;
            if file_type.is_symlink() {
                // Never follow symlinks inside the registry. Only report a
                // symlink that looks like a plugin directory (has a manifest
                // when followed); stray links are simply ignored.
                if fs::symlink_metadata(path.join(MANIFEST_FILE_NAME)).is_ok() {
                    listing.issues.push(RegistryIssue {
                        path,
                        message:
                            "symlinked plugin directories are not allowed in the plugin registry"
                                .to_owned(),
                    });
                }
                continue;
            }
            if !file_type.is_dir() {
                continue;
            }
            dirs.push((name, path));
        }
        dirs.sort();

        for (dir_name, dir) in dirs {
            let manifest_path = dir.join(MANIFEST_FILE_NAME);
            // A directory without a manifest is not a plugin; ignore it, like
            // discovery does.
            match fs::symlink_metadata(&manifest_path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || !meta.is_file() {
                        listing.issues.push(RegistryIssue {
                            path: manifest_path,
                            message: format!(
                                "`{MANIFEST_FILE_NAME}` must be a regular file, not a symlink or directory"
                            ),
                        });
                        continue;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(PluginError::io(&manifest_path, err)),
            }
            // Prove the directory really resolves to `<registry>/<name>`
            // (rejects directory junctions and other reparse points).
            let canonical = match dir.canonicalize() {
                Ok(canonical) => canonical,
                Err(err) => {
                    listing.issues.push(RegistryIssue {
                        path: manifest_path,
                        message: PluginError::io(&dir, err).to_string(),
                    });
                    continue;
                }
            };
            if canonical != dir || !canonical.starts_with(&self.root) {
                listing.issues.push(RegistryIssue {
                    path: manifest_path,
                    message: "plugin directory is not confined to the registry root (symlink or reparse point)"
                        .to_owned(),
                });
                continue;
            }
            if let Err(err) = validate_registry_id(&dir_name) {
                listing.issues.push(RegistryIssue {
                    path: manifest_path,
                    message: format!(
                        "registry directory `{dir_name}` is not a valid plugin id: {err}"
                    ),
                });
                continue;
            }
            let manifest = match self.load_registry_manifest(&dir) {
                Ok(manifest) if manifest.id == dir_name => manifest,
                Ok(manifest) => {
                    listing.issues.push(RegistryIssue {
                        path: manifest_path,
                        message: format!(
                            "manifest id `{}` does not match registry directory `{dir_name}`",
                            manifest.id
                        ),
                    });
                    continue;
                }
                Err(err) => {
                    listing.issues.push(RegistryIssue {
                        path: manifest_path,
                        message: err.to_string(),
                    });
                    continue;
                }
            };
            if let Err(err) = manifest.resolve_entry(&dir) {
                listing.issues.push(RegistryIssue {
                    path: manifest_path,
                    message: err.to_string(),
                });
                continue;
            }
            let enabled = metadata
                .plugins
                .get(&dir_name)
                .map(|state| state.enabled)
                .unwrap_or(false);
            listing.plugins.push(InstalledPlugin {
                signed: manifest.signature.is_some(),
                manifest,
                dir,
                enabled,
            });
        }

        listing
            .plugins
            .sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        listing.issues.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(listing)
    }

    /// Look up one installed plugin. Returns `Ok(None)` when nothing with this
    /// id is installed; fails with [`PluginError::InvalidRegistryState`] if
    /// the registry entry is corrupt.
    pub fn get(&self, plugin_id: &str) -> Result<Option<InstalledPlugin>, PluginError> {
        validate_registry_id(plugin_id)?;
        let metadata = self.load_metadata()?;
        match self.read_installed(plugin_id, &metadata) {
            Ok(plugin) => Ok(Some(plugin)),
            Err(PluginError::PluginNotInstalled(_)) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Create a [`PluginHost`] with `config` and load every **enabled**
    /// installed plugin into it. Disabled plugins are skipped.
    ///
    /// The host re-validates manifests and signatures (it applies its own
    /// signature policy from `config`), resolves entries and compiles the
    /// modules, exactly as if each enabled directory had been passed to
    /// [`PluginHost::load_plugin`] in sorted id order. The first load failure
    /// is returned; the partially-filled host is dropped.
    ///
    /// Registry directories that are not valid plugins are skipped (they carry
    /// no enabled flag that could be honoured); use [`PluginRegistry::scan`]
    /// to surface them.
    pub fn open_host(&self, config: HostConfig) -> Result<PluginHost, PluginError> {
        let mut host = PluginHost::new(config)?;
        self.load_enabled_into(&mut host)?;
        Ok(host)
    }

    /// Load every enabled installed plugin into an existing host, skipping ids
    /// that are already loaded. Returns the info for the newly loaded plugins.
    pub fn load_enabled_into(&self, host: &mut PluginHost) -> Result<Vec<PluginInfo>, PluginError> {
        let listing = self.scan()?;
        let mut loaded = Vec::new();
        for plugin in listing.plugins {
            if !plugin.enabled || host.is_loaded(&plugin.manifest.id) {
                continue;
            }
            loaded.push(host.load_plugin(&plugin.dir)?);
        }
        Ok(loaded)
    }

    fn load_metadata(&self) -> Result<RegistryFile, PluginError> {
        let path = self.metadata_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(RegistryFile::default()),
            Err(err) => return Err(PluginError::io(&path, err)),
        };
        let metadata: RegistryFile = serde_json::from_str(&text).map_err(|err| {
            PluginError::InvalidRegistryState(format!(
                "registry metadata `{}` is invalid: {err}",
                path.display()
            ))
        })?;
        if metadata.schema_version != REGISTRY_SCHEMA_VERSION {
            return Err(PluginError::UnsupportedRegistryVersion {
                found: metadata.schema_version,
                supported: REGISTRY_SCHEMA_VERSION,
            });
        }
        for id in metadata.plugins.keys() {
            if let Err(err) = validate_registry_id(id) {
                return Err(PluginError::InvalidRegistryState(format!(
                    "registry metadata contains invalid plugin id `{id}`: {err}"
                )));
            }
        }
        Ok(metadata)
    }

    /// Atomically replace `registry.json`: write a hidden temp file, sync it,
    /// then rename it over the metadata file.
    fn save_metadata(&self, metadata: &RegistryFile) -> Result<(), PluginError> {
        let final_path = self.metadata_path();
        let mut bytes = serde_json::to_vec_pretty(metadata).map_err(|err| {
            PluginError::InvalidRegistryState(format!(
                "failed to serialize registry metadata: {err}"
            ))
        })?;
        bytes.push(b'\n');

        let (temp_path, mut file) = self.create_unique_file(TEMP_FILE_PREFIX)?;
        let write_result = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(PluginError::io(&final_path, err));
        }
        if let Err(err) = fs::rename(&temp_path, &final_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(PluginError::io(&final_path, err));
        }
        sync_dir(&self.root);
        Ok(())
    }

    fn create_unique_dir(&self, prefix: &str) -> Result<PathBuf, PluginError> {
        for _ in 0..32 {
            let path = self.root.join(temp_name(prefix));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(path),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(PluginError::io(&path, err)),
            }
        }
        Err(PluginError::InvalidRegistryState(
            "could not allocate a unique staging directory in the registry".to_owned(),
        ))
    }

    fn unique_unused_path(&self, prefix: &str) -> Result<PathBuf, PluginError> {
        for _ in 0..32 {
            let path = self.root.join(temp_name(prefix));
            match fs::symlink_metadata(&path) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(path),
                Ok(_) => continue,
                Err(err) => return Err(PluginError::io(&path, err)),
            }
        }
        Err(PluginError::InvalidRegistryState(
            "could not allocate a unique temporary name in the registry".to_owned(),
        ))
    }

    fn create_unique_file(&self, prefix: &str) -> Result<(PathBuf, fs::File), PluginError> {
        for _ in 0..32 {
            let path = self.root.join(temp_name(prefix));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => return Ok((path, file)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(PluginError::io(&path, err)),
            }
        }
        Err(PluginError::InvalidRegistryState(
            "could not allocate a unique temporary file in the registry".to_owned(),
        ))
    }

    /// Read `plugin.json` from a registry directory, refusing symlinks, and
    /// validate it. Missing manifests map to [`PluginError::PluginNotInstalled`].
    fn load_registry_manifest(&self, dir: &Path) -> Result<Manifest, PluginError> {
        let path = dir.join(MANIFEST_FILE_NAME);
        let meta = fs::symlink_metadata(&path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                PluginError::PluginNotInstalled(
                    dir.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            } else {
                PluginError::io(&path, err)
            }
        })?;
        if meta.file_type().is_symlink() {
            return Err(PluginError::InvalidRegistryState(format!(
                "plugin manifest `{}` must not be a symlink",
                path.display()
            )));
        }
        if !meta.is_file() {
            return Err(PluginError::InvalidRegistryState(format!(
                "plugin manifest `{}` is not a regular file",
                path.display()
            )));
        }
        if meta.len() > MAX_MANIFEST_BYTES as u64 {
            return Err(PluginError::InvalidRegistryState(format!(
                "plugin manifest `{}` exceeds {MAX_MANIFEST_BYTES} bytes",
                path.display()
            )));
        }
        let text = fs::read_to_string(&path).map_err(|err| PluginError::io(&path, err))?;
        Manifest::from_json(&text)
    }

    /// Resolve and validate the directory of an installed plugin, refusing
    /// symlinks and any path that does not resolve exactly to
    /// `<registry>/<id>`.
    fn plugin_dir(&self, plugin_id: &str) -> Result<PathBuf, PluginError> {
        validate_registry_id(plugin_id)?;
        let dir = self.root.join(plugin_id);
        let meta = match fs::symlink_metadata(&dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(PluginError::PluginNotInstalled(plugin_id.to_owned()));
            }
            Err(err) => return Err(PluginError::io(&dir, err)),
        };
        if meta.file_type().is_symlink() {
            return Err(PluginError::RegistryPathEscape(dir));
        }
        if !meta.is_dir() {
            return Err(PluginError::InvalidRegistryState(format!(
                "registry entry `{}` is not a directory",
                dir.display()
            )));
        }
        let canonical = dir
            .canonicalize()
            .map_err(|err| PluginError::io(&dir, err))?;
        // `dir` is already `canonical_root/<id>`; anything else means the
        // entry is a link/reparse point (for example a directory junction that
        // `symlink_metadata` did not report as a symlink).
        if canonical != dir || !canonical.starts_with(&self.root) {
            return Err(PluginError::RegistryPathEscape(dir));
        }
        Ok(canonical)
    }

    /// Read an installed plugin's manifest and merge in its persisted enabled
    /// flag. Fails with [`PluginError::PluginNotInstalled`] if the directory or
    /// manifest is missing, and [`PluginError::InvalidRegistryState`] if the
    /// manifest id does not match the directory name.
    fn read_installed(
        &self,
        plugin_id: &str,
        metadata: &RegistryFile,
    ) -> Result<InstalledPlugin, PluginError> {
        let dir = self.plugin_dir(plugin_id)?;
        let manifest = self.load_registry_manifest(&dir)?;
        if manifest.id != plugin_id {
            return Err(PluginError::InvalidRegistryState(format!(
                "registry directory `{plugin_id}` contains plugin `{}`",
                manifest.id
            )));
        }
        manifest.resolve_entry(&dir)?;
        let enabled = metadata
            .plugins
            .get(plugin_id)
            .map(|state| state.enabled)
            .unwrap_or(false);
        Ok(InstalledPlugin {
            signed: manifest.signature.is_some(),
            manifest,
            dir,
            enabled,
        })
    }
}

/// A validated plugin source ready to be copied into the registry.
struct SourcePlugin {
    manifest: Manifest,
    manifest_json: String,
    entry_bytes: Vec<u8>,
}

impl SourcePlugin {
    fn load(source_dir: &Path, options: &InstallOptions) -> Result<Self, PluginError> {
        let dir = source_dir
            .canonicalize()
            .map_err(|err| PluginError::io(source_dir, err))?;
        let dir_meta = fs::metadata(&dir).map_err(|err| PluginError::io(&dir, err))?;
        if !dir_meta.is_dir() {
            return Err(PluginError::InvalidInstallSource(format!(
                "`{}` is not a directory",
                dir.display()
            )));
        }

        // The manifest must be a regular file inside the source directory.
        let manifest_path = dir.join(MANIFEST_FILE_NAME);
        let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                PluginError::InvalidInstallSource(format!(
                    "`{}` has no `{MANIFEST_FILE_NAME}`",
                    dir.display()
                ))
            } else {
                PluginError::io(&manifest_path, err)
            }
        })?;
        if manifest_meta.file_type().is_symlink() {
            return Err(PluginError::InvalidInstallSource(format!(
                "`{}` must not be a symlink",
                manifest_path.display()
            )));
        }
        if !manifest_meta.is_file() {
            return Err(PluginError::InvalidInstallSource(format!(
                "`{}` is not a regular file",
                manifest_path.display()
            )));
        }
        if manifest_meta.len() > MAX_MANIFEST_BYTES as u64 {
            return Err(PluginError::InvalidInstallSource(format!(
                "`{}` exceeds {MAX_MANIFEST_BYTES} bytes",
                manifest_path.display()
            )));
        }
        let manifest_json = fs::read_to_string(&manifest_path)
            .map_err(|err| PluginError::io(&manifest_path, err))?;
        let manifest = Manifest::from_json(&manifest_json)?;
        validate_registry_id(&manifest.id)?;

        // Same signature policy as `PluginHost::load_plugin`.
        if manifest.signature.is_some() {
            manifest.verify_signature(&options.trusted_keys)?;
        } else if !options.allow_unsigned {
            return Err(PluginError::MissingSignature(manifest.id.clone()));
        }

        // Resolve the entry inside the source directory (canonicalized, no
        // traversal and no symlink escape), then read it with a size cap.
        let entry_path = manifest.resolve_entry(&dir)?;
        let entry_meta =
            fs::metadata(&entry_path).map_err(|err| PluginError::io(&entry_path, err))?;
        if !entry_meta.is_file() {
            return Err(PluginError::EntryNotFile(entry_path));
        }
        if entry_meta.len() > options.max_module_bytes as u64 {
            return Err(PluginError::ModuleTooLarge {
                size: usize::try_from(entry_meta.len()).unwrap_or(usize::MAX),
                max: options.max_module_bytes,
            });
        }
        let entry_bytes = fs::read(&entry_path).map_err(|err| PluginError::io(&entry_path, err))?;
        if entry_bytes.len() > options.max_module_bytes {
            return Err(PluginError::ModuleTooLarge {
                size: entry_bytes.len(),
                max: options.max_module_bytes,
            });
        }

        Ok(Self {
            manifest,
            manifest_json,
            entry_bytes,
        })
    }
}

/// Write `plugin.json` and the entry module into a fresh staging directory,
/// then prove the staged copy is a valid plugin with an entry inside its own
/// directory.
fn populate_staging(staging: &Path, source: &SourcePlugin) -> Result<(), PluginError> {
    let manifest_path = staging.join(MANIFEST_FILE_NAME);
    write_file_synced(&manifest_path, source.manifest_json.as_bytes())?;

    let entry_relative = Manifest::validate_entry(&source.manifest.entry)?;
    let entry_path = staging.join(&entry_relative);
    if let Some(parent) = entry_path.parent() {
        fs::create_dir_all(parent).map_err(|err| PluginError::io(parent, err))?;
    }
    write_file_synced(&entry_path, &source.entry_bytes)?;

    // Validate the staged copy rather than trusting the source: this catches
    // short writes and any inconsistency before the directory becomes visible.
    let staged_json =
        fs::read_to_string(&manifest_path).map_err(|err| PluginError::io(&manifest_path, err))?;
    let staged = Manifest::from_json(&staged_json)?;
    staged.resolve_entry(staging)?;
    Ok(())
}

fn write_file_synced(path: &Path, bytes: &[u8]) -> Result<(), PluginError> {
    let mut file = fs::File::create(path).map_err(|err| PluginError::io(path, err))?;
    file.write_all(bytes)
        .map_err(|err| PluginError::io(path, err))?;
    file.sync_all().map_err(|err| PluginError::io(path, err))?;
    Ok(())
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hidden, process-unique name for staging, backup, trash and temp files.
fn temp_name(prefix: &str) -> String {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(".{prefix}-{}-{nanos:x}-{counter:x}", std::process::id())
}

/// Validate an id for use as a registry directory name: the manifest id rules
/// (`[a-z0-9._-]`, starts/ends alphanumeric, no `..`, at most 64 chars) plus
/// rejection of Windows reserved device names so a registry created on one
/// platform stays usable on another.
fn validate_registry_id(id: &str) -> Result<(), PluginError> {
    Manifest::validate_id(id)?;
    if is_windows_reserved_name(id) {
        return Err(PluginError::InvalidManifest {
            field: "id",
            reason: format!(
                "`{id}` is a reserved device name on Windows and cannot be used as a registry directory"
            ),
        });
    }
    Ok(())
}

/// True for `CON`, `PRN`, `AUX`, `NUL`, `COM0`-`COM9`, `LPT0`-`LPT9`, with or
/// without a trailing extension (`con.plugin` is reserved on Windows too).
fn is_windows_reserved_name(id: &str) -> bool {
    let base = id.split('.').next().unwrap_or(id).to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = base.as_bytes();
    bytes.len() == 4
        && (bytes.starts_with(b"COM") || bytes.starts_with(b"LPT"))
        && bytes[3].is_ascii_digit()
}

/// Best-effort directory fsync after a rename. Directory handles cannot be
/// opened for syncing with `std` on Windows, so this is Unix-only.
#[cfg(unix)]
fn sync_dir(path: &Path) {
    if let Ok(dir) = fs::File::open(path) {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_path: &Path) {}
