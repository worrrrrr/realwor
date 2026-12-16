//! Durable storage for the desktop shell.
//!
//! Two pieces live in the per-user data directory:
//!
//! * `realwor.redb` — a [`realwor_store::RedbStore`] holding sessions, runs,
//!   messages and per-run event streams. [`SharedStore`] wraps the store in an
//!   `Arc<Mutex<_>>` and implements [`SessionStore`] + [`EventStore`] by locking
//!   per operation, so the UI thread and run worker threads can share one store
//!   without holding the lock across provider/tool work. The runtime consumes it
//!   as a real [`realwor_runtime::RunStore`] through
//!   `AgentRuntime::run_with_store`.
//! * `settings.json` — provider kind, per-provider endpoint/model, permission
//!   mode, the workspace root, the optional update-manifest URL and the
//!   configured trusted plugin signing public keys. API keys are **never**
//!   written to disk: they are simply not part of [`SettingsFile`] and stay in
//!   memory for the process lifetime.
//!
//! The store is opened once by [`AppState::open`](crate::state::AppState::open).
//! All paths are explicit; nothing is created outside the data directory.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use realwor_agent_core::{
    AgentError, AgentEvent, EventRecord, EventStore, Message, MessageId, Run, RunId, Session,
    SessionId, SessionStore,
};
use realwor_store::RedbStore;
use serde::{Deserialize, Serialize};

use crate::provider::{EndpointConfig, ProviderKind, ProviderSettings};

