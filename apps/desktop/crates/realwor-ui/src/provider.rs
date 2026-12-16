//! Provider, model and permission settings edited by the Settings tab.
//!
//! The selected provider kind, every endpoint's base URL/model, the permission
//! mode and the workspace are persisted to `<data-dir>/settings.json` by
//! [`crate::storage`]. **API keys are memory-only**: they are never written to
//! disk (see [`crate::storage::SettingsFile`], which has no key field) and are
//! never logged or rendered outside the password-masked field. A restart
//! therefore starts with empty keys even when the rest of the settings return.

use realwor_agent_core::PermissionMode;

/// Provider backend selected for the next run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// Offline scripted provider ([`realwor_providers::MockProvider`]).
    Mock,
    /// OpenAI-compatible Chat Completions adapter.
    OpenAiCompatible,
    /// Anthropic Messages adapter.
    Anthropic,
    /// Ollama native `/api/chat` adapter.
    Ollama,
}

impl ProviderKind {
    /// Every selectable provider, in display order.
    pub const ALL: [ProviderKind; 4] = [
        ProviderKind::Mock,
        ProviderKind::OpenAiCompatible,
        ProviderKind::Anthropic,
        ProviderKind::Ollama,
    ];

    /// Human-readable name for the Settings tab.
    pub fn label(self) -> &'static str {
        match self {
            Self::Mock => "Mock (offline, scripted)",
            Self::OpenAiCompatible => "OpenAI-compatible",
            Self::Anthropic => "Anthropic Messages",
            Self::Ollama => "Ollama (local)",
        }
    }

    /// Short name used in status chips and the top bar.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::OpenAiCompatible => "openai",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
        }
    }

    /// Provider id reported by the adapter.
    pub fn provider_id(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::OpenAiCompatible => "openai",
            Self::Anthropic => "anthropic",
            Self::Ollama => "ollama",
        }
    }

    /// Whether this provider needs no network.
    pub fn is_mock(self) -> bool {
        matches!(self, Self::Mock)
    }

    /// Parse the provider token used in `settings.json` (accepts the tokens
    /// reported by [`ProviderKind::provider_id`] and a few friendly aliases).
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "mock" => Some(Self::Mock),
            "openai" | "openai-compatible" | "openai_compatible" => Some(Self::OpenAiCompatible),
            "anthropic" => Some(Self::Anthropic),
            "ollama" => Some(Self::Ollama),
            _ => None,
        }
    }
}

/// Endpoint configuration for one provider kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointConfig {
    /// Base URL (unused by the mock provider).
    pub base_url: String,
    /// Model id sent in every request.
    pub model: String,
    /// API key. Kept in memory only; empty for providers that do not need one.
    pub api_key: String,
}

impl EndpointConfig {
    fn new(base_url: &str, model: &str) -> Self {
        Self {
            base_url: base_url.to_owned(),
            model: model.to_owned(),
            api_key: String::new(),
        }
    }
}

/// All settings editable in the Settings tab.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderSettings {
    /// Provider used for the next run.
    pub kind: ProviderKind,
    /// Permission policy mode for runs started from now on. Changing this
    /// while a run is in flight does not affect that run's already-built
    /// policy.
    pub permission_mode: PermissionMode,
    /// Endpoint settings for the mock provider.
    pub mock: EndpointConfig,
    /// Endpoint settings for the OpenAI-compatible adapter.
    pub openai: EndpointConfig,
    /// Endpoint settings for the Anthropic adapter.
    pub anthropic: EndpointConfig,
    /// Endpoint settings for the Ollama adapter.
    pub ollama: EndpointConfig,
}

impl Default for ProviderSettings {
    fn default() -> Self {
        Self {
            kind: ProviderKind::Mock,
            permission_mode: PermissionMode::WorkspaceWrite,
            mock: EndpointConfig::new("", "mock-model"),
            openai: EndpointConfig::new("https://api.openai.com/v1", "gpt-4o-mini"),
            anthropic: EndpointConfig::new("https://api.anthropic.com", "claude-sonnet-4-5"),
            ollama: EndpointConfig::new("http://localhost:11434", "llama3.2"),
        }
    }
}

impl ProviderSettings {
    /// Settings for the currently selected provider.
    pub fn active(&self) -> &EndpointConfig {
        match self.kind {
            ProviderKind::Mock => &self.mock,
            ProviderKind::OpenAiCompatible => &self.openai,
            ProviderKind::Anthropic => &self.anthropic,
            ProviderKind::Ollama => &self.ollama,
        }
    }

    /// Mutable settings for the currently selected provider.
    pub fn active_mut(&mut self) -> &mut EndpointConfig {
        match self.kind {
            ProviderKind::Mock => &mut self.mock,
            ProviderKind::OpenAiCompatible => &mut self.openai,
            ProviderKind::Anthropic => &mut self.anthropic,
            ProviderKind::Ollama => &mut self.ollama,
        }
    }

    /// Model id used by the next run.
    pub fn model(&self) -> &str {
        &self.active().model
    }

