//! Local-first JSON persistence for the Personal Agent System.
//!
//! The whole database is a single human-readable JSON document written
//! atomically. It is intentionally simple and dependency-free: conversations,
//! memories, tasks, agents, profile and activity events live in one file under
//! the configured home directory, with a rolling backup next to it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use agent_core::json::Json;
use agent_core::model::{
    default_agents, AgentDefinition, Conversation, Event, Memory, MemoryKind, Message, Profile,
    Task, TaskStatus, ToJson,
};
use agent_core::text::tokenize;
use agent_core::time::{new_id, now_rfc3339, now_unix_millis};
use agent_core::{AppError, Result};

static WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);
const STATE_VERSION: u32 = 1;
const MAX_EVENTS: usize = 1000;

#[derive(Debug, Clone)]
struct DatabaseState {
    version: u32,
    profile: Profile,
    agents: Vec<AgentDefinition>,
    conversations: Vec<Conversation>,
    memories: Vec<Memory>,
    tasks: Vec<Task>,
    events: Vec<Event>,
    settings: BTreeMap<String, Json>,
    updated_at: String,
}

impl Default for DatabaseState {
    fn default() -> Self {
        DatabaseState {
            version: STATE_VERSION,
            profile: Profile::default(),
            agents: default_agents(),
            conversations: Vec::new(),
            memories: Vec::new(),
            tasks: Vec::new(),
            events: Vec::new(),
            settings: BTreeMap::new(),
            updated_at: now_rfc3339(),
        }
    }
}

impl DatabaseState {
    fn to_json(&self) -> Json {
        let settings = self
            .settings
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<BTreeMap<_, _>>();
        Json::object_from([
            ("version", Json::from(self.version as u64)),
            ("profile", self.profile.to_json()),
            ("agents", self.agents.to_json()),
            ("conversations", self.conversations.to_json()),
            ("memories", self.memories.to_json()),
            ("tasks", self.tasks.to_json()),
            ("events", self.events.to_json()),
            ("settings", Json::Object(settings)),
            ("updated_at", Json::from(&self.updated_at)),
        ])
    }

