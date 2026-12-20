//! Agent orchestration for the Personal Agent System.
//!
//! [`AgentEngine`] combines the local database, the Markdown knowledge base and
//! the tool registry with either the deterministic [`local`] assistant or an
//! optional OpenAI-compatible model provider.

mod local;
mod provider;

use std::cell::Cell;

use agent_core::json::Json;
use agent_core::model::{AgentDefinition, Message, Role, ToJson};
use agent_core::text::truncate_chars;
use agent_core::time::now_rfc3339;
use agent_core::{AppConfig, AppError, Result};
use database::Database;
use knowledge::KnowledgeBase;
use tools::{SubagentRequest, SubagentResult, SubagentRunner, ToolContext, ToolRegistry};

pub use tools::{ToolContext as PublicToolContext, ToolRegistry as PublicToolRegistry};

thread_local! {
    static CHAT_DEPTH: Cell<usize> = const { Cell::new(0) };
}

const MAX_SUBAGENT_DEPTH: usize = 2;

struct DepthGuard;

impl DepthGuard {
    fn enter() -> Self {
        CHAT_DEPTH.with(|depth| depth.set(depth.get().saturating_add(1)));
        DepthGuard
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        CHAT_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

struct EngineBridge<'a> {
    engine: &'a AgentEngine,
}

impl SubagentRunner for EngineBridge<'_> {
    fn run(&self, request: &SubagentRequest) -> Result<SubagentResult> {
        if CHAT_DEPTH.with(|depth| depth.get()) >= MAX_SUBAGENT_DEPTH {
            return Err(AppError::tool(
                "subagent nesting depth limit reached; finish the subtask here or delegate a narrower task",
            ));
        }
        let mut chat = ChatRequest::new(request.prompt.clone());
        chat.agent_id = request.agent_id.clone();
        let response = self.engine.chat(&chat)?;
        Ok(SubagentResult {
            content: response.reply.content,
            conversation_id: Some(response.conversation.id),
            agent_id: Some(response.agent_id),
        })
    }
}

/// Request accepted by [`AgentEngine::chat`].
#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub message: String,
    pub conversation_id: Option<String>,
    pub agent_id: Option<String>,
}

impl ChatRequest {
    pub fn new(message: impl Into<String>) -> Self {
        ChatRequest {
            message: message.into(),
            conversation_id: None,
            agent_id: None,
        }
    }

    pub fn with_conversation(mut self, id: impl Into<String>) -> Self {
        self.conversation_id = Some(id.into());
        self
    }

    pub fn with_agent(mut self, id: impl Into<String>) -> Self {
        self.agent_id = Some(id.into());
        self
    }
}

/// Result of one chat turn.
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub conversation: agent_core::model::Conversation,
    pub reply: Message,
    pub agent_id: String,
    pub provider: String,
    pub model: Option<String>,
    pub tool_trace: Vec<Json>,
}

impl ChatResponse {
    pub fn to_json(&self) -> Json {
        Json::object_from([
            ("conversation_id", Json::from(&self.conversation.id)),
            ("message", self.reply.to_json()),
            ("agent_id", Json::from(&self.agent_id)),
            ("provider", Json::from(&self.provider)),
            ("model", Json::from(&self.model)),
            ("tool_trace", Json::Array(self.tool_trace.clone())),
        ])
    }
}

/// Main agent engine. It owns the database and knowledge base handles; clones
/// of the engine are not needed because all mutation is interior-mutable and
/// thread-safe, so an engine can be shared behind an `Arc`.
pub struct AgentEngine {
    pub(crate) config: AppConfig,
    pub(crate) db: Database,
    pub(crate) knowledge: KnowledgeBase,
    pub(crate) registry: ToolRegistry,
}

impl AgentEngine {
    /// Open the data directory, database and knowledge base, and install the
    /// starter knowledge notes if they are missing.
    pub fn open(config: AppConfig) -> Result<Self> {
        let db = Database::open(&config.home)?;
        let knowledge = KnowledgeBase::open(db.knowledge_root())
            .map_err(|error| AppError::storage(format!("cannot open knowledge base: {error}")))?;
        knowledge::install_defaults(&knowledge, false).map_err(|error| {
            AppError::storage(format!("cannot install default knowledge notes: {error}"))
        })?;
        let engine = AgentEngine {
            config,
            db,
            knowledge,
            registry: ToolRegistry::new(),
        };
        engine.migrate_builtin_tools()?;
        Ok(engine)
    }

