//! Error type for the plugin host.

use std::path::PathBuf;
use std::time::Duration;

use crate::manifest::Capability;

/// Every fallible operation in this crate returns `PluginError`.
///
/// Variants are deliberately specific so callers (and tests) can distinguish
/// policy failures (signature, capability, path traversal) from runtime
/// failures (fuel, timeout, trap, malformed guest ABI).
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    /// Filesystem failure with the path that caused it.
    #[error("I/O error at {}: {source}", .path.display())]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// The manifest file is not valid JSON or does not match the schema.
    #[error("invalid plugin manifest JSON: {0}")]
    ManifestJson(String),

    /// A manifest field failed semantic validation.
    #[error("invalid manifest field `{field}`: {reason}")]
    InvalidManifest {
        /// Name of the offending field.
        field: &'static str,
        /// Human-readable explanation.
        reason: String,
    },

    /// The manifest `entry` field is syntactically unsafe.
    #[error("plugin entry path `{0}` is not allowed: {1}")]
    InvalidEntryPath(String, String),

    /// The entry file resolves (for example through a symlink) outside the
    /// plugin directory.
    #[error("plugin entry `{entry}` resolves outside plugin directory `{dir}`")]
    EntryEscape {
        /// Entry as written in the manifest.
        entry: String,
        /// Canonical plugin directory.
        dir: PathBuf,
        /// Canonical target of the entry path.
        target: PathBuf,
    },

    /// The entry file does not exist.
    #[error("plugin entry file `{0}` was not found")]
    EntryNotFound(PathBuf),

    /// The entry path exists but is not a regular file.
    #[error("plugin entry `{0}` is not a regular file")]
    EntryNotFile(PathBuf),

    /// The compiled module exceeds the configured size limit.
    #[error("plugin module is too large: {size} bytes exceeds the limit of {max} bytes")]
    ModuleTooLarge {
        /// Actual module size.
        size: usize,
        /// Configured maximum.
        max: usize,
    },

    /// The host requires signatures and the manifest has none.
    #[error("plugin `{0}` is unsigned, but this host requires a valid Ed25519 signature")]
    MissingSignature(String),

    /// The manifest names a signature algorithm this host cannot verify.
    #[error("unsupported signature algorithm `{0}` (only `ed25519` is supported)")]
    UnsupportedSignatureAlgorithm(String),

    /// The signature names a key id that is not in the host trust store.
    #[error("signature key id `{0}` is not a trusted key")]
    UnknownSigningKey(String),

    /// The signature object is structurally malformed.
    #[error("malformed signature: {0}")]
    MalformedSignature(String),

    /// The signature is well-formed but does not verify the manifest content.
    #[error("Ed25519 signature verification failed for plugin `{0}`")]
    InvalidSignature(String),

    /// A WebAssembly component when this crate has no component-model support.
    ///
    /// Retained for API compatibility. This crate now hosts component-model
    /// plugins, so loading a component no longer returns this variant; a
    /// malformed component fails with [`PluginError::Compile`] or
    /// [`PluginError::InvalidAbi`] instead.
    #[error(
        "`{0}` is a WebAssembly component, but only core wasm modules are supported by this host"
    )]
    UnsupportedComponent(String),

    /// Wasmtime could not compile the module.
    #[error("failed to compile plugin module: {0}")]
    Compile(String),

    /// The plugin imports something outside the documented host interface.
    ///
    /// For core Wasm plugins `module`/`name` are the import's module and field;
    /// for component plugins the import name is reported with `module` set to
    /// `"component"` (for an unknown top-level import) or to the host interface
    /// name (for an unknown member of that interface).
    #[error("plugin imports unsupported host function `{module}::{name}`")]
    UnsupportedImport {
        /// Import module name (or `"component"` / a component interface name).
        module: String,
        /// Import field name (or the component import name).
        name: String,
    },

    /// The module does not export the documented entrypoint ABI.
    #[error("plugin ABI violation: {0}")]
    InvalidAbi(String),

    /// Wasmtime could not instantiate the module (for example a failing start
    /// function).
    #[error("failed to instantiate plugin: {0}")]
    Instantiate(String),

    /// The requested plugin id is not loaded.
    #[error("plugin `{0}` is not loaded")]
    PluginNotFound(String),

    /// A plugin with the same id is already loaded.
    #[error("plugin `{0}` is already loaded")]
    PluginAlreadyLoaded(String),

    /// A host call was rejected because the capability was not in the
    /// effective grant for this plugin.
    #[error("plugin `{plugin}` was denied capability `{capability}` because it was not granted")]
    CapabilityDenied {
        /// Plugin that attempted the call.
        plugin: String,
        /// Capability required by the call.
        capability: Capability,
    },

    /// The host could not serialize the input value.
    #[error("invalid plugin input: {0}")]
    InvalidInput(String),

    /// Input passed to [`crate::PluginHost::execute`] exceeds the configured
    /// limit.
    #[error("plugin input is too large: {size} bytes exceeds the limit of {max} bytes")]
    InputTooLarge {
        /// Serialized input size.
        size: usize,
        /// Configured maximum.
        max: usize,
    },

    /// The guest reported an output larger than the configured limit.
    #[error("plugin output is too large: {size} bytes exceeds the limit of {max} bytes")]
    OutputTooLarge {
        /// Reported output size.
        size: usize,
        /// Configured maximum.
        max: usize,
    },

    /// The guest output is not valid UTF-8 JSON.
    #[error("plugin returned invalid output: {0}")]
    InvalidOutput(String),

    /// A component-model plugin returned `err(message)` from its `run` export.
    ///
    /// This is a deliberate guest-reported failure (the component model's
    /// equivalent of a JS exception), distinct from traps and from malformed
    /// output. The core Wasm ABI has no error channel other than traps, so it
    /// never produces this variant.
    #[error("plugin returned an error: {0}")]
    GuestError(String),

    /// The guest exceeded its fuel budget.
    #[error("plugin exceeded its fuel budget of {fuel} units")]
    OutOfFuel {
        /// The fuel budget that was configured for the call.
        fuel: u64,
    },

    /// The guest exceeded its wall-clock timeout.
    #[error("plugin execution exceeded its timeout of {timeout:?}")]
    Timeout {
        /// The timeout that was configured for the call.
        timeout: Duration,
    },

    /// The guest trapped for any other reason.
    #[error("plugin execution trapped: {0}")]
    Trap(String),

    /// The host configuration is invalid (for example a missing workspace
    /// root while `workspace.read` is granted).
    #[error("invalid host configuration: {0}")]
    InvalidConfig(String),

    /// The plugin is already installed in the registry and the install did not
    /// ask to replace it.
    #[error("plugin `{0}` is already installed in the registry; request a replace to upgrade it")]
    PluginAlreadyInstalled(String),

    /// No plugin with this id is installed in the registry.
    #[error("plugin `{0}` is not installed in the registry")]
    PluginNotInstalled(String),

    /// The registry metadata or directory layout is invalid or unsafe.
    #[error("invalid plugin registry state: {0}")]
    InvalidRegistryState(String),

    /// The registry metadata file uses a format version this build does not
    /// understand.
    #[error("unsupported registry metadata schema version {found} (supported: {supported})")]
    UnsupportedRegistryVersion {
        /// Version found in the metadata file.
        found: u32,
        /// Version supported by this build.
        supported: u32,
    },

    /// The plugin declares a capability that the install policy does not allow.
    #[error(
        "plugin `{plugin}` declares capability `{capability}`, which is not allowed by the install policy"
    )]
    CapabilityNotAllowed {
        /// Plugin being installed.
        plugin: String,
        /// Capability the policy rejects.
        capability: Capability,
    },

    /// Replacing an installed plugin would grant it capabilities the installed
    /// version did not declare.
    #[error(
        "replacing plugin `{plugin}` would add capabilities {added:?}; set `allow_capability_escalation` to accept"
    )]
    CapabilityEscalation {
        /// Plugin being replaced.
        plugin: String,
        /// Capabilities the new version adds.
        added: Vec<Capability>,
    },

    /// A registry path is not confined to the registry root (it is, or passes
    /// through, a symlink or reparse point).
    #[error("registry path `{0}` is not confined to the registry root")]
    RegistryPathEscape(PathBuf),

    /// The plugin source directory is not suitable for installation.
    #[error("invalid plugin install source: {0}")]
    InvalidInstallSource(String),
}

impl PluginError {
    /// Convenience constructor for I/O errors.
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// True when the error is a policy refusal rather than a runtime failure.
    pub fn is_policy_error(&self) -> bool {
        matches!(
            self,
            Self::MissingSignature(_)
                | Self::UnsupportedSignatureAlgorithm(_)
                | Self::UnknownSigningKey(_)
                | Self::MalformedSignature(_)
                | Self::InvalidSignature(_)
                | Self::CapabilityDenied { .. }
                | Self::InvalidEntryPath(_, _)
                | Self::EntryEscape { .. }
                | Self::EntryNotFound(_)
                | Self::EntryNotFile(_)
                | Self::UnsupportedImport { .. }
                | Self::UnsupportedComponent(_)
                | Self::CapabilityNotAllowed { .. }
                | Self::CapabilityEscalation { .. }
                | Self::RegistryPathEscape(_)
        )
    }
}