    fn from_json(value: &Json) -> Result<Self> {
        if value.as_object().is_none() {
            return Err(AppError::storage("database root must be a JSON object"));
        }
        let agents = value
            .get_array("agents")
            .map(|items| {
                items
                    .iter()
                    .map(AgentDefinition::from_json)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_else(default_agents);
        let conversations = value
            .get_array("conversations")
            .map(|items| {
                items
                    .iter()
                    .map(Conversation::from_json)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let memories = value
            .get_array("memories")
            .map(|items| {
                items
                    .iter()
                    .map(Memory::from_json)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let tasks = value
            .get_array("tasks")
            .map(|items| {
                items
                    .iter()
                    .map(Task::from_json)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let events = value
            .get_array("events")
            .map(|items| {
                items
                    .iter()
                    .map(Event::from_json)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let settings = value
            .get_object("settings")
            .map(|map| {
                map.iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let profile = value
            .get("profile")
            .map(Profile::from_json)
            .transpose()?
            .unwrap_or_default();
        Ok(DatabaseState {
            version: value
                .get_i64("version")
                .unwrap_or(STATE_VERSION as i64)
                .max(1) as u32,
            profile,
            agents: if agents.is_empty() {
                default_agents()
            } else {
                agents
            },
            conversations,
            memories,
            tasks,
            events,
            settings,
            updated_at: value
                .get_str("updated_at")
                .map(ToOwned::to_owned)
                .unwrap_or_else(now_rfc3339),
        })
    }
}

/// A search result for a memory.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryHit {
    pub memory: Memory,
    pub score: f64,
}

/// Statistics about the local database.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseStats {
    pub conversations: usize,
    pub messages: usize,
    pub memories: usize,
    pub open_tasks: usize,
    pub done_tasks: usize,
    pub agents: usize,
    pub events: usize,
}

impl DatabaseStats {
    pub fn to_json(&self) -> Json {
        Json::object_from([
            ("conversations", Json::from(self.conversations)),
            ("messages", Json::from(self.messages)),
            ("memories", Json::from(self.memories)),
            ("open_tasks", Json::from(self.open_tasks)),
            ("done_tasks", Json::from(self.done_tasks)),
            ("agents", Json::from(self.agents)),
            ("events", Json::from(self.events)),
        ])
    }
}

/// Local JSON database.
#[derive(Debug)]
pub struct Database {
    home: PathBuf,
    state_path: PathBuf,
    state: RwLock<DatabaseState>,
}

impl Database {
    /// Open (or create) the database under `home`.
    pub fn open(home: impl AsRef<Path>) -> Result<Self> {
        let home = home.as_ref().to_path_buf();
        fs::create_dir_all(&home)
            .map_err(|e| AppError::storage(format!("cannot create {}: {e}", home.display())))?;
        let state_path = home.join("state.json");
        let state = if state_path.is_file() {
            load_state(&state_path)?
        } else {
            DatabaseState::default()
        };
        let database = Database {
            home,
            state_path,
            state: RwLock::new(state),
        };
        if !database.state_path.exists() {
            let guard = database
                .state
                .read()
                .map_err(|_| AppError::internal("database lock poisoned"))?;
            database.persist(&guard)?;
        }
        Ok(database)
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn state_path(&self) -> &Path {
        &self.state_path
    }

    /// Directory used for the Markdown knowledge base.
    pub fn knowledge_root(&self) -> PathBuf {
        self.home.join("brain")
    }

    fn read_state(&self) -> Result<std::sync::RwLockReadGuard<'_, DatabaseState>> {
        self.state
            .read()
            .map_err(|_| AppError::internal("database lock poisoned"))
    }

    /// Apply a mutation to a copy of the state, persist it, then publish it.
    /// A failed disk write therefore leaves the in-memory state unchanged.
    fn mutate<T>(&self, change: impl FnOnce(&mut DatabaseState) -> Result<T>) -> Result<T> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| AppError::internal("database lock poisoned"))?;
        let mut next = guard.clone();
        let result = change(&mut next)?;
        next.updated_at = now_rfc3339();
        self.persist(&next)?;
        *guard = next;
        Ok(result)
    }

    fn persist(&self, state: &DatabaseState) -> Result<()> {
        let path = &self.state_path;
        let dir = path
            .parent()
            .ok_or_else(|| AppError::storage("database path has no parent directory"))?;
        fs::create_dir_all(dir)
            .map_err(|e| AppError::storage(format!("cannot create {}: {e}", dir.display())))?;
        let text = state.to_json().pretty();
        let counter = WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".state-{}-{}-{}.tmp",
            std::process::id(),
            now_unix_millis(),
            counter
        ));
        fs::write(&tmp, text.as_bytes())
            .map_err(|e| AppError::storage(format!("cannot write {}: {e}", tmp.display())))?;
        if path.exists() {
            let backup = dir.join("state.json.bak");
            let _ = fs::copy(path, backup);
        }
        if let Err(error) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(AppError::storage(format!(
                "cannot replace {}: {error}",
                path.display()
            )));
        }
        Ok(())
    }

    // ---- Profile --------------------------------------------------------

    pub fn profile(&self) -> Result<Profile> {
        Ok(self.read_state()?.profile.clone())
    }

    pub fn update_profile(&self, profile: Profile) -> Result<Profile> {
        if profile.name.chars().count() > 200 {
            return Err(AppError::invalid("profile name is too long"));
        }
        self.mutate(|state| {
            let mut profile = profile;
            profile.updated_at = now_rfc3339();
            state.profile = profile.clone();
            Ok(profile)
        })
    }

    // ---- Settings -------------------------------------------------------

    pub fn setting(&self, key: &str) -> Result<Option<Json>> {
        Ok(self.read_state()?.settings.get(key).cloned())
    }

    pub fn set_setting(&self, key: impl Into<String>, value: Json) -> Result<()> {
        let key = key.into();
        if key.trim().is_empty() {
            return Err(AppError::invalid("setting key must not be empty"));
        }
        self.mutate(|state| {
            state.settings.insert(key, value);
            Ok(())
        })
    }

    pub fn remove_setting(&self, key: &str) -> Result<bool> {
        self.mutate(|state| Ok(state.settings.remove(key).is_some()))
    }

    // ---- Agents ---------------------------------------------------------

    pub fn list_agents(&self) -> Result<Vec<AgentDefinition>> {
        Ok(self.read_state()?.agents.clone())
    }

    pub fn get_agent(&self, id: &str) -> Result<AgentDefinition> {
        self.read_state()?
            .agents
            .iter()
            .find(|agent| agent.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found(format!("agent '{id}' not found")))
    }

    /// Insert or update an agent. The id must be a short slug-like string.
    pub fn save_agent(&self, mut agent: AgentDefinition) -> Result<AgentDefinition> {
        agent.id = agent.id.trim().to_ascii_lowercase();
        validate_agent_id(&agent.id)?;
        if agent.name.trim().is_empty() {
            return Err(AppError::invalid("agent name must not be empty"));
        }
        for tool in &agent.tools {
            if !agent_core::model::TOOL_NAMES.contains(&tool.as_str()) {
                return Err(AppError::invalid(format!(
                    "unknown tool '{tool}' in agent '{}'",
                    agent.id
                )));
            }
        }
        self.mutate(|state| {
            let now = now_rfc3339();
            if let Some(existing) = state.agents.iter_mut().find(|item| item.id == agent.id) {
                agent.created_at = existing.created_at.clone();
                agent.updated_at = now;
                *existing = agent.clone();
            } else {
                agent.created_at = now.clone();
                agent.updated_at = now;
                state.agents.push(agent.clone());
            }
            Ok(agent)
        })
    }

    pub fn delete_agent(&self, id: &str) -> Result<AgentDefinition> {
        if id == "personal-assistant" {
            return Err(AppError::conflict(
                "the default personal-assistant agent cannot be deleted",
            ));
        }
        self.mutate(|state| {
            let index = state
                .agents
                .iter()
                .position(|agent| agent.id == id)
                .ok_or_else(|| AppError::not_found(format!("agent '{id}' not found")))?;
            let removed = state.agents.remove(index);
            for conversation in &mut state.conversations {
                if conversation.agent_id.as_deref() == Some(id) {
                    conversation.agent_id = None;
                }
            }
            Ok(removed)
        })
    }

    // ---- Conversations --------------------------------------------------

    pub fn list_conversations(&self) -> Result<Vec<Conversation>> {
        let mut conversations = self.read_state()?.conversations.clone();
        conversations.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(conversations)
    }

    pub fn get_conversation(&self, id: &str) -> Result<Conversation> {
        self.read_state()?
            .conversations
            .iter()
            .find(|conversation| conversation.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found(format!("conversation '{id}' not found")))
    }

    pub fn create_conversation(
        &self,
        title: impl Into<String>,
        agent_id: Option<String>,
    ) -> Result<Conversation> {
        let title = {
            let title = title.into();
            if title.trim().is_empty() {
                "New chat".to_string()
            } else {
                agent_core::text::truncate_chars(title.trim(), 120)
            }
        };
        if let Some(agent_id) = &agent_id {
            let exists = self
                .read_state()?
                .agents
                .iter()
                .any(|agent| &agent.id == agent_id);
            if !exists {
                return Err(AppError::invalid(format!(
                    "agent '{agent_id}' does not exist"
                )));
            }
        }
        let mut conversation = Conversation::new(title);
        conversation.agent_id = agent_id;
        self.mutate(|state| {
            state.conversations.push(conversation.clone());
            Ok(conversation)
        })
    }

    pub fn update_conversation(
        &self,
        id: &str,
        title: Option<String>,
        agent_id: Option<Option<String>>,
    ) -> Result<Conversation> {
        self.mutate(|state| {
            let conversation = state
                .conversations
                .iter_mut()
                .find(|conversation| conversation.id == id)
                .ok_or_else(|| AppError::not_found(format!("conversation '{id}' not found")))?;
            if let Some(title) = title {
                let title = title.trim();
                if title.is_empty() {
                    return Err(AppError::invalid("conversation title must not be empty"));
                }
                conversation.title = agent_core::text::truncate_chars(title, 120);
            }
            if let Some(agent_id) = agent_id {
                if let Some(agent_id) = &agent_id {
                    if !state.agents.iter().any(|agent| &agent.id == agent_id) {
                        return Err(AppError::invalid(format!(
                            "agent '{agent_id}' does not exist"
                        )));
                    }
                }
                conversation.agent_id = agent_id;
            }
            conversation.updated_at = now_rfc3339();
            Ok(conversation.clone())
        })
    }

    pub fn delete_conversation(&self, id: &str) -> Result<Conversation> {
        self.mutate(|state| {
            let index = state
                .conversations
                .iter()
                .position(|conversation| conversation.id == id)
                .ok_or_else(|| AppError::not_found(format!("conversation '{id}' not found")))?;
            Ok(state.conversations.remove(index))
        })
    }

    pub fn add_message(&self, conversation_id: &str, message: Message) -> Result<Conversation> {
        if message.content.trim().is_empty() {
            return Err(AppError::invalid("message content must not be empty"));
        }
        self.mutate(|state| {
            let conversation = state
                .conversations
                .iter_mut()
                .find(|conversation| conversation.id == conversation_id)
                .ok_or_else(|| {
                    AppError::not_found(format!("conversation '{conversation_id}' not found"))
                })?;
            if conversation.title == "New chat"
                && conversation.messages.is_empty()
                && message.role == agent_core::model::Role::User
            {
                conversation.title = agent_core::text::snippet(&message.content, 60);
            }
            conversation.updated_at = now_rfc3339();
            conversation.messages.push(message);
            Ok(conversation.clone())
        })
    }

    // ---- Memories -------------------------------------------------------

    pub fn list_memories(&self, include_archived: bool) -> Result<Vec<Memory>> {
        let mut memories: Vec<Memory> = self
            .read_state()?
            .memories
            .iter()
            .filter(|memory| include_archived || !memory.archived)
            .cloned()
            .collect();
        memories.sort_by(|a, b| {
            b.importance
                .cmp(&a.importance)
                .then(b.updated_at.cmp(&a.updated_at))
        });
        Ok(memories)
    }

    pub fn get_memory(&self, id: &str) -> Result<Memory> {
        self.read_state()?
            .memories
            .iter()
            .find(|memory| memory.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found(format!("memory '{id}' not found")))
    }

    /// Save a new memory. An empty id or an unknown id creates a fresh id.
    pub fn save_memory(&self, mut memory: Memory) -> Result<Memory> {
        if memory.content.trim().is_empty() {
            return Err(AppError::invalid("memory content must not be empty"));
        }
        if memory.content.chars().count() > 20_000 {
            return Err(AppError::invalid("memory content is too long"));
        }
        memory.importance = memory.importance.clamp(1, 5);
        memory.tags = normalize_tags(memory.tags);
        self.mutate(|state| {
            let now = now_rfc3339();
            if memory.id.trim().is_empty() {
                memory.id = new_id("mem");
            }
            if let Some(existing) = state.memories.iter_mut().find(|item| item.id == memory.id) {
                memory.created_at = existing.created_at.clone();
                memory.updated_at = now;
                *existing = memory.clone();
            } else {
                if memory.created_at.trim().is_empty() {
                    memory.created_at = now.clone();
                }
                memory.updated_at = now;
                state.memories.push(memory.clone());
            }
            Ok(memory)
        })
    }

    pub fn add_memory(
        &self,
        kind: MemoryKind,
        content: impl Into<String>,
        tags: Vec<String>,
        importance: u8,
        source: Option<String>,
    ) -> Result<Memory> {
        let mut memory = Memory::new(kind, content);
        memory.tags = tags;
        memory.importance = importance.clamp(1, 5);
        memory.source = source;
        self.save_memory(memory)
    }

    pub fn delete_memory(&self, id: &str) -> Result<Memory> {
        self.mutate(|state| {
            let index = state
                .memories
                .iter()
                .position(|memory| memory.id == id)
                .ok_or_else(|| AppError::not_found(format!("memory '{id}' not found")))?;
            Ok(state.memories.remove(index))
        })
    }

    /// Rank memories by keyword overlap with the query.
    pub fn search_memories(&self, query: &str, limit: usize) -> Result<Vec<MemoryHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(self
                .list_memories(false)?
                .into_iter()
                .take(limit)
                .map(|memory| MemoryHit { memory, score: 0.0 })
                .collect());
        }
        let lower_query = query.to_lowercase();
        let terms = tokenize(query);
        let state = self.read_state()?;
        let mut hits: Vec<MemoryHit> = state
            .memories
            .iter()
            .filter(|memory| !memory.archived)
            .filter_map(|memory| {
                let content = memory.content.to_lowercase();
                let tags = memory.tags.join(" ").to_lowercase();
                let mut matched = 0.0;
                let mut score = 0.0;
                if content.contains(&lower_query) || tags.contains(&lower_query) {
                    score += 4.0;
                }
                for term in &terms {
                    if content.contains(term) {
                        score += 1.0;
                        matched += 1.0;
                    }
                    if tags.contains(term) {
                        score += 0.5;
                        matched += 1.0;
                    }
                }
                if score == 0.0 {
                    return None;
                }
                if !terms.is_empty() {
                    score += 2.0 * (matched / terms.len() as f64).min(1.0);
                }
                score += memory.importance as f64 * 0.2;
                if memory.kind == MemoryKind::Preference || memory.kind == MemoryKind::Profile {
                    score += 0.3;
                }
                Some(MemoryHit {
                    memory: memory.clone(),
                    score,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.memory.updated_at.cmp(&a.memory.updated_at))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    /// Mark memories as used (updates `last_accessed_at`).
    pub fn touch_memories(&self, ids: &[String]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.mutate(|state| {
            let now = now_rfc3339();
            for memory in &mut state.memories {
                if ids.contains(&memory.id) {
                    memory.last_accessed_at = Some(now.clone());
                }
            }
            Ok(())
        })
    }

    // ---- Tasks ----------------------------------------------------------

    pub fn list_tasks(&self, status: Option<TaskStatus>) -> Result<Vec<Task>> {
        let mut tasks: Vec<Task> = self
            .read_state()?
            .tasks
            .iter()
            .filter(|task| status.map(|status| task.status == status).unwrap_or(true))
            .cloned()
            .collect();
        tasks.sort_by(|a, b| {
            status_rank(a.status)
                .cmp(&status_rank(b.status))
                .then(b.priority.cmp(&a.priority))
                .then(a.due.cmp(&b.due))
                .then(b.created_at.cmp(&a.created_at))
        });
        Ok(tasks)
    }

    pub fn get_task(&self, id: &str) -> Result<Task> {
        self.read_state()?
            .tasks
            .iter()
            .find(|task| task.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found(format!("task '{id}' not found")))
    }

    pub fn create_task(&self, mut task: Task) -> Result<Task> {
        if task.title.trim().is_empty() {
            return Err(AppError::invalid("task title must not be empty"));
        }
        task.title = agent_core::text::truncate_chars(task.title.trim(), 200);
        task.priority = task.priority.clamp(1, 3);
        task.tags = normalize_tags(task.tags);
        self.mutate(|state| {
            let now = now_rfc3339();
            task.id = new_id("task");
            task.created_at = now.clone();
            task.updated_at = now;
            if task.status == TaskStatus::Done {
                task.completed_at = Some(now_rfc3339());
            }
            state.tasks.push(task.clone());
            Ok(task)
        })
    }

    /// Update an existing task. Id and creation time are preserved.
    pub fn update_task(&self, mut task: Task) -> Result<Task> {
        if task.title.trim().is_empty() {
            return Err(AppError::invalid("task title must not be empty"));
        }
        task.title = agent_core::text::truncate_chars(task.title.trim(), 200);
        task.priority = task.priority.clamp(1, 3);
        task.tags = normalize_tags(task.tags);
        self.mutate(|state| {
            let index = state
                .tasks
                .iter()
                .position(|existing| existing.id == task.id)
                .ok_or_else(|| AppError::not_found(format!("task '{}' not found", task.id)))?;
            let existing = &state.tasks[index];
            task.created_at = existing.created_at.clone();
            task.updated_at = now_rfc3339();
            task.completed_at = if task.status == TaskStatus::Done {
                existing
                    .completed_at
                    .clone()
                    .or_else(|| Some(task.updated_at.clone()))
            } else {
                None
            };
            state.tasks[index] = task.clone();
            Ok(task)
        })
    }

    pub fn set_task_status(&self, id: &str, status: TaskStatus) -> Result<Task> {
        let mut task = self.get_task(id)?;
        task.status = status;
        self.update_task(task)
    }

    pub fn delete_task(&self, id: &str) -> Result<Task> {
        self.mutate(|state| {
            let index = state
                .tasks
                .iter()
                .position(|task| task.id == id)
                .ok_or_else(|| AppError::not_found(format!("task '{id}' not found")))?;
            Ok(state.tasks.remove(index))
        })
    }

    // ---- Events ---------------------------------------------------------

    pub fn log_event(
        &self,
        kind: impl Into<String>,
        summary: impl Into<String>,
        actor: impl Into<String>,
        data: Json,
    ) -> Result<Event> {
        let mut event = Event::new(kind, summary, actor);
        event.data = data;
        self.mutate(|state| {
            state.events.push(event.clone());
            if state.events.len() > MAX_EVENTS {
                let drain = state.events.len() - MAX_EVENTS;
                state.events.drain(0..drain);
            }
            Ok(event)
        })
    }

    pub fn list_events(&self, limit: usize) -> Result<Vec<Event>> {
        let mut events = self.read_state()?.events.clone();
        events.reverse();
        events.truncate(limit);
        Ok(events)
    }

    // ---- Stats ----------------------------------------------------------

    pub fn stats(&self) -> Result<DatabaseStats> {
        let state = self.read_state()?;
        Ok(DatabaseStats {
            conversations: state.conversations.len(),
            messages: state
                .conversations
                .iter()
                .map(|conversation| conversation.messages.len())
                .sum(),
            memories: state
                .memories
                .iter()
                .filter(|memory| !memory.archived)
                .count(),
            open_tasks: state
                .tasks
                .iter()
                .filter(|task| matches!(task.status, TaskStatus::Todo | TaskStatus::Doing))
                .count(),
            done_tasks: state
                .tasks
                .iter()
                .filter(|task| task.status == TaskStatus::Done)
                .count(),
            agents: state.agents.len(),
            events: state.events.len(),
        })
    }
}

fn load_state(path: &Path) -> Result<DatabaseState> {
    let text = fs::read_to_string(path)
        .map_err(|e| AppError::storage(format!("cannot read {}: {e}", path.display())))?;
    match Json::parse(&text)
        .map_err(|e| format!("{e}"))
        .and_then(|value| DatabaseState::from_json(&value).map_err(|e| e.to_string()))
    {
        Ok(state) => Ok(state),
        Err(message) => {
            // Preserve the unreadable file instead of silently overwriting it,
            // then continue with a fresh database.
            let stamp = now_unix_millis();
            let backup = path.with_file_name(format!("state.corrupt-{stamp}.json"));
            fs::rename(path, &backup).map_err(|e| {
                AppError::storage(format!(
                    "database {} is unreadable ({message}) and could not be moved aside: {e}",
                    path.display()
                ))
            })?;
            Ok(DatabaseState::default())
        }
    }
}

fn validate_agent_id(id: &str) -> Result<()> {
    if id.is_empty() || id.chars().count() > 64 {
        return Err(AppError::invalid(
            "agent id must be between 1 and 64 characters",
        ));
    }
    let valid = id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if !valid {
        return Err(AppError::invalid(
            "agent id may contain only letters, digits, '-', '_' and '.'",
        ));
    }
    Ok(())
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = tags
        .into_iter()
        .map(|tag| tag.trim().to_lowercase())
        .filter(|tag| !tag.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out.truncate(32);
    out
}

fn status_rank(status: TaskStatus) -> u8 {
    match status {
        TaskStatus::Doing => 0,
        TaskStatus::Todo => 1,
        TaskStatus::Done => 2,
        TaskStatus::Cancelled => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;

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
                "db-{label}-{}-{}-{}",
                std::process::id(),
                now_unix_millis(),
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

    #[test]
    fn opens_with_seeded_agents_and_persists_across_reopen() {
        let home = TestHome::new("open");
        let db = Database::open(&home.path).unwrap();
        assert_eq!(db.list_agents().unwrap().len(), 4);

        let conversation = db
            .create_conversation("", Some("personal-assistant".into()))
            .unwrap();
        assert_eq!(conversation.title, "New chat");
        let updated = db
            .add_message(&conversation.id, Message::user("Hello from a test"))
            .unwrap();
        assert_eq!(updated.messages.len(), 1);
        assert!(updated.title.contains("Hello"));
        drop(db);

        let db = Database::open(&home.path).unwrap();
        let loaded = db.get_conversation(&conversation.id).unwrap();
        assert_eq!(loaded.messages.len(), 1);
        assert_eq!(db.profile().unwrap().timezone, "Asia/Bangkok");
    }

    #[test]
    fn memories_search_ranks_and_updates() {
        let home = TestHome::new("memories");
        let db = Database::open(&home.path).unwrap();
        let memory = db
            .add_memory(
                MemoryKind::Preference,
                "I prefer concise answers in Thai",
                vec!["style".into()],
                5,
                None,
            )
            .unwrap();
        db.add_memory(
            MemoryKind::Fact,
            "The capital of France is Paris",
            Vec::new(),
            2,
            None,
        )
        .unwrap();
        let hits = db.search_memories("concise thai", 5).unwrap();
        assert_eq!(hits[0].memory.id, memory.id);
        assert!(hits[0].score > 0.0);
        assert!(db.search_memories("zzzzzz", 5).unwrap().is_empty());

        let mut edited = memory.clone();
        edited.content = "I prefer very concise answers".into();
        let saved = db.save_memory(edited).unwrap();
        assert_eq!(saved.created_at, memory.created_at);
        assert_eq!(db.list_memories(false).unwrap().len(), 2);
    }

    #[test]
    fn tasks_support_crud_and_completion() {
        let home = TestHome::new("tasks");
        let db = Database::open(&home.path).unwrap();
        let mut task = Task::new("Ship the agent");
        task.priority = 3;
        task.tags = vec![" Work ".into(), "work".into()];
        let task = db.create_task(task).unwrap();
        assert_eq!(task.tags, vec!["work"]);

        let done = db.set_task_status(&task.id, TaskStatus::Done).unwrap();
        assert!(done.completed_at.is_some());
        assert_eq!(db.list_tasks(Some(TaskStatus::Done)).unwrap().len(), 1);
        assert_eq!(db.stats().unwrap().open_tasks, 0);

        let reopened = db.set_task_status(&task.id, TaskStatus::Todo).unwrap();
        assert!(reopened.completed_at.is_none());
        db.delete_task(&task.id).unwrap();
        assert!(db.get_task(&task.id).is_err());
    }

    #[test]
    fn agents_validate_ids_and_protect_default() {
        let home = TestHome::new("agents");
        let db = Database::open(&home.path).unwrap();
        let mut custom = AgentDefinition::new("my-agent", "My Agent", "test");
        custom.tools = vec!["calculator".into()];
        let saved = db.save_agent(custom).unwrap();
        assert_eq!(saved.id, "my-agent");
        assert_eq!(db.list_agents().unwrap().len(), 5);
        assert!(db.delete_agent("personal-assistant").is_err());
        assert!(db
            .save_agent(AgentDefinition::new("Bad Id!", "Bad", "invalid"))
            .is_err());
        assert!(db
            .save_agent({
                let mut bad = AgentDefinition::new("bad-tool", "Bad", "invalid");
                bad.tools = vec!["not_a_tool".into()];
                bad
            })
            .is_err());
    }

    #[test]
    fn events_are_newest_first() {
        let home = TestHome::new("events");
        let db = Database::open(&home.path).unwrap();
        db.log_event("test", "first", "tester", Json::object())
            .unwrap();
        db.log_event("test", "second", "tester", Json::object())
            .unwrap();
        let events = db.list_events(10).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].summary, "second");
    }
}
