//! Shared provider configuration and small endpoint/header helpers.

use std::fmt;

use realwor_agent_core::ProviderError;

/// Connection settings shared by the provider adapters.
///
/// A config carries everything needed to reach an endpoint except the request
/// itself: the base URL, the model the provider advertises, an optional API
/// key, an optional provider id override and extra headers.
///
/// The base URL conventions are:
///
/// * OpenAI-compatible (`OpenAiProvider`): include the version prefix, for
///   example `https://api.openai.com/v1`. A full endpoint ending in
///   `/chat/completions` is also accepted.
/// * Anthropic (`AnthropicProvider`): `https://api.anthropic.com` (or a base
///   already ending in `/v1`; a full `/v1/messages` endpoint is accepted).
/// * Ollama (`OllamaProvider`): `http://localhost:11434` (a base ending in
///   `/api` or a full `/api/chat` endpoint is accepted).
///
/// The API key never appears in `Debug` output.
#[derive(Clone)]
pub struct ProviderConfig {
    base_url: String,
    model: String,
    api_key: Option<String>,
    provider_id: Option<String>,
    headers: Vec<(String, String)>,
}

impl ProviderConfig {
    /// Create a config for `base_url` advertising `model`.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: model.into(),
            api_key: None,
            provider_id: None,
            headers: Vec::new(),
        }
    }

    /// The configured base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The model id this provider advertises from [`realwor_agent_core::Provider::models`].
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The configured API key, or `None` when unset or empty.
    ///
    /// The key is trimmed; a key that is entirely whitespace counts as unset.
    pub fn api_key(&self) -> Option<&str> {
        self.api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
    }

    /// The provider id override passed to [`ProviderConfig::with_provider_id`].
    pub fn provider_id(&self) -> Option<&str> {
        self.provider_id.as_deref()
    }

    /// Extra headers applied to every request made with this config.
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// Set the API key used for authentication.
    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Override the provider id reported by [`realwor_agent_core::Provider::id`].
    ///
    /// This is useful when several OpenAI-compatible endpoints are configured
    /// at once (for example `openrouter` and `local`).
    pub fn with_provider_id(mut self, provider_id: impl Into<String>) -> Self {
        self.provider_id = Some(provider_id.into());
        self
    }

    /// Add an extra request header. Extra headers override adapter defaults
    /// with the same case-insensitive name.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Resolve the request URL for an adapter endpoint `path`, validating that
    /// the base URL has an HTTP(S) scheme.
    pub(crate) fn endpoint(&self, path: &str) -> Result<String, ProviderError> {
        let base = self.base_url.trim().trim_end_matches('/');
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(ProviderError::InvalidRequest(format!(
                "provider base URL must start with http:// or https://: {:?}",
                self.base_url
            )));
        }
        Ok(join_endpoint(base, path))
    }
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderConfig")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field(
                "api_key",
                &self
                    .api_key
                    .as_ref()
                    .map(|_| "<redacted>")
                    .unwrap_or("<unset>"),
            )
            .field("provider_id", &self.provider_id)
            .field("headers", &self.headers)
            .finish()
    }
}

/// Join a base URL with an endpoint path without doubling a version segment
/// that the base already ends with (`.../v1` + `/v1/messages`, `.../api` +
/// `/api/chat`).
pub(crate) fn join_endpoint(base: &str, path: &str) -> String {
    if base.ends_with(path) {
        return base.to_owned();
    }
    for prefix in ["/v1/", "/api/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let stem = &prefix[..prefix.len() - 1];
            if base.ends_with(stem) {
                return format!("{base}/{rest}");
            }
        }
    }
    format!("{base}{path}")
}

/// Merge extra headers into a default header list. An extra header whose name
/// matches (case-insensitively) a default replaces that default; all other
/// extras are appended.
pub(crate) fn apply_extra_headers(
    defaults: &mut Vec<(String, String)>,
    extra: &[(String, String)],
) {
    for (name, value) in extra {
        defaults.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        defaults.push((name.clone(), value.clone()));
    }
}