/// File name of the redb database inside the data directory.
pub const STORE_FILE_NAME: &str = "realwor.redb";
/// File name of the JSON settings file inside the data directory.
pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// Default per-user data directory.
///
/// * Windows: `%APPDATA%\Realwor` (fallback `%USERPROFILE%\AppData\Roaming\Realwor`)
/// * macOS: `~/Library/Application Support/Realwor`
/// * Linux/other Unix: `$XDG_DATA_HOME/realwor` (fallback `~/.local/share/realwor`)
/// * Last resort when no home directory is known: `./.realwor`
pub fn default_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty());
    if cfg!(windows) {
        if let Some(appdata) = non_empty_env("APPDATA") {
            return appdata.join("Realwor");
        }
        if let Some(home) = &home {
            return home.join("AppData").join("Roaming").join("Realwor");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = &home {
            return home
                .join("Library")
                .join("Application Support")
                .join("Realwor");
        }
    } else {
        if let Some(xdg) = non_empty_env("XDG_DATA_HOME") {
            return xdg.join("realwor");
        }
        if let Some(home) = &home {
            return home.join(".local").join("share").join("realwor");
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".realwor")
}

fn non_empty_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

/// Thread-safe handle to one [`RedbStore`].
///
/// Every trait method locks the mutex for the duration of a single store
/// operation (one redb transaction), never for a whole run, so a worker thread
/// blocked on a provider or tool call cannot stall the UI's persistence writes
/// and vice versa.
#[derive(Clone, Debug)]
pub struct SharedStore {
    inner: Arc<Mutex<RedbStore>>,
}

impl SharedStore {
    /// Wrap an opened store.
    pub fn new(store: RedbStore) -> Self {
        Self {
            inner: Arc::new(Mutex::new(store)),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, RedbStore>, AgentError> {
        self.inner.lock().map_err(|_| {
            AgentError::io(
                "locking session store",
                io::Error::other("the session store mutex is poisoned"),
            )
        })
    }

    /// Lock the underlying store for an intrinsic method that is not part of
    /// the [`SessionStore`]/[`EventStore`] traits (for example
    /// [`RedbStore::search_messages`]).
    pub fn lock_store(&self) -> Result<MutexGuard<'_, RedbStore>, AgentError> {
        self.lock()
    }

    /// Case-insensitive linear search over stored messages (newest first).
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<Message>, AgentError> {
        let guard = self.lock()?;
        guard.search_messages_bounded(query, limit)
    }
}

impl SessionStore for SharedStore {
    fn upsert_session(&mut self, session: Session) -> Result<(), AgentError> {
        let mut guard = self.lock()?;
        SessionStore::upsert_session(&mut *guard, session)
    }

    fn get_session(&self, id: &SessionId) -> Result<Option<Session>, AgentError> {
        let guard = self.lock()?;
        SessionStore::get_session(&*guard, id)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, AgentError> {
        let guard = self.lock()?;
        SessionStore::list_sessions(&*guard)
    }

    fn delete_session(&mut self, id: &SessionId) -> Result<bool, AgentError> {
        let mut guard = self.lock()?;
        SessionStore::delete_session(&mut *guard, id)
    }

    fn upsert_run(&mut self, run: Run) -> Result<(), AgentError> {
        let mut guard = self.lock()?;
        SessionStore::upsert_run(&mut *guard, run)
    }

    fn get_run(&self, id: &RunId) -> Result<Option<Run>, AgentError> {
        let guard = self.lock()?;
        SessionStore::get_run(&*guard, id)
    }

    fn list_runs(&self, session_id: &SessionId) -> Result<Vec<Run>, AgentError> {
        let guard = self.lock()?;
        SessionStore::list_runs(&*guard, session_id)
    }

    fn upsert_message(&mut self, message: Message) -> Result<(), AgentError> {
        let mut guard = self.lock()?;
        SessionStore::upsert_message(&mut *guard, message)
    }

    fn get_message(&self, id: &MessageId) -> Result<Option<Message>, AgentError> {
        let guard = self.lock()?;
        SessionStore::get_message(&*guard, id)
    }

    fn list_messages(&self, session_id: &SessionId) -> Result<Vec<Message>, AgentError> {
        let guard = self.lock()?;
        SessionStore::list_messages(&*guard, session_id)
    }
}

impl EventStore for SharedStore {
    fn append_event(&mut self, event: AgentEvent) -> Result<EventRecord, AgentError> {
        let mut guard = self.lock()?;
        EventStore::append_event(&mut *guard, event)
    }

    fn list_events(&self, run_id: &RunId) -> Result<Vec<EventRecord>, AgentError> {
        let guard = self.lock()?;
        EventStore::list_events(&*guard, run_id)
    }

    fn list_events_since(
        &self,
        run_id: &RunId,
        after_seq: u64,
    ) -> Result<Vec<EventRecord>, AgentError> {
        let guard = self.lock()?;
        EventStore::list_events_since(&*guard, run_id, after_seq)
    }
}

/// One opened data directory: the shared store and the file paths inside it.
#[derive(Clone, Debug)]
pub struct Storage {
    data_dir: PathBuf,
    store_path: PathBuf,
    settings_path: PathBuf,
    /// Thread-safe store shared with run workers.
    pub store: SharedStore,
}

impl Storage {
    /// Create the data directory if needed and open (or create)
    /// `<data_dir>/realwor.redb`.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, String> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir).map_err(|error| {
            format!(
                "could not create data directory {}: {error}",
                data_dir.display()
            )
        })?;
        let store_path = data_dir.join(STORE_FILE_NAME);
        let settings_path = data_dir.join(SETTINGS_FILE_NAME);
        let store = RedbStore::open(&store_path).map_err(|error| {
            format!(
                "could not open session store at {}: {error}",
                store_path.display()
            )
        })?;
        Ok(Self {
            data_dir,
            store_path,
            settings_path,
            store: SharedStore::new(store),
        })
    }

    /// The data directory this storage was opened from.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Path of the redb database file.
    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    /// Path of the JSON settings file.
    pub fn settings_path(&self) -> &Path {
        &self.settings_path
    }

    /// Read `<data-dir>/settings.json`. `Ok(None)` means the file does not
    /// exist yet; a corrupt or unreadable file is an error.
    pub fn load_settings(&self) -> Result<Option<SettingsFile>, String> {
        let text = match std::fs::read_to_string(&self.settings_path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(format!(
                    "could not read settings file {}: {error}",
                    self.settings_path.display()
                ))
            }
        };
        let file: SettingsFile = serde_json::from_str(&text).map_err(|error| {
            format!(
                "settings file {} is not valid: {error}",
                self.settings_path.display()
            )
        })?;
        Ok(Some(file))
    }

    /// Write `<data-dir>/settings.json` atomically (temp file + rename).
    pub fn save_settings(&self, json: &str) -> Result<(), String> {
        let temporary = self.settings_path.with_extension("json.tmp");
        std::fs::write(&temporary, json).map_err(|error| {
            format!(
                "could not write settings file {}: {error}",
                temporary.display()
            )
        })?;
        std::fs::rename(&temporary, &self.settings_path).map_err(|error| {
            format!(
                "could not replace settings file {}: {error}",
                self.settings_path.display()
            )
        })?;
        Ok(())
    }
}

