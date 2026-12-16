//! Plugin manifest schema, validation and entry-path resolution.
//!
//! A plugin lives in its own directory:
//!
//! ```text
//! my-plugin/
//!   plugin.json   <- crate::manifest::MANIFEST_FILE_NAME
//!   plugin.wasm   <- entry (core wasm module)
//! ```
//!
//! The manifest is strict JSON: unknown fields are rejected, ids are
//! restricted to a portable filename-safe pattern, versions must be valid
//! SemVer and `entry` must be a relative `.wasm` path that resolves inside the
//! plugin directory.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::{fs, io};

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

use crate::error::PluginError;
use crate::signature::{sign_manifest, verify_manifest_signature, Signature, TrustedKeys};

/// Name of the manifest file inside each plugin directory.
pub const MANIFEST_FILE_NAME: &str = "plugin.json";

/// The only signature algorithm supported by this crate.
pub const SIGNATURE_ALGORITHM: &str = "ed25519";

/// Maximum plugin id length.
pub const MAX_ID_LEN: usize = 64;
/// Maximum display name length.
pub const MAX_NAME_LEN: usize = 128;
/// Maximum description length.
pub const MAX_DESCRIPTION_LEN: usize = 4096;
/// Maximum entry path length.
pub const MAX_ENTRY_LEN: usize = 255;

/// A capability a plugin can declare and the host can grant.
///
/// Capabilities are deny-by-default: a plugin only receives the intersection
/// of what its manifest declares and what the host grants. Importing a host
/// function is always possible; *calling* it without the effective capability
/// fails the plugin execution with
/// [`PluginError::CapabilityDenied`](crate::PluginError::CapabilityDenied).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Capability {
    /// Write a message into the host's plugin log buffer.
    #[serde(rename = "log")]
    Log,
    /// Read files below the host's configured workspace root through
    /// `realwor.read_file`.
    #[serde(rename = "workspace.read")]
    WorkspaceRead,
}

impl Capability {
    /// Every capability understood by this version of the host.
    pub const ALL: [Capability; 2] = [Capability::Log, Capability::WorkspaceRead];

    /// Wire name used in manifests and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Capability::Log => "log",
            Capability::WorkspaceRead => "workspace.read",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "log" => Ok(Capability::Log),
            "workspace.read" => Ok(Capability::WorkspaceRead),
            other => Err(format!(
                "unknown capability `{other}` (supported: `log`, `workspace.read`)"
            )),
        }
    }
}

/// Parsed and validated plugin manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Unique, filename-safe plugin identifier (for example `com.example.hello`).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// SemVer version string.
    pub version: String,
    /// Short description; may be empty.
    pub description: String,
    /// Relative path (with `/` separators) to the `.wasm` entry module.
    pub entry: String,
    /// Capabilities the plugin declares it needs. An empty list means none.
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// Optional Ed25519 signature over [`Manifest::signing_bytes`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signature>,
}

impl Manifest {
    /// Path of the manifest inside `plugin_dir`.
    pub fn manifest_path(plugin_dir: &Path) -> PathBuf {
        plugin_dir.join(MANIFEST_FILE_NAME)
    }

    /// Read, parse and validate `<plugin_dir>/plugin.json`.
    pub fn load(plugin_dir: &Path) -> Result<Self, PluginError> {
        let path = Self::manifest_path(plugin_dir);
        let text = fs::read_to_string(&path).map_err(|err| PluginError::io(&path, err))?;
        Self::from_json(&text)
    }