    /// Make the new tool pack available to existing built-in agents once. The
    /// migration is recorded in the database so later user edits are respected.
    fn migrate_builtin_tools(&self) -> Result<()> {
        let key = "migration.extended_tools_v2";
        if self.db.setting(key)?.and_then(|value| value.as_bool()) == Some(true) {
            return Ok(());
        }
        for default in agent_core::model::default_agents() {
            let Ok(mut existing) = self.db.get_agent(&default.id) else {
                continue;
            };
            let mut changed = false;
            for tool in default.tools {
                if !existing.tools.contains(&tool) {
                    existing.tools.push(tool);
                    changed = true;
                }
            }
            if changed {
                self.db.save_agent(existing)?;
            }
        }
        self.db.set_setting(key, Json::from(true))?;
        Ok(())
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn knowledge(&self) -> &KnowledgeBase {
        &self.knowledge
    }

    pub fn registry(&self) -> &ToolRegistry {
        &self.registry
    }

    /// Execute a tool with the current workspace and data directories and an
    /// optional agent-level allow list.
    pub fn execute_tool(
        &self,
        name: &str,
        input: &Json,
        allowed_tools: Option<&[String]>,
        agent_id: Option<&str>,
    ) -> tools::ToolResult {
        let bridge = EngineBridge { engine: self };
        let context = ToolContext {
            db: &self.db,
            knowledge: Some(&self.knowledge),
            workspace_root: &self.config.workspace,
            data_dir: &self.config.home,
            allowed_tools,
            depth: 0,
            subagent: Some(&bridge),
            agent_id,
        };
        self.registry.call(&context, name, input)
    }

    /// Convenience helper for one-shot chat in the default conversation flow.
    pub fn ask(&self, message: impl Into<String>) -> Result<ChatResponse> {
        self.chat(&ChatRequest::new(message))
    }

    /// Run one chat turn, persist the user and assistant messages, and return
    /// the assistant reply together with a sanitised tool trace.
    pub fn chat(&self, request: &ChatRequest) -> Result<ChatResponse> {
        let _depth = DepthGuard::enter();
        let message = request.message.trim();
        if message.is_empty() {
            return Err(AppError::invalid("message must not be empty"));
        }
        if message.chars().count() > 20_000 {
            return Err(AppError::invalid(
                "message is too long (maximum 20,000 characters)",
            ));
        }

        if let Some(id) = request.agent_id.as_deref() {
            let agent = self.db.get_agent(id)?;
            if !agent.enabled {
                return Err(AppError::invalid(format!("agent '{id}' is disabled")));
            }
        }

        let mut conversation = match request.conversation_id.as_deref() {
            Some(id) => self.db.get_conversation(id)?,
            None => self
                .db
                .create_conversation("New chat", request.agent_id.clone())?,
        };

        let agent_id = request
            .agent_id
            .clone()
            .or_else(|| conversation.agent_id.clone())
            .unwrap_or_else(|| "personal-assistant".to_string());
        let agent = match self.db.get_agent(&agent_id) {
            Ok(agent) => agent,
            Err(_) if request.agent_id.is_none() => self.db.get_agent("personal-assistant")?,
            Err(error) => return Err(error),
        };
        if !agent.enabled {
            return Err(AppError::invalid(format!(
                "agent '{}' is disabled",
                agent.id
            )));
        }
        if conversation.agent_id.as_deref() != Some(agent.id.as_str()) {
            conversation = self.db.update_conversation(
                &conversation.id,
                None,
                Some(Some(agent.id.clone())),
            )?;
        }

        conversation = self
            .db
            .add_message(&conversation.id, Message::user(message))?;

        let (content, tool_trace, provider_label, model) = match self.config.provider.as_str() {
            "local" | "offline" | "none" | "" => {
                let reply = local::handle(self, &agent, message)?;
                (reply.content, reply.tool_trace, "local".to_string(), None)
            }
            _ => self.remote_chat(&agent, &conversation, message)?,
        };

        let mut assistant_message = Message::assistant(content, agent.id.clone());
        assistant_message.metadata = Json::object_from([
            ("provider", Json::from(&provider_label)),
            ("model", Json::from(&model)),
            ("tool_calls", Json::Array(tool_trace.clone())),
        ]);
        conversation = self
            .db
            .add_message(&conversation.id, assistant_message.clone())?;

        let _ = self.db.log_event(
            "chat",
            agent_core::text::snippet(&assistant_message.content, 160),
            &agent.id,
            Json::object_from([
                ("conversation_id", Json::from(&conversation.id)),
                ("provider", Json::from(&provider_label)),
            ]),
        );

        Ok(ChatResponse {
            conversation,
            reply: assistant_message,
            agent_id: agent.id,
            provider: provider_label,
            model,
            tool_trace,
        })
    }

    // ---- Remote provider path -------------------------------------------

    fn remote_chat(
        &self,
        agent: &AgentDefinition,
        conversation: &agent_core::model::Conversation,
        user_message: &str,
    ) -> Result<(String, Vec<Json>, String, Option<String>)> {
        let remote = self.resolve_remote(agent)?;
        let provider_label = self.config.provider.clone();
        let model = remote.model.clone();
        let allowed_tools: Vec<String> = agent.tools.clone();
        let specs: Vec<tools::ToolSpec> = self
            .registry
            .specs()
            .into_iter()
            .filter(|spec| allowed_tools.iter().any(|name| name == spec.name))
            .collect();

        let system_prompt = self.system_prompt(agent, user_message);
        let mut messages = vec![Json::object_from([
            ("role", Json::from("system")),
            ("content", Json::from(&system_prompt)),
        ])];
        let start = conversation.messages.len().saturating_sub(30);
        for message in &conversation.messages[start..] {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System | Role::Tool => continue,
            };
            if message.content.trim().is_empty() {
                continue;
            }
            messages.push(Json::object_from([
                ("role", Json::from(role)),
                (
                    "content",
                    Json::from(truncate_chars(message.content.trim(), 8000)),
                ),
            ]));
        }

        let mut trace = Vec::new();
        let max_steps = self.config.max_tool_steps.max(1);
        let max_total_tool_calls = max_steps * 4;
        let mut final_text: Option<String> = None;

        for _ in 0..max_steps {
            let turn = provider::complete(&remote, &messages, &specs, !specs.is_empty())?;
            if turn.tool_calls.is_empty() {
                let text = turn.content.trim();
                if !text.is_empty() {
                    final_text = Some(text.to_string());
                    break;
                }
                final_text = Some(localized_fallback_empty_reply());
                break;
            }
            messages.push(turn.message.clone());
            for call in &turn.tool_calls {
                if trace.len() >= max_total_tool_calls {
                    let content = "Tool call limit reached for this turn.".to_string();
                    trace.push(trace_entry(
                        &call.name,
                        Json::object(),
                        false,
                        &content,
                        Some("tool call limit reached"),
                    ));
                    messages.push(Json::object_from([
                        ("role", Json::from("tool")),
                        ("tool_call_id", Json::from(&call.id)),
                        ("content", Json::from(content)),
                    ]));
                    continue;
                }
                let (content, entry) = self.run_provider_tool(agent, call, &mut trace);
                let _ = entry;
                messages.push(Json::object_from([
                    ("role", Json::from("tool")),
                    ("tool_call_id", Json::from(&call.id)),
                    ("content", Json::from(content)),
                ]));
            }
        }

        if final_text.is_none() {
            // Tool-call budget exhausted: ask for a final answer without tools.
            let turn = provider::complete(&remote, &messages, &specs, false)?;
            let text = turn.content.trim();
            final_text = Some(if text.is_empty() {
                "I reached the tool-call limit for this turn. Please refine the request."
                    .to_string()
            } else {
                text.to_string()
            });
        }

        Ok((
            final_text.unwrap_or_default(),
            trace,
            provider_label,
            Some(model),
        ))
    }