/// One provider endpoint as stored in `settings.json`. No API key field exists
/// on purpose: keys are memory-only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredEndpoint {
    /// Base URL, when present in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Model id, when present in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl StoredEndpoint {
    fn from_config(config: &EndpointConfig) -> Self {
        Self {
            base_url: Some(config.base_url.clone()),
            model: Some(config.model.clone()),
        }
    }
}

/// The JSON document persisted as `<data-dir>/settings.json`.
///
/// It intentionally has no field for API keys; [`SettingsFile::apply_to`]
/// never touches `EndpointConfig::api_key`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsFile {
    /// Schema version (currently `1`).
    pub version: u32,
    /// Provider kind token (`mock`, `openai`, `anthropic`, `ollama`).
    pub provider: String,
    /// Permission mode token (`read_only`, `workspace_write`, `full_access`).
    pub permission_mode: String,
    /// Endpoint/model per provider, keyed by provider token.
    pub endpoints: BTreeMap<String, StoredEndpoint>,
    /// Workspace root (canonical path) for the next launch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// URL of the JSON update manifest checked by the Settings → Updates
    /// section. Omitted when empty. It is not a secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_manifest_url: Option<String>,
    /// Trusted Ed25519 **public** keys for plugin manifest verification, keyed
    /// by key id and stored as lowercase hex. Omitted when empty. Public keys
    /// are not secrets; no API key or private key is ever stored here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugin_trusted_keys: BTreeMap<String, String>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            version: 1,
            provider: ProviderKind::Mock.provider_id().to_owned(),
            permission_mode: permission_mode_token(
                realwor_agent_core::PermissionMode::WorkspaceWrite,
            )
            .to_owned(),
            endpoints: BTreeMap::new(),
            workspace: None,
            update_manifest_url: None,
            plugin_trusted_keys: BTreeMap::new(),
        }
    }
}

impl SettingsFile {
    /// Snapshot the persistable settings without an update manifest URL. API
    /// keys are deliberately omitted.
    pub fn from_settings(settings: &ProviderSettings, workspace: &Path) -> Self {
        Self::from_settings_with_update_url(settings, workspace, None)
    }

    /// Snapshot the persistable settings including the optional update
    /// manifest URL (stored only when non-empty after trimming). API keys are
    /// deliberately omitted.
    pub fn from_settings_with_update_url(
        settings: &ProviderSettings,
        workspace: &Path,
        update_manifest_url: Option<&str>,
    ) -> Self {
        Self::from_settings_with_plugins(settings, workspace, update_manifest_url, &BTreeMap::new())
    }

