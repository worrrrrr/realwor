use std::path::PathBuf;

/// Runtime configuration assembled from environment variables.
#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Directory that stores the local JSON database, knowledge notes and logs.
    pub home: PathBuf,
    /// Default directory for file, shell and git tools. Defaults to the current
    /// working directory (or `PERSONAL_AGENT_WORKSPACE`).
    pub workspace: PathBuf,
    pub host: String,
    pub port: u16,
    /// `local` (deterministic offline engine) or `openai` (OpenAI-compatible
    /// chat completions endpoint).
    pub provider: String,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub max_tool_steps: usize,
    pub request_timeout_secs: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        let env_home = std::env::var("PERSONAL_AGENT_HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let home = env_home.unwrap_or_else(|| {
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            cwd.join(".personal-agent")
        });
        let workspace = std::env::var("PERSONAL_AGENT_WORKSPACE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let provider = std::env::var("PERSONAL_AGENT_PROVIDER")
            .unwrap_or_else(|_| "local".to_string())
            .trim()
            .to_ascii_lowercase();
        let host = std::env::var("PERSONAL_AGENT_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let port = std::env::var("PERSONAL_AGENT_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(8787);
        let model = std::env::var("PERSONAL_AGENT_MODEL")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let base_url = std::env::var("PERSONAL_AGENT_BASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let api_key = std::env::var("PERSONAL_AGENT_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("OPENAI_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                std::env::var("DEEPSEEK_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
        let max_tool_steps = std::env::var("PERSONAL_AGENT_MAX_STEPS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(6);
        let request_timeout_secs = std::env::var("PERSONAL_AGENT_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        AppConfig {
            home,
            workspace,
            host,
            port,
            provider,
            model,
            base_url,
            api_key,
            max_tool_steps,
            request_timeout_secs,
        }
    }
}

impl AppConfig {
    pub fn with_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.home = home.into();
        self
    }

    pub fn with_workspace(mut self, workspace: impl Into<PathBuf>) -> Self {
        self.workspace = workspace.into();
        self
    }

    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = provider.into().to_ascii_lowercase();
        self
    }

    pub fn with_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// `true` when a remote model provider is selected.
    pub fn uses_remote_provider(&self) -> bool {
        !matches!(self.provider.as_str(), "local" | "offline" | "none")
    }
}