    /// Parse and validate manifest JSON.
    pub fn from_json(json: &str) -> Result<Self, PluginError> {
        let manifest: Manifest =
            serde_json::from_str(json).map_err(|err| PluginError::ManifestJson(err.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validate every field that does not require filesystem access.
    ///
    /// Checks id syntax, SemVer, name, description and the syntactic safety of
    /// `entry`. Whether the entry exists and stays inside the plugin
    /// directory is checked by [`Manifest::resolve_entry`].
    pub fn validate(&self) -> Result<(), PluginError> {
        Self::validate_id(&self.id)?;

        if self.name.trim().is_empty() {
            return Err(invalid("name", "must not be empty"));
        }
        if self.name.chars().count() > MAX_NAME_LEN {
            return Err(invalid(
                "name",
                format!("must be at most {MAX_NAME_LEN} characters"),
            ));
        }
        if self.name.chars().any(char::is_control) {
            return Err(invalid("name", "must not contain control characters"));
        }

        semver::Version::parse(&self.version)
            .map_err(|err| invalid("version", format!("not valid SemVer: {err}")))?;

        if self.description.chars().count() > MAX_DESCRIPTION_LEN {
            return Err(invalid(
                "description",
                format!("must be at most {MAX_DESCRIPTION_LEN} characters"),
            ));
        }
        if self
            .description
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(invalid(
                "description",
                "must not contain control characters other than newline, carriage return and tab",
            ));
        }

        Self::validate_entry(&self.entry)?;
        Ok(())
    }

    /// Validate a plugin id.
    ///
    /// Allowed: 1-64 ASCII characters from `[a-z0-9._-]`, starting and ending
    /// with an ASCII alphanumeric, with no `..`. This makes ids safe to use as
    /// single directory names and prevents traversal.
    pub fn validate_id(id: &str) -> Result<(), PluginError> {
        let bytes = id.as_bytes();
        let alphanumeric = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
        let valid = !id.is_empty()
            && id.len() <= MAX_ID_LEN
            && !id.contains("..")
            && bytes.first().copied().is_some_and(alphanumeric)
            && bytes.last().copied().is_some_and(alphanumeric)
            && bytes
                .iter()
                .all(|b| alphanumeric(*b) || matches!(*b, b'.' | b'_' | b'-'));
        if valid {
            Ok(())
        } else {
            Err(invalid(
                "id",
                "must be 1-64 chars of ASCII lowercase letters, digits, `.`, `_` or `-`, start and end with an alphanumeric, and contain no `..`",
            ))
        }
    }

    /// Validate an `entry` string and return its cleaned relative path.
    ///
    /// Rejects empty paths, NUL, backslashes, colons, absolute paths, `.` and
    /// `..` components, and anything without a `.wasm` extension.
    pub fn validate_entry(entry: &str) -> Result<PathBuf, PluginError> {
        let invalid_entry =
            |reason: &str| PluginError::InvalidEntryPath(entry.to_owned(), reason.to_owned());

        if entry.is_empty() {
            return Err(invalid_entry("entry must not be empty"));
        }
        if entry.len() > MAX_ENTRY_LEN {
            return Err(invalid_entry("entry is too long"));
        }
        if entry.contains('\0') {
            return Err(invalid_entry("entry must not contain NUL"));
        }
        if entry.contains('\\') {
            return Err(invalid_entry("entry must use `/` separators"));
        }
        if entry.contains(':') {
            return Err(invalid_entry("entry must not contain `:`"));
        }
        if entry.ends_with('/') {
            return Err(invalid_entry("entry must name a file, not a directory"));
        }

        let path = Path::new(entry);
        if path.is_absolute() {
            return Err(invalid_entry(
                "entry must be relative to the plugin directory",
            ));
        }

        let mut relative = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => relative.push(part),
                _ => {
                    return Err(invalid_entry(
                        "entry must contain only normal path components (`..`, `.`, roots and prefixes are not allowed)",
                    ));
                }
            }
        }
        if relative.as_os_str().is_empty() {
            return Err(invalid_entry("entry must name a file"));
        }
        if relative.extension().and_then(|ext| ext.to_str()) != Some("wasm") {
            return Err(invalid_entry("entry must have a `.wasm` extension"));
        }
        Ok(relative)
    }

    /// Resolve `entry` against `plugin_dir` and prove that it cannot escape.
    ///
    /// The plugin directory and the entry are both canonicalized, so symlinks
    /// pointing outside the plugin directory are rejected with
    /// [`PluginError::EntryEscape`]. Missing entries yield
    /// [`PluginError::EntryNotFound`].
    pub fn resolve_entry(&self, plugin_dir: &Path) -> Result<PathBuf, PluginError> {
        let relative = Self::validate_entry(&self.entry)?;
        let dir = plugin_dir
            .canonicalize()
            .map_err(|err| PluginError::io(plugin_dir, err))?;
        let candidate = dir.join(&relative);
        let target = candidate.canonicalize().map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                PluginError::EntryNotFound(candidate.clone())
            } else {
                PluginError::io(&candidate, err)
            }
        })?;
        if !target.starts_with(&dir) {
            return Err(PluginError::EntryEscape {
                entry: self.entry.clone(),
                dir,
                target,
            });
        }
        let metadata = fs::metadata(&target).map_err(|err| PluginError::io(&target, err))?;
        if !metadata.is_file() {
            return Err(PluginError::EntryNotFile(target));
        }
        Ok(target)
    }

    /// Canonical bytes covered by the Ed25519 signature.
    ///
    /// This is the JSON object `{"id","name","version","description","entry","capabilities"}`
    /// serialized with fields in exactly that order, with capabilities sorted
    /// and de-duplicated. The `signature` field is never covered.
    pub fn signing_bytes(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct Payload<'a> {
            id: &'a str,
            name: &'a str,
            version: &'a str,
            description: &'a str,
            entry: &'a str,
            capabilities: Vec<Capability>,
        }

        let mut capabilities = self.capabilities.clone();
        capabilities.sort();
        capabilities.dedup();
        let payload = Payload {
            id: &self.id,
            name: &self.name,
            version: &self.version,
            description: &self.description,
            entry: &self.entry,
            capabilities,
        };
        serde_json::to_vec(&payload)
            .expect("manifest signing payload contains only strings and fieldless enums")
    }

    /// Sign this manifest with `signing_key`, replacing any existing
    /// signature. See [`crate::signature::sign_manifest`].
    pub fn sign(&mut self, key_id: &str, signing_key: &SigningKey) -> Result<(), PluginError> {
        sign_manifest(self, key_id, signing_key)
    }

    /// Verify this manifest's signature against `trusted_keys`.
    ///
    /// Unsigned manifests, unsupported algorithms, untrusted key ids,
    /// malformed signatures and cryptographic mismatches are all errors. See
    /// [`crate::signature::verify_manifest_signature`].
    pub fn verify_signature(&self, trusted_keys: &TrustedKeys) -> Result<(), PluginError> {
        verify_manifest_signature(self, trusted_keys)
    }
}

fn invalid(field: &'static str, reason: impl Into<String>) -> PluginError {
    PluginError::InvalidManifest {
        field,
        reason: reason.into(),
    }
}