    /// Validate the settings that a run needs before a worker is spawned.
    pub fn validate(&self) -> Result<(), String> {
        let endpoint = self.active();
        if endpoint.model.trim().is_empty() {
            return Err("Model must not be empty.".to_owned());
        }
        if self.kind.is_mock() {
            return Ok(());
        }
        let base = endpoint.base_url.trim();
        if base.is_empty() {
            return Err(format!("Base URL is required for {}.", self.kind.label()));
        }
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(format!(
                "Base URL must start with http:// or https:// (got `{base}`)."
            ));
        }
        if matches!(
            self.kind,
            ProviderKind::OpenAiCompatible | ProviderKind::Anthropic
        ) && endpoint.api_key.trim().is_empty()
        {
            return Err(format!(
                "An API key is required for {} (kept in memory only, never written to disk).",
                self.kind.label()
            ));
        }
        Ok(())
    }

    /// Reset one provider kind's endpoint to its built-in defaults, keeping
    /// other providers' settings and the permission mode.
    pub fn reset_kind(&mut self, kind: ProviderKind) {
        let defaults = Self::default();
        match kind {
            ProviderKind::Mock => self.mock = defaults.mock,
            ProviderKind::OpenAiCompatible => self.openai = defaults.openai,
            ProviderKind::Anthropic => self.anthropic = defaults.anthropic,
            ProviderKind::Ollama => self.ollama = defaults.ollama,
        }
    }

    /// Reset every endpoint to built-in defaults and select the mock provider.
    pub fn reset_all(&mut self) {
        let permission_mode = self.permission_mode;
        *self = Self::default();
        self.permission_mode = permission_mode;
    }

    /// Compact one-line description for the sidebar / status bar.
    pub fn status_line(&self) -> String {
        format!("{} · {}", self.kind.short_label(), self.model().trim())
    }
}

/// Display name of a permission mode.
pub fn permission_mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "Read only",
        PermissionMode::WorkspaceWrite => "Workspace write",
        PermissionMode::FullAccess => "Full access",
    }
}

/// Short (token-like) description of a permission mode.
pub fn permission_mode_short(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "read-only",
        PermissionMode::WorkspaceWrite => "workspace-write",
        PermissionMode::FullAccess => "full-access",
    }
}

/// One-sentence explanation of what a permission mode allows.
pub fn permission_mode_description(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => {
            "Reads inside the workspace are allowed. Writes and command execution are denied. Reads outside the workspace ask for approval."
        }
        PermissionMode::WorkspaceWrite => {
            "Reads and writes inside the workspace are allowed. Writes outside the workspace are denied. Every shell command asks for approval."
        }
        PermissionMode::FullAccess => {
            "Reads, writes and command execution are allowed without prompts (deny rules are not configured from the UI yet)."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_agent_core::PermissionMode;

    #[test]
    fn default_settings_select_offline_mock_provider() {
        let settings = ProviderSettings::default();
        assert_eq!(settings.kind, ProviderKind::Mock);
        assert_eq!(settings.model(), "mock-model");
        assert_eq!(settings.permission_mode, PermissionMode::WorkspaceWrite);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn validate_rejects_missing_base_url_and_api_key() {
        let mut settings = ProviderSettings::default();
        settings.kind = ProviderKind::OpenAiCompatible;
        settings.openai.api_key.clear();
        let error = settings.validate().unwrap_err();
        assert!(error.contains("API key"));
        settings.openai.api_key = "sk-test".into();
        settings.openai.base_url = "ftp://example.test".into();
        assert!(settings.validate().unwrap_err().contains("http"));
        settings.openai.base_url = "https://example.test/v1".into();
        assert!(settings.validate().is_ok());
        settings.openai.model = "  ".into();
        assert!(settings.validate().unwrap_err().contains("Model"));
    }

    #[test]
    fn ollama_needs_no_api_key_and_keeps_per_kind_endpoints() {
        let mut settings = ProviderSettings::default();
        settings.kind = ProviderKind::Ollama;
        settings.active_mut().model = "qwen2.5-coder".into();
        assert!(settings.validate().is_ok());
        settings.kind = ProviderKind::OpenAiCompatible;
        assert_eq!(settings.model(), "gpt-4o-mini");
        assert_eq!(settings.openai.base_url, "https://api.openai.com/v1");
        settings.kind = ProviderKind::Ollama;
        assert_eq!(settings.model(), "qwen2.5-coder");
        settings.reset_kind(ProviderKind::Ollama);
        assert_eq!(settings.model(), "llama3.2");
    }

    #[test]
    fn reset_all_keeps_the_selected_permission_mode() {
        let mut settings = ProviderSettings::default();
        settings.kind = ProviderKind::Anthropic;
        settings.permission_mode = PermissionMode::ReadOnly;
        settings.active_mut().model = "custom".into();
        settings.reset_all();
        assert_eq!(settings.kind, ProviderKind::Mock);
        assert_eq!(settings.permission_mode, PermissionMode::ReadOnly);
        assert_eq!(settings.anthropic.model, "claude-sonnet-4-5");
    }
}
