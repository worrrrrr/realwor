//! Plugin management and explicit execution state for Settings → Plugins.
//!
//! The panel is backed by `realwor_plugins::PluginRegistry` rooted at
//! `<data-dir>/plugins`. It lists installed plugins, installs from a local
//! source directory, enables/disables and removes them through the registry's
//! validated, staged, atomic operations, manages the trusted Ed25519 signing
//! keys used to verify plugin manifests, and runs an enabled plugin with JSON
//! input on a worker thread through the real `PluginHost`.
//!
//! * **Trusted keys.** Trusted keys are Ed25519 **public** keys (key id + 64
//!   hex characters) configured in the Plugins section. They are validated by
//!   `realwor_plugins::TrustedKeys` before anything is stored, persisted in
//!   `settings.json` (`plugin_trusted_keys`) by `AppState`, and passed to both
//!   `InstallOptions::trusted_keys` and the `PluginHost` used for explicit
//!   execution. They are not secrets: no API key or private key is stored here.
//! * **Signatures are fail-closed.** A signed manifest is always verified; it
//!   installs or loads only when its `key_id` names a trusted key. Removing the
//!   key makes the next install or Run fail with `not a trusted key`.
//!   Unsigned manifests are refused unless *Allow unsigned* is ticked; the
//!   same development opt-in also governs the host signature policy for Run.
//! * **Install/enable never execute.** Only the explicit Run action spawns the
//!   worker. The worker creates a fresh `PluginHost` for the selected plugin,
//!   grants the plugin's declared capabilities (the host intersects them with
//!   its own grant), exposes the workspace for `workspace.read`, and applies
//!   the host's fuel/timeout/memory limits. The UI thread stays free while the
//!   worker runs; `PluginsState::poll_execution` collects the result.
//! * **Clear failures.** A failed run records a classified
//!   [`PluginRunError`] (`Fuel`, `Timeout`, `Capability`, `Trap`, `Signature`,
//!   `Input`, `Other`) and the host's message. Output JSON and captured logs
//!   are kept for successful runs.
//! * **Atomic validation.** Adding or removing a trusted key validates first
//!   and mutates the map only on success. `AppState` then rewrites
//!   `settings.json` through its usual atomic settings save; a rejected entry
//!   leaves the map and the file unchanged.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use realwor_plugins::{
    ExecutionResult, HostConfig, InstallOptions, InstalledPlugin, Limits, PluginError, PluginHost,
    PluginRegistry, RegistryIssue, TrustedKeys,
};

/// Directory under the data directory that holds the managed plugin registry.
pub const PLUGINS_DIR_NAME: &str = "plugins";

/// Default JSON input for an explicit plugin Run (empty input is treated as
/// this value too).
pub const DEFAULT_RUN_INPUT: &str = "{}";

/// Category of a failed plugin run/load, used to show a clear reason in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginRunErrorKind {
    /// The guest exhausted its fuel (CPU instruction) budget.
    Fuel,
    /// The guest exceeded the wall-clock timeout.
    Timeout,
    /// The guest called a host function without the capability.
    Capability,
    /// The guest trapped (unreachable, memory fault, ...).
    Trap,
    /// The manifest signature was missing, untrusted or invalid.
    Signature,
    /// The input was too large or rejected by the host.
    Input,
    /// Any other error (I/O, compile, ABI, registry, ...).
    Other,
}

impl PluginRunErrorKind {
    /// Short label for the run error.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fuel => "Fuel exhausted",
            Self::Timeout => "Timed out",
            Self::Capability => "Capability denied",
            Self::Trap => "Plugin trapped",
            Self::Signature => "Signature rejected",
            Self::Input => "Invalid input",
            Self::Other => "Execution failed",
        }
    }

    /// One-line explanation shown under the error.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Fuel => {
                "The plugin used its whole fuel (CPU instruction) budget and was stopped."
            }
            Self::Timeout => {
                "The plugin exceeded the wall-clock execution timeout and was interrupted."
            }
            Self::Capability => {
                "The plugin called a host function it had not declared and been granted."
            }
            Self::Trap => "The guest trapped while running (for example `unreachable`).",
            Self::Signature => {
                "The manifest is unsigned or not signed by a trusted key: tick Allow unsigned (development only) or add the signing key under Trusted signing keys."
            }
            Self::Input => "The input did not pass the host's input checks.",
            Self::Other => "The plugin could not be loaded or executed; see the message above.",
        }
    }
}