    fn run_provider_tool(
        &self,
        agent: &AgentDefinition,
        call: &provider::ProviderToolCall,
        trace: &mut Vec<Json>,
    ) -> (String, Option<Json>) {
        let parsed = if call.arguments.trim().is_empty() {
            Ok(Json::object())
        } else {
            Json::parse(&call.arguments)
        };
        let input = match parsed {
            Ok(value) if value.as_object().is_some() => value,
            Ok(_) => {
                let content = "Tool arguments must be a JSON object.".to_string();
                trace.push(trace_entry(
                    &call.name,
                    Json::object(),
                    false,
                    &content,
                    Some("invalid arguments"),
                ));
                return (content, None);
            }
            Err(error) => {
                let content = format!("Invalid JSON tool arguments: {error}");
                trace.push(trace_entry(
                    &call.name,
                    Json::object(),
                    false,
                    &content,
                    Some("invalid arguments"),
                ));
                return (content, None);
            }
        };

        let result = if agent.tools.iter().any(|tool| tool == &call.name) {
            self.execute_tool(&call.name, &input, Some(&agent.tools), Some(&agent.id))
        } else {
            tools::ToolResult::failure(
                &call.name,
                format!(
                    "tool '{}' is not enabled for agent '{}'",
                    call.name, agent.id
                ),
            )
        };
        let entry = trace_entry(
            &call.name,
            input,
            result.ok,
            &result.content,
            result.error.as_deref(),
        );
        trace.push(entry.clone());
        let content = if result.ok {
            truncate_chars(&result.content, 16_000)
        } else {
            result.error.unwrap_or_else(|| "Tool failed".to_string())
        };
        (content, Some(entry))
    }