    /// Snapshot the persistable settings including the trusted plugin signing
    /// public keys (key id → hex public key). API keys are deliberately omitted
    /// and are never part of this document.
    pub fn from_settings_with_plugins(
        settings: &ProviderSettings,
        workspace: &Path,
        update_manifest_url: Option<&str>,
        plugin_trusted_keys: &BTreeMap<String, String>,
    ) -> Self {
        let mut endpoints = BTreeMap::new();
        for kind in ProviderKind::ALL {
            let config = match kind {
                ProviderKind::Mock => &settings.mock,
                ProviderKind::OpenAiCompatible => &settings.openai,
                ProviderKind::Anthropic => &settings.anthropic,
                ProviderKind::Ollama => &settings.ollama,
            };
            endpoints.insert(
                kind.provider_id().to_owned(),
                StoredEndpoint::from_config(config),
            );
        }
        Self {
            version: 1,
            provider: settings.kind.provider_id().to_owned(),
            permission_mode: permission_mode_token(settings.permission_mode).to_owned(),
            endpoints,
            workspace: Some(workspace.display().to_string()),
            update_manifest_url: update_manifest_url
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_owned),
            plugin_trusted_keys: plugin_trusted_keys.clone(),
        }
    }

    /// Apply the stored provider, permission mode and endpoints to `settings`.
    /// API keys are left untouched (they are never loaded from disk, so they
    /// stay whatever the in-memory defaults are — empty). Unknown/omitted
    /// fields are ignored so a partial or newer file still loads.
    pub fn apply_to(&self, settings: &mut ProviderSettings) {
        if let Some(kind) = ProviderKind::from_token(&self.provider) {
            settings.kind = kind;
        }
        if let Some(mode) = parse_permission_mode(&self.permission_mode) {
            settings.permission_mode = mode;
        }
        for (token, stored) in &self.endpoints {
            let Some(kind) = ProviderKind::from_token(token) else {
                continue;
            };
            let config = match kind {
                ProviderKind::Mock => &mut settings.mock,
                ProviderKind::OpenAiCompatible => &mut settings.openai,
                ProviderKind::Anthropic => &mut settings.anthropic,
                ProviderKind::Ollama => &mut settings.ollama,
            };
            if let Some(base_url) = &stored.base_url {
                config.base_url = base_url.clone();
            }
            if let Some(model) = &stored.model {
                config.model = model.clone();
            }
        }
    }

    /// Saved workspace path, if any (empty strings are ignored).
    pub fn workspace_path(&self) -> Option<PathBuf> {
        self.workspace
            .as_ref()
            .map(|workspace| workspace.trim())
            .filter(|workspace| !workspace.is_empty())
            .map(PathBuf::from)
    }

    /// Saved update manifest URL, if any (empty strings are ignored).
    pub fn update_manifest_url(&self) -> Option<&str> {
        self.update_manifest_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
    }

    /// Serialize the document as pretty JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map_err(|error| format!("could not serialize settings: {error}"))
    }
}

/// Token used in `settings.json` for a permission mode.
pub fn permission_mode_token(mode: realwor_agent_core::PermissionMode) -> &'static str {
    match mode {
        realwor_agent_core::PermissionMode::ReadOnly => "read_only",
        realwor_agent_core::PermissionMode::WorkspaceWrite => "workspace_write",
        realwor_agent_core::PermissionMode::FullAccess => "full_access",
    }
}