/// Classify a host error into the categories the panel displays.
pub fn classify_plugin_error(error: &PluginError) -> PluginRunErrorKind {
    match error {
        PluginError::OutOfFuel { .. } => PluginRunErrorKind::Fuel,
        PluginError::Timeout { .. } => PluginRunErrorKind::Timeout,
        PluginError::CapabilityDenied { .. } => PluginRunErrorKind::Capability,
        PluginError::Trap(_) => PluginRunErrorKind::Trap,
        PluginError::MissingSignature(_)
        | PluginError::UnsupportedSignatureAlgorithm(_)
        | PluginError::UnknownSigningKey(_)
        | PluginError::MalformedSignature(_)
        | PluginError::InvalidSignature(_) => PluginRunErrorKind::Signature,
        PluginError::InvalidInput(_) | PluginError::InputTooLarge { .. } => {
            PluginRunErrorKind::Input
        }
        _ => PluginRunErrorKind::Other,
    }
}

/// A failed plugin run/load with its category and the host's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRunError {
    /// Category shown by the panel.
    pub kind: PluginRunErrorKind,
    /// Host/worker message (never a panic payload).
    pub message: String,
}

impl PluginRunError {
    /// Classify a [`PluginError`] from the real host.
    pub fn from_plugin_error(error: &PluginError) -> Self {
        Self {
            kind: classify_plugin_error(error),
            message: error.to_string(),
        }
    }

    /// An error raised by the UI/worker itself (for example a disabled plugin),
    /// not by the host.
    pub fn other(message: impl Into<String>) -> Self {
        Self {
            kind: PluginRunErrorKind::Other,
            message: message.into(),
        }
    }
}

/// Result of one explicit plugin Run, success or classified failure.
#[derive(Debug, Clone)]
pub struct PluginRunRecord {
    /// Plugin id the run targeted.
    pub plugin_id: String,
    /// JSON value passed to the plugin.
    pub input: serde_json::Value,
    /// Host execution result or a classified failure.
    pub result: Result<ExecutionResult, PluginRunError>,
    /// Wall-clock time from worker start to the returned result.
    pub elapsed: Duration,
}

/// UI state of the plugin manager (Settings → Plugins).
#[derive(Debug)]
pub struct PluginsState {
    /// Absolute `<data-dir>/plugins` path when the app has a data directory.
    root: Option<PathBuf>,
    registry: Option<PluginRegistry>,
    /// Workspace exposed to plugins that are granted `workspace.read`.
    workspace_root: Option<PathBuf>,
    /// Failure to open `<data-dir>/plugins` at startup (or on the last open).
    pub open_error: Option<String>,
    /// Installed plugins reported by the last successful scan, sorted by id.
    pub installed: Vec<InstalledPlugin>,
    /// Registry entries that looked like plugins but failed validation.
    pub issues: Vec<RegistryIssue>,
    /// Path typed into the install source field.
    pub source_input: String,
    /// Accept unsigned manifests. Off by default. Also the host's
    /// `allow_unsigned` policy for explicit Runs; signed manifests are always
    /// verified regardless of this flag.
    pub allow_unsigned: bool,
    /// Replace an existing plugin with the same id. Off by default.
    pub replace_existing: bool,
    /// Most recent failed operation, displayed by the panel.
    pub last_error: Option<String>,
    /// Most recent successful operation, displayed by the panel.
    pub last_message: Option<String>,
    /// Trusted Ed25519 public keys keyed by key id, stored as lowercase hex.
    /// Validated before insertion; persisted in `settings.json`.
    trusted_keys: BTreeMap<String, String>,
    /// Key id typed into the "add trusted key" field.
    pub key_id_input: String,
    /// Hex public key typed into the "add trusted key" field.
    pub key_hex_input: String,
    /// Plugin id selected for the next explicit Run (empty when none enabled).
    pub run_plugin_id: String,
    /// JSON input for the next explicit Run; defaults to `{}`.
    pub run_input: String,
    /// Resource limits for the next Run. Defaults to `HostConfig` defaults;
    /// exposed so embedding/tests can exercise the host's timeout path.
    pub run_limits: Limits,
    /// True while the Run worker is in flight.
    pub running: bool,
    /// Result of the most recent completed Run, if any.
    pub last_run: Option<PluginRunRecord>,
    /// Plugin id the in-flight worker is running.
    running_plugin_id: Option<String>,
    /// Channel from the Run worker to the UI thread.
    run_rx: Option<Receiver<PluginRunRecord>>,
}