    fn resolve_remote(&self, agent: &AgentDefinition) -> Result<provider::RemoteConfig> {
        let provider_kind = self.config.provider.as_str();
        let (default_base, default_model, needs_key) = match provider_kind {
            "deepseek" => ("https://api.deepseek.com", Some("deepseek-chat"), true),
            "openai" => ("https://api.openai.com/v1", Some("gpt-4o-mini"), true),
            "openai-compatible" | "custom" | "ollama" => ("", None, false),
            other => {
                return Err(AppError::invalid(format!(
                    "unknown provider '{other}' (use local, deepseek, openai, openai-compatible or ollama)"
                )))
            }
        };
        let base_url = self
            .config
            .base_url
            .clone()
            .or_else(|| (!default_base.is_empty()).then(|| default_base.to_string()))
            .ok_or_else(|| {
                AppError::invalid(
                    "PERSONAL_AGENT_BASE_URL is required for a custom OpenAI-compatible provider",
                )
            })?;
        let model = self
            .config
            .model
            .clone()
            .or_else(|| agent.model.clone())
            .or_else(|| default_model.map(ToOwned::to_owned))
            .ok_or_else(|| {
                AppError::invalid("PERSONAL_AGENT_MODEL is required for this provider")
            })?;
        if needs_key
            && self
                .config
                .api_key
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            let variable = if provider_kind == "deepseek" {
                "DEEPSEEK_API_KEY"
            } else {
                "OPENAI_API_KEY"
            };
            return Err(AppError::provider(format!(
                "provider '{provider_kind}' requires an API key; set PERSONAL_AGENT_API_KEY or {variable}"
            )));
        }
        Ok(provider::RemoteConfig {
            provider: provider_kind.to_string(),
            base_url,
            model,
            api_key: self.config.api_key.clone(),
            timeout_secs: self.config.request_timeout_secs,
            home: self.config.home.clone(),
        })
    }

    fn system_prompt(&self, agent: &AgentDefinition, user_message: &str) -> String {
        let mut prompt = if agent.system_prompt.trim().is_empty() {
            "You are a helpful, careful personal assistant.".to_string()
        } else {
            agent.system_prompt.trim().to_string()
        };
        prompt.push_str("\n\nRuntime context:");
        prompt.push_str(&format!("\n- Current UTC time: {}", now_rfc3339()));
        prompt.push_str(&format!(
            "\n- Workspace root for file, shell and git tools: {}",
            self.config.workspace.display()
        ));
        match self.db.profile() {
            Ok(profile) => {
                let mut parts = Vec::new();
                if !profile.name.trim().is_empty() {
                    parts.push(format!("name={}", profile.name.trim()));
                }
                if !profile.timezone.trim().is_empty() {
                    parts.push(format!("timezone={}", profile.timezone.trim()));
                }
                if let Some(date) = &profile.birth_date {
                    let birth = match &profile.birth_time {
                        Some(time) => format!("{date} {time}"),
                        None => date.clone(),
                    };
                    parts.push(format!("birth={birth}"));
                }
                if let (Some(lat), Some(lon)) = (profile.latitude, profile.longitude) {
                    parts.push(format!("birth_coordinates={lat},{lon}"));
                }
                if !parts.is_empty() {
                    prompt.push_str(&format!("\n- User profile: {}", parts.join("; ")));
                }
            }
            Err(_) => {}
        }
        if let Ok(hits) = self.db.search_memories(user_message, 5) {
            if !hits.is_empty() {
                prompt.push_str("\n- Relevant saved memories:");
                for hit in &hits {
                    prompt.push_str(&format!(
                        "\n  - [{}] ({}) {}",
                        hit.memory.id,
                        hit.memory.kind,
                        truncate_chars(&hit.memory.content, 500)
                    ));
                }
                let ids: Vec<String> = hits.iter().map(|hit| hit.memory.id.clone()).collect();
                let _ = self.db.touch_memories(&ids);
            }
        }
        prompt.push_str(
            "\n\nRespond in the user's language. Use the provided tools for math, astrology charts, \
knowledge search, long-term memory and tasks instead of inventing results. Cite knowledge note ids \
when you rely on them. Be concise, distinguish computed facts from rule-based interpretation, and do \
not present astrology as medical, financial or legal advice.",
        );
        prompt
    }
}