/// Parse a permission mode token from `settings.json`.
pub fn parse_permission_mode(token: &str) -> Option<realwor_agent_core::PermissionMode> {
    match token.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "read_only" | "readonly" => Some(realwor_agent_core::PermissionMode::ReadOnly),
        "workspace_write" | "workspacewrite" => {
            Some(realwor_agent_core::PermissionMode::WorkspaceWrite)
        }
        "full_access" | "fullaccess" => Some(realwor_agent_core::PermissionMode::FullAccess),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_agent_core::PermissionMode;

    fn scratch_dir(name: &str) -> PathBuf {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/realwor-ui-unit-tests");
        let dir = base.join(format!(
            "{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn settings_file_omits_api_keys_and_round_trips() {
        let mut settings = ProviderSettings::default();
        settings.kind = ProviderKind::Anthropic;
        settings.permission_mode = PermissionMode::ReadOnly;
        settings.anthropic.base_url = "https://anthropic.example".into();
        settings.anthropic.model = "claude-test".into();
        settings.openai.model = "gpt-test".into();
        settings.anthropic.api_key = "sk-secret-value".into();
        settings.openai.api_key = "sk-other-secret".into();

        let file = SettingsFile::from_settings(&settings, Path::new("/tmp/ws"));
        let json = file.to_json().unwrap();
        assert!(!json.contains("sk-secret-value"), "{json}");
        assert!(!json.contains("sk-other-secret"), "{json}");
        assert!(!json.contains("api_key"), "{json}");

        let decoded: SettingsFile = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, file);
        let mut restored = ProviderSettings::default();
        decoded.apply_to(&mut restored);
        assert_eq!(restored.kind, ProviderKind::Anthropic);
        assert_eq!(restored.permission_mode, PermissionMode::ReadOnly);
        assert_eq!(restored.anthropic.base_url, "https://anthropic.example");
        assert_eq!(restored.anthropic.model, "claude-test");
        assert_eq!(restored.openai.model, "gpt-test");
        assert!(restored.anthropic.api_key.is_empty());
        assert!(restored.openai.api_key.is_empty());
        assert_eq!(decoded.workspace_path(), Some(PathBuf::from("/tmp/ws")));
        assert_eq!(decoded.update_manifest_url(), None);
    }

    #[test]
    fn settings_file_ignores_unknown_tokens_and_partial_endpoints() {
        let json = r#"{
            "provider": "not-a-provider",
            "permission_mode": "bogus",
            "endpoints": { "openai": { "model": "only-model" }, "unknown": { "model": "x" } }
        }"#;
        let file: SettingsFile = serde_json::from_str(json).unwrap();
        let mut settings = ProviderSettings::default();
        let default = ProviderSettings::default();
        file.apply_to(&mut settings);
        assert_eq!(settings.kind, default.kind);
        assert_eq!(settings.permission_mode, default.permission_mode);
        assert_eq!(settings.openai.model, "only-model");
        assert_eq!(settings.openai.base_url, default.openai.base_url);
        assert_eq!(file.workspace_path(), None);
        assert_eq!(file.update_manifest_url(), None);
    }

    #[test]
    fn update_manifest_url_is_optional_and_persisted_only_when_textual() {
        let settings = ProviderSettings::default();
        let workspace = Path::new("/tmp/ws");
        let empty = SettingsFile::from_settings_with_update_url(&settings, workspace, Some("   "));
        let json = empty.to_json().unwrap();
        assert!(!json.contains("update_manifest_url"), "{json}");
        assert_eq!(empty.update_manifest_url(), None);

        let file = SettingsFile::from_settings_with_update_url(
            &settings,
            workspace,
            Some("  http://127.0.0.1:8080/manifest.json  "),
        );
        let decoded: SettingsFile =
            serde_json::from_str(&file.to_json().unwrap()).expect("round-trip");
        assert_eq!(
            decoded.update_manifest_url(),
            Some("http://127.0.0.1:8080/manifest.json")
        );
    }

    #[test]
    fn trusted_plugin_public_keys_round_trip_in_settings_without_secrets() {
        let settings = ProviderSettings::default();
        let workspace = Path::new("/tmp/ws");
        let mut keys = BTreeMap::new();
        keys.insert(
            "release-2026".to_owned(),
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned(),
        );
        let file = SettingsFile::from_settings_with_plugins(&settings, workspace, None, &keys);
        let json = file.to_json().unwrap();
        let decoded: SettingsFile = serde_json::from_str(&json).expect("round-trip");
        assert_eq!(decoded.plugin_trusted_keys, keys);
        assert!(!json.contains("api_key"), "{json}");
        // No trusted keys -> the field is omitted entirely.
        let empty = SettingsFile::from_settings(&settings, workspace);
        assert!(!empty.to_json().unwrap().contains("plugin_trusted_keys"));
    }

    #[test]
    fn storage_creates_the_data_directory_and_refuses_a_file_path() {
        let dir = scratch_dir("storage-open");
        let storage = Storage::open(&dir).expect("open storage");
        assert!(storage.store_path().is_file());
        assert_eq!(storage.store_path().file_name().unwrap(), "realwor.redb");
        drop(storage);
        let _ = std::fs::remove_dir_all(&dir);

        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/realwor-ui-unit-tests");
        let file = base.join(format!("not-a-dir-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(&file, b"x").unwrap();
        let error = Storage::open(&file).expect_err("a file is not a data directory");
        assert!(error.contains("data directory"), "error: {error}");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn default_data_dir_is_absolute_and_platform_specific() {
        let dir = default_data_dir();
        assert!(
            dir.is_absolute(),
            "default data dir should be absolute: {dir:?}"
        );
        let name = dir.file_name().and_then(|name| name.to_str()).unwrap_or("");
        if cfg!(windows) || cfg!(target_os = "macos") {
            assert_eq!(name, "Realwor");
        } else {
            assert!(
                name == "realwor" || name == ".realwor",
                "unexpected name: {name}"
            );
        }
    }
}