impl PluginsState {
    /// Open the registry under `<data_dir>/plugins`, creating the directory if
    /// needed. A failure is stored in [`Self::open_error`] and surfaced by the
    /// panel; it does not prevent the rest of the app from working.
    pub fn open(data_dir: &Path) -> Self {
        let root = data_dir.join(PLUGINS_DIR_NAME);
        let mut state = Self {
            root: Some(root.clone()),
            registry: None,
            workspace_root: None,
            open_error: None,
            installed: Vec::new(),
            issues: Vec::new(),
            source_input: String::new(),
            allow_unsigned: false,
            replace_existing: false,
            last_error: None,
            last_message: None,
            trusted_keys: BTreeMap::new(),
            key_id_input: String::new(),
            key_hex_input: String::new(),
            run_plugin_id: String::new(),
            run_input: DEFAULT_RUN_INPUT.to_owned(),
            run_limits: Limits::default(),
            running: false,
            last_run: None,
            running_plugin_id: None,
            run_rx: None,
        };
        match PluginRegistry::open(&root) {
            Ok(registry) => {
                state.registry = Some(registry);
                state.refresh();
            }
            Err(error) => {
                state.open_error = Some(format!(
                    "Could not open the plugin registry at {}: {error}",
                    root.display()
                ));
            }
        }
        state
    }

    /// State for an app without a data directory (`AppState::new`): plugin
    /// management is unavailable and the panel says so.
    pub fn in_memory() -> Self {
        Self {
            root: None,
            registry: None,
            workspace_root: None,
            open_error: None,
            installed: Vec::new(),
            issues: Vec::new(),
            source_input: String::new(),
            allow_unsigned: false,
            replace_existing: false,
            last_error: None,
            last_message: None,
            trusted_keys: BTreeMap::new(),
            key_id_input: String::new(),
            key_hex_input: String::new(),
            run_plugin_id: String::new(),
            run_input: DEFAULT_RUN_INPUT.to_owned(),
            run_limits: Limits::default(),
            running: false,
            last_run: None,
            running_plugin_id: None,
            run_rx: None,
        }
    }

    /// The registry root (`<data-dir>/plugins`) when a data directory exists.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Whether the registry opened successfully.
    pub fn is_ready(&self) -> bool {
        self.registry.is_some()
    }

    /// Set the workspace root exposed to plugins granted `workspace.read`.
    pub fn set_workspace_root(&mut self, workspace: impl Into<PathBuf>) {
        self.workspace_root = Some(workspace.into());
    }

    /// The configured trusted signing keys (key id → lowercase hex public key).
    pub fn trusted_keys(&self) -> &BTreeMap<String, String> {
        &self.trusted_keys
    }

    /// Reload installed plugins and issues from disk. The Run selection is
    /// adjusted so it always names an enabled plugin (or is empty).
    pub fn refresh(&mut self) {
        let Some(registry) = self.registry.as_ref() else {
            return;
        };
        match registry.scan() {
            Ok(listing) => {
                self.installed = listing.plugins;
                self.issues = listing.issues;
            }
            Err(error) => {
                self.installed.clear();
                self.issues.clear();
                self.last_error = Some(format!("Could not list installed plugins: {error}"));
            }
        }
        self.ensure_run_selection();
    }

    /// Keep the Run selection on an enabled plugin: keep the current choice
    /// while it is valid, otherwise fall back to the first enabled plugin.
    fn ensure_run_selection(&mut self) {
        let still_valid = self
            .installed
            .iter()
            .any(|plugin| plugin.enabled && plugin.manifest.id == self.run_plugin_id);
        if !still_valid {
            self.run_plugin_id = self
                .installed
                .iter()
                .find(|plugin| plugin.enabled)
                .map(|plugin| plugin.manifest.id.clone())
                .unwrap_or_default();
        }
    }