fn trace_entry(name: &str, input: Json, ok: bool, output: &str, error: Option<&str>) -> Json {
    Json::object_from([
        ("name", Json::from(name)),
        ("input", input),
        ("ok", Json::from(ok)),
        ("output", Json::from(truncate_chars(output, 4000))),
        ("error", Json::from(error)),
    ])
}

fn localized_fallback_empty_reply() -> String {
    "The model returned an empty response. Please try again.".to_string()
}

/// Expose tool specs without forcing callers to depend on the tools crate.
pub fn public_tool_specs(engine: &AgentEngine) -> Vec<Json> {
    engine
        .registry
        .specs()
        .iter()
        .map(|spec| spec.to_json())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestHome {
        path: PathBuf,
    }

    impl TestHome {
        fn new(label: &str) -> Self {
            let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
            fs::create_dir_all(&base).unwrap();
            let count = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "agent-{label}-{}-{}-{}",
                std::process::id(),
                agent_core::time::now_unix_millis(),
                count
            ));
            fs::create_dir_all(&path).unwrap();
            TestHome { path }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn engine(label: &str) -> (AgentEngine, TestHome) {
        let home = TestHome::new(label);
        let engine = AgentEngine::open(
            AppConfig::default()
                .with_home(home.path.clone())
                .with_provider("local"),
        )
        .unwrap();
        (engine, home)
    }

    #[test]
    fn local_mode_calculates_and_persists_conversation() {
        let (engine, _home) = engine("calc");
        let response = engine.ask("solve x^2 - 5x + 6 = 0").unwrap();
        assert_eq!(response.provider, "local");
        assert!(response.reply.content.contains("2"));
        assert!(response.reply.content.contains("3"));
        assert!(!response.tool_trace.is_empty());
        assert_eq!(response.tool_trace[0].get_str("name"), Some("calculator"));
        assert_eq!(response.conversation.messages.len(), 2);
        assert!(response.to_json().get_str("conversation_id").is_some());

        let conversation_id = response.conversation.id.clone();
        let follow_up = engine
            .chat(&ChatRequest::new("1/3 + 1/4").with_conversation(conversation_id.clone()))
            .unwrap();
        assert!(follow_up.reply.content.contains("7/12"));
        assert_eq!(follow_up.conversation.messages.len(), 4);
        let reloaded = engine.db().get_conversation(&conversation_id).unwrap();
        assert_eq!(reloaded.messages.len(), 4);
    }

    #[test]
    fn memory_and_tasks_roundtrip_through_natural_language() {
        let (engine, _home) = engine("memory");
        let remembered = engine
            .ask("remember that I prefer concise answers in Thai")
            .unwrap();
        assert!(remembered.reply.content.contains("concise answers"));
        assert_eq!(
            remembered.tool_trace[0].get_str("name"),
            Some("memory_save")
        );
        let recalled = engine
            .ask("what do you remember about concise answers")
            .unwrap();
        assert!(recalled.reply.content.contains("concise answers in Thai"));

        let added = engine.ask("todo: buy milk").unwrap();
        assert!(added.reply.content.contains("buy milk"));
        let listed = engine.ask("my tasks").unwrap();
        assert!(listed.reply.content.contains("buy milk"));
        let tasks = engine.db().list_tasks(None).unwrap();
        assert_eq!(tasks.len(), 1);
        let done = engine
            .ask(&format!("complete task {}", tasks[0].id))
            .unwrap();
        assert!(done.reply.content.contains("[done]"));
    }

    #[test]
    fn astrology_and_knowledge_tools_work() {
        let (engine, _home) = engine("astro");
        let bazi = engine.ask("bazi 1992-08-08 16:49").unwrap();
        assert!(bazi.reply.content.contains("BaZi"));
        assert_eq!(bazi.tool_trace[0].get_str("name"), Some("astrology"));

        // Save the profile birth data so full Western/Vedic readings can run.
        let mut profile = engine.db().profile().unwrap();
        profile.birth_date = Some("1992-08-08".into());
        profile.birth_time = Some("16:49".into());
        profile.latitude = Some(6.5411);
        profile.longitude = Some(101.2804);
        engine.db().update_profile(profile).unwrap();
        let western = engine.ask("western astrology 1992-08-08 16:49").unwrap();
        assert!(western.reply.content.contains("Ascendant"));
        assert!(western.reply.content.contains("Western"));

        let knowledge = engine.ask("knowledge: research").unwrap();
        assert!(knowledge.reply.content.contains("prompts/"));
        assert_eq!(
            knowledge.tool_trace[0].get_str("name"),
            Some("knowledge_search")
        );
    }

    #[test]
    fn explicit_tools_profile_and_agent_permissions() {
        let (engine, _home) = engine("tools");
        let response = engine.ask("/tool calculator {\"query\":\"2+2\"}").unwrap();
        assert!(response.reply.content.contains("4"));
        let name = engine.ask("my name is Alice").unwrap();
        assert!(name.reply.content.contains("Alice"));
        assert_eq!(engine.db().profile().unwrap().name, "Alice");

        let planner = engine
            .chat(&ChatRequest::new("2+2").with_agent("planner"))
            .unwrap();
        assert!(planner.tool_trace.is_empty());
        assert!(!planner.reply.content.contains("= 4"));
    }

    #[test]
    fn rejects_empty_and_oversized_messages() {
        let (engine, _home) = engine("validation");
        assert!(engine.ask("   ").is_err());
        let huge = "x".repeat(20_001);
        assert!(engine.ask(huge).is_err());
    }

    #[test]
    fn subagent_tool_delegates_through_the_engine() {
        let (engine, _home) = engine("subagent");
        let response = engine
            .ask("/tool subagent {\"prompt\":\"2+2\",\"agent_id\":\"personal-assistant\"}")
            .unwrap();
        assert!(response.reply.content.contains("Subagent"));
        assert!(response.reply.content.contains("4"));
        assert_eq!(response.tool_trace[0].get_str("name"), Some("subagent"));
    }

    #[test]
    fn extended_tools_migrate_into_builtin_agents_once() {
        let (engine, home) = engine("migration");
        let assistant = engine.db().get_agent("personal-assistant").unwrap();
        assert!(assistant.tools.iter().any(|tool| tool == "shell"));
        assert!(assistant.tools.iter().any(|tool| tool == "browser"));

        let mut reduced = assistant.clone();
        reduced.tools = vec!["calculator".into()];
        engine.db().save_agent(reduced).unwrap();
        engine
            .db()
            .remove_setting("migration.extended_tools_v2")
            .unwrap();
        drop(engine);

        let reopened = AgentEngine::open(
            AppConfig::default()
                .with_home(home.path.clone())
                .with_provider("local"),
        )
        .unwrap();
        let migrated = reopened.db().get_agent("personal-assistant").unwrap();
        for tool in ["calculator", "shell", "read", "webfetch", "browser"] {
            assert!(
                migrated.tools.iter().any(|value| value == tool),
                "missing migrated tool {tool}"
            );
        }
    }
}