    /// Install the plugin from the directory typed into [`Self::source_input`]
    /// with the current option checkboxes and the configured trusted keys.
    ///
    /// The manifest/signature policy, entry-path confinement and capability
    /// policy are enforced by [`PluginRegistry::install_from_source`]. New
    /// plugins are installed disabled (the registry default); the user enables
    /// them explicitly. Returns the installed plugin on success and records the
    /// outcome in [`Self::last_error`] / [`Self::last_message`].
    pub fn install_from_input(&mut self) -> Result<InstalledPlugin, String> {
        let source = self.source_input.trim().trim_matches('"').to_owned();
        if self.registry.is_none() {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        if source.is_empty() {
            let message =
                "Enter the local directory that contains plugin.json before installing.".to_owned();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        let trusted_keys = match self.trusted_key_store() {
            Ok(keys) => keys,
            Err(message) => {
                self.last_error = Some(message.clone());
                self.last_message = None;
                return Err(message);
            }
        };
        let options = InstallOptions {
            trusted_keys,
            allow_unsigned: self.allow_unsigned,
            replace: self.replace_existing,
            ..InstallOptions::default()
        };
        let result = self
            .registry
            .as_mut()
            .expect("registry presence checked above")
            .install_from_source(Path::new(&source), &options);
        match result {
            Ok(plugin) => {
                self.last_error = None;
                self.last_message = Some(format!(
                    "Installed {} {} ({}) — disabled by default; enable it in the list below.",
                    plugin.manifest.name, plugin.manifest.version, plugin.manifest.id
                ));
                self.refresh();
                Ok(plugin)
            }
            Err(error) => {
                let message = error.to_string();
                self.last_error = Some(message.clone());
                self.last_message = None;
                Err(message)
            }
        }
    }

    /// Persist the enabled flag of an installed plugin.
    pub fn set_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<(), String> {
        let Some(registry) = self.registry.as_mut() else {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        };
        match registry.set_enabled(plugin_id, enabled) {
            Ok(plugin) => {
                self.last_error = None;
                self.last_message = Some(format!(
                    "Plugin {} {} is now {}.",
                    plugin.manifest.name,
                    plugin.manifest.version,
                    if enabled { "enabled" } else { "disabled" }
                ));
                self.refresh();
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.last_error = Some(message.clone());
                self.last_message = None;
                Err(message)
            }
        }
    }

    /// Uninstall a plugin from the registry.
    pub fn remove(&mut self, plugin_id: &str) -> Result<(), String> {
        let Some(registry) = self.registry.as_mut() else {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        };
        match registry.remove(plugin_id) {
            Ok(plugin) => {
                self.last_error = None;
                self.last_message = Some(format!(
                    "Removed {} {} ({}) from the registry.",
                    plugin.manifest.name, plugin.manifest.version, plugin.manifest.id
                ));
                self.refresh();
                Ok(())
            }
            Err(error) => {
                let message = error.to_string();
                self.last_error = Some(message.clone());
                self.last_message = None;
                Err(message)
            }
        }
    }

    // -- trusted signing keys -------------------------------------------------

    /// Build the `TrustedKeys` store from the validated configured keys.
    fn trusted_key_store(&self) -> Result<TrustedKeys, String> {
        let mut store = TrustedKeys::new();
        for (key_id, key_hex) in &self.trusted_keys {
            store.insert_hex(key_id, key_hex).map_err(|error| {
                format!("configured trusted signing key `{key_id}` is invalid: {error}")
            })?;
        }
        Ok(store)
    }

    /// Replace the configured trusted keys from `settings.json` entries.
    ///
    /// Every entry is validated with `TrustedKeys::insert_hex`; valid entries
    /// are loaded, invalid ones are skipped and reported in the returned list
    /// (the caller shows them as a warning). Nothing is written here.
    pub fn load_trusted_keys(&mut self, entries: &BTreeMap<String, String>) -> Vec<String> {
        let mut rejected = Vec::new();
        for (key_id, key_hex) in entries {
            let key_id = key_id.trim();
            let key_hex = key_hex.trim();
            if key_id.is_empty() || self.trusted_keys.contains_key(key_id) {
                rejected.push(format!("`{key_id}`: empty or duplicate key id"));
                continue;
            }
            let mut probe = TrustedKeys::new();
            match probe.insert_hex(key_id, key_hex) {
                Ok(()) => {
                    self.trusted_keys
                        .insert(key_id.to_owned(), key_hex.to_ascii_lowercase());
                }
                Err(error) => rejected.push(format!("`{key_id}`: {error}")),
            }
        }
        rejected
    }

    /// Add a trusted Ed25519 signing public key.
    ///
    /// Both the key id and the 32-byte public key (64 hex characters) are
    /// validated with `TrustedKeys::insert_hex` before the map is touched, so a
    /// rejected entry is never partially stored. Adding an already-configured
    /// key id is refused instead of silently overwriting the key. Persistence
    /// happens in `AppState` through `settings.json`.
    pub fn add_trusted_key(&mut self, key_id: &str, key_hex: &str) -> Result<(), String> {
        if self.registry.is_none() {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        let key_id = key_id.trim();
        let key_hex = key_hex.trim();
        let message = if key_id.is_empty() {
            Some("Enter a signing key id (1-64 ASCII letters, digits, `.`, `_` or `-`).".to_owned())
        } else if key_hex.is_empty() {
            Some("Enter the Ed25519 public key as 64 hex characters.".to_owned())
        } else if self.trusted_keys.contains_key(key_id) {
            Some(format!(
                "Trusted signing key `{key_id}` is already configured; remove it before adding it again."
            ))
        } else {
            let mut probe = TrustedKeys::new();
            match probe.insert_hex(key_id, key_hex) {
                Ok(()) => None,
                Err(error) => Some(format!("Invalid trusted signing key: {error}")),
            }
        };
        if let Some(message) = message {
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        self.trusted_keys
            .insert(key_id.to_owned(), key_hex.to_ascii_lowercase());
        self.last_error = None;
        self.last_message = Some(format!("Trusted signing key `{key_id}` added."));
        Ok(())
    }

    /// Add the key typed into [`Self::key_id_input`] / [`Self::key_hex_input`].
    /// The inputs are cleared only after a successful add.
    pub fn add_trusted_key_from_input(&mut self) -> Result<(), String> {
        let key_id = self.key_id_input.trim().to_owned();
        let key_hex = self.key_hex_input.trim().to_owned();
        self.add_trusted_key(&key_id, &key_hex)?;
        self.key_id_input.clear();
        self.key_hex_input.clear();
        Ok(())
    }

    /// Remove a configured trusted signing key by key id.
    pub fn remove_trusted_key(&mut self, key_id: &str) -> Result<(), String> {
        if self.registry.is_none() {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        let key_id = key_id.trim();
        if self.trusted_keys.remove(key_id).is_none() {
            let message = format!("Trusted signing key `{key_id}` is not configured.");
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        }
        self.last_error = None;
        self.last_message = Some(format!("Trusted signing key `{key_id}` removed."));
        Ok(())
    }

    // -- explicit execution ---------------------------------------------------

    /// True while the Run worker is in flight.
    pub fn is_executing(&self) -> bool {
        self.running
    }

    /// Plugin id the in-flight worker is executing, if any.
    pub fn running_plugin_id(&self) -> Option<&str> {
        self.running_plugin_id.as_deref()
    }

    /// Record a failed operation and return the message to the caller.
    fn fail(&mut self, message: impl Into<String>) -> String {
        let message = message.into();
        self.last_error = Some(message.clone());
        self.last_message = None;
        message
    }

    /// Start an explicit Run of the selected enabled plugin on a worker thread.
    ///
    /// The input is the JSON in [`Self::run_input`] (blank means `{}`),
    /// validated before any worker starts. The selected plugin must be
    /// installed and enabled; installing/enabling alone never reaches this
    /// method. Returns immediately after spawning; `PluginsState::poll_execution`
    /// (called from `AppState::pump_backend`) collects the result. The worker
    /// uses the configured trusted keys, the `allow_unsigned` opt-in, the
    /// host's default fuel/timeout limits from [`Self::run_limits`], and grants
    /// the plugin's declared capabilities.
    pub fn start_run(&mut self) -> Result<(), String> {
        if self.running {
            return Err(self.fail("A plugin is already running; wait for it to finish."));
        }
        let Some(registry) = self.registry.clone() else {
            let message = self.unavailable_message();
            self.last_error = Some(message.clone());
            self.last_message = None;
            return Err(message);
        };
        if self.run_plugin_id.is_empty() {
            return Err(self.fail("Select an enabled plugin to run."));
        }
        let plugin_id = self.run_plugin_id.clone();
        let enabled = self
            .installed
            .iter()
            .find(|plugin| plugin.manifest.id == plugin_id)
            .map(|plugin| plugin.enabled);
        match enabled {
            None => {
                return Err(self.fail(format!(
                    "Plugin `{plugin_id}` is not installed in the registry."
                )))
            }
            Some(false) => {
                return Err(self.fail(format!(
                    "Plugin `{plugin_id}` is disabled; enable it before running."
                )))
            }
            Some(true) => {}
        }
        let input_text = self.run_input.trim().to_owned();
        let input_text = if input_text.is_empty() {
            DEFAULT_RUN_INPUT.to_owned()
        } else {
            input_text
        };
        let input: serde_json::Value = match serde_json::from_str(&input_text) {
            Ok(value) => value,
            Err(error) => return Err(self.fail(format!("Invalid JSON input: {error}"))),
        };
        let trusted_keys = match self.trusted_key_store() {
            Ok(keys) => keys,
            Err(message) => return Err(self.fail(message)),
        };
        let workspace_root = self.workspace_root.clone();
        let limits = self.run_limits.clone();
        let allow_unsigned = self.allow_unsigned;
        let (tx, rx) = mpsc::channel();
        let worker_plugin_id = plugin_id.clone();
        let worker_input = input.clone();
        let spawn = thread::Builder::new()
            .name("realwor-plugin-run".to_owned())
            .spawn(move || {
                let record = execute_plugin_run(
                    &registry,
                    &trusted_keys,
                    allow_unsigned,
                    workspace_root.as_deref(),
                    limits,
                    &worker_plugin_id,
                    worker_input,
                );
                let _ = tx.send(record);
            });
        match spawn {
            Ok(_handle) => {
                self.run_rx = Some(rx);
                self.running = true;
                self.running_plugin_id = Some(plugin_id.clone());
                self.last_run = None;
                self.last_error = None;
                self.last_message = Some(format!("Running plugin `{plugin_id}`…"));
                Ok(())
            }
            Err(error) => {
                Err(self.fail(format!("Could not start the plugin worker thread: {error}")))
            }
        }
    }

    /// Collect the result of an in-flight Run, if the worker has finished.
    /// Returns `true` when a result was applied. Called from
    /// `AppState::pump_backend` on the UI thread.
    pub fn poll_execution(&mut self) -> bool {
        let Some(rx) = self.run_rx.as_ref() else {
            return false;
        };
        let outcome = rx.try_recv();
        match outcome {
            Ok(record) => {
                let succeeded = record.result.is_ok();
                let plugin_id = record.plugin_id.clone();
                self.last_run = Some(record);
                self.running = false;
                self.run_rx = None;
                self.running_plugin_id = None;
                if succeeded {
                    self.last_error = None;
                    self.last_message = Some(format!("Plugin `{plugin_id}` finished."));
                } else {
                    self.last_message = None;
                }
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                let plugin_id = self
                    .running_plugin_id
                    .take()
                    .unwrap_or_else(|| self.run_plugin_id.clone());
                self.running = false;
                self.run_rx = None;
                self.last_run = Some(PluginRunRecord {
                    plugin_id,
                    input: serde_json::Value::Null,
                    result: Err(PluginRunError::other(
                        "the plugin execution worker stopped without returning a result",
                    )),
                    elapsed: Duration::ZERO,
                });
                self.last_message = None;
                true
            }
        }
    }

    fn unavailable_message(&self) -> String {
        if let Some(error) = &self.open_error {
            error.clone()
        } else {
            "Plugin management needs a data directory; this app is running in memory.".to_owned()
        }
    }
}

/// Run one plugin on the worker thread through the real `PluginHost`.
///
/// The plugin is re-read from the registry so the worker validates that it is
/// still installed and enabled, then loaded with the given signature policy
/// (trusted keys plus the development allow-unsigned opt-in), the plugin's
/// declared capabilities, the workspace root and limits. Only the selected
/// plugin is compiled/loaded, so a different broken plugin cannot block it.
fn execute_plugin_run(
    registry: &PluginRegistry,
    trusted_keys: &TrustedKeys,
    allow_unsigned: bool,
    workspace_root: Option<&Path>,
    limits: Limits,
    plugin_id: &str,
    input: serde_json::Value,
) -> PluginRunRecord {
    let started = Instant::now();
    let result = (|| -> Result<ExecutionResult, PluginRunError> {
        let installed = registry
            .get(plugin_id)
            .map_err(|error| PluginRunError::from_plugin_error(&error))?
            .ok_or_else(|| {
                PluginRunError::other(format!(
                    "plugin `{plugin_id}` is not installed in the registry"
                ))
            })?;
        if !installed.enabled {
            return Err(PluginRunError::other(format!(
                "plugin `{plugin_id}` is disabled; enable it before running"
            )));
        }
        let config = HostConfig {
            allow_unsigned,
            trusted_keys: trusted_keys.clone(),
            granted_capabilities: installed.manifest.capabilities.clone(),
            workspace_root: workspace_root.map(Path::to_path_buf),
            limits,
        };
        let mut host =
            PluginHost::new(config).map_err(|error| PluginRunError::from_plugin_error(&error))?;
        host.load_plugin(&installed.dir)
            .map_err(|error| PluginRunError::from_plugin_error(&error))?;
        host.execute(plugin_id, &input)
            .map_err(|error| PluginRunError::from_plugin_error(&error))
    })();
    PluginRunRecord {
        plugin_id: plugin_id.to_owned(),
        input,
        result,
        elapsed: started.elapsed(),
    }
}

/// Comma-separated declared capabilities, or `none`.
pub fn capabilities_label(plugin: &InstalledPlugin) -> String {
    if plugin.manifest.capabilities.is_empty() {
        return "none".to_owned();
    }
    plugin
        .manifest
        .capabilities
        .iter()
        .map(|capability| capability.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Signature status for the installed plugin row. The registry verified a
/// signed manifest at install time; this label reports what the manifest says.
pub fn signature_label(plugin: &InstalledPlugin) -> String {
    match &plugin.manifest.signature {
        Some(signature) => format!(
            "signed · Ed25519 key `{}` (verified at install time)",
            signature.key_id
        ),
        None => "unsigned (accepted only with the allow-unsigned option)".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_plugins::Capability;

    #[test]
    fn host_errors_are_classified_for_the_panel() {
        assert_eq!(
            classify_plugin_error(&PluginError::OutOfFuel { fuel: 10 }),
            PluginRunErrorKind::Fuel
        );
        assert_eq!(
            classify_plugin_error(&PluginError::Timeout {
                timeout: Duration::from_millis(10)
            }),
            PluginRunErrorKind::Timeout
        );
        assert_eq!(
            classify_plugin_error(&PluginError::CapabilityDenied {
                plugin: "p".to_owned(),
                capability: Capability::Log,
            }),
            PluginRunErrorKind::Capability
        );
        assert_eq!(
            classify_plugin_error(&PluginError::Trap("unreachable".to_owned())),
            PluginRunErrorKind::Trap
        );
        assert_eq!(
            classify_plugin_error(&PluginError::UnknownSigningKey("k".to_owned())),
            PluginRunErrorKind::Signature
        );
        assert_eq!(
            classify_plugin_error(&PluginError::InvalidInput("bad".to_owned())),
            PluginRunErrorKind::Input
        );
        assert_eq!(
            classify_plugin_error(&PluginError::PluginNotFound("p".to_owned())),
            PluginRunErrorKind::Other
        );
        let error = PluginRunError::from_plugin_error(&PluginError::OutOfFuel { fuel: 7 });
        assert_eq!(error.kind, PluginRunErrorKind::Fuel);
        assert!(error.message.contains("fuel"), "message: {}", error.message);
        assert!(!PluginRunErrorKind::Fuel.hint().is_empty());
    }
}
