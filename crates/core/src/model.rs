//! Domain models for the Personal Agent System.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::error::{AppError, Result};
use crate::json::Json;
use crate::time::{new_id, now_rfc3339};

/// Convert a model into a JSON value for persistence and API responses.
pub trait ToJson {
    fn to_json(&self) -> Json;
}

impl ToJson for Json {
    fn to_json(&self) -> Json {
        self.clone()
    }
}

impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Json {
        match self {
            Some(value) => value.to_json(),
            None => Json::Null,
        }
    }
}

impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self) -> Json {
        Json::Array(self.iter().map(ToJson::to_json).collect())
    }
}

fn required_str(value: &Json, field: &str) -> Result<String> {
    value
        .get_str(field)
        .map(ToOwned::to_owned)
        .ok_or_else(|| AppError::invalid(format!("missing or invalid field '{field}'")))
}

fn optional_str(value: &Json, field: &str) -> Option<String> {
    value.get_str(field).map(ToOwned::to_owned)
}

fn required_bool(value: &Json, field: &str) -> Result<bool> {
    value
        .get_bool(field)
        .ok_or_else(|| AppError::invalid(format!("missing or invalid field '{field}'")))
}

fn required_u8(value: &Json, field: &str) -> Result<u8> {
    value
        .get_i64(field)
        .map(|number| number.clamp(0, 255) as u8)
        .ok_or_else(|| AppError::invalid(format!("missing or invalid field '{field}'")))
}

fn timestamp_or_now(value: &Json, field: &str) -> String {
    value
        .get_str(field)
        .map(ToOwned::to_owned)
        .unwrap_or_else(now_rfc3339)
}

// ---------------------------------------------------------------------------
// Messages and conversations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = AppError;

    fn from_str(input: &str) -> Result<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "system" => Ok(Role::System),
            "user" => Ok(Role::User),
            "assistant" => Ok(Role::Assistant),
            "tool" => Ok(Role::Tool),
            other => Err(AppError::invalid(format!("unknown message role '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub content: String,
    pub created_at: String,
    pub agent: Option<String>,
    pub tool_name: Option<String>,
    pub metadata: Json,
}

impl Message {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Message {
            id: new_id("msg"),
            role,
            content: content.into(),
            created_at: now_rfc3339(),
            agent: None,
            tool_name: None,
            metadata: Json::object(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Message::new(Role::User, content)
    }

    pub fn assistant(content: impl Into<String>, agent: impl Into<String>) -> Self {
        let mut message = Message::new(Role::Assistant, content);
        message.agent = Some(agent.into());
        message
    }

    pub fn tool(tool_name: impl Into<String>, content: impl Into<String>) -> Self {
        let mut message = Message::new(Role::Tool, content);
        message.tool_name = Some(tool_name.into());
        message
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let role: Role = required_str(value, "role")?.parse()?;
        let mut metadata = value.get("metadata").cloned().unwrap_or_else(Json::object);
        if !matches!(metadata, Json::Object(_)) {
            metadata = Json::object();
        }
        Ok(Message {
            id: value
                .get_str("id")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_id("msg")),
            role,
            content: required_str(value, "content")?,
            created_at: timestamp_or_now(value, "created_at"),
            agent: optional_str(value, "agent"),
            tool_name: optional_str(value, "tool_name"),
            metadata,
        })
    }
}

impl ToJson for Message {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("role", Json::from(self.role.as_str())),
            ("content", Json::from(&self.content)),
            ("created_at", Json::from(&self.created_at)),
            ("agent", Json::from(&self.agent)),
            ("tool_name", Json::from(&self.tool_name)),
            ("metadata", self.metadata.clone()),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub agent_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<Message>,
}

impl Conversation {
    pub fn new(title: impl Into<String>) -> Self {
        let now = now_rfc3339();
        Conversation {
            id: new_id("conv"),
            title: title.into(),
            agent_id: None,
            created_at: now.clone(),
            updated_at: now,
            messages: Vec::new(),
        }
    }

    pub fn last_message(&self) -> Option<&Message> {
        self.messages.last()
    }

    /// A compact representation for lists; messages are omitted.
    pub fn summary_json(&self) -> Json {
        let preview = self
            .last_message()
            .map(|message| crate::text::snippet(&message.content, 140))
            .unwrap_or_default();
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("title", Json::from(&self.title)),
            ("agent_id", Json::from(&self.agent_id)),
            ("created_at", Json::from(&self.created_at)),
            ("updated_at", Json::from(&self.updated_at)),
            ("message_count", Json::from(self.messages.len())),
            ("preview", Json::from(preview)),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let messages = value
            .get_array("messages")
            .unwrap_or(&[])
            .iter()
            .map(Message::from_json)
            .collect::<Result<Vec<_>>>()?;
        let created_at = timestamp_or_now(value, "created_at");
        Ok(Conversation {
            id: value
                .get_str("id")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_id("conv")),
            title: value.get_str("title").unwrap_or("Untitled").to_string(),
            agent_id: optional_str(value, "agent_id"),
            updated_at: value
                .get_str("updated_at")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| created_at.clone()),
            created_at,
            messages,
        })
    }
}

impl ToJson for Conversation {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("title", Json::from(&self.title)),
            ("agent_id", Json::from(&self.agent_id)),
            ("created_at", Json::from(&self.created_at)),
            ("updated_at", Json::from(&self.updated_at)),
            ("messages", self.messages.to_json()),
        ])
    }
}

// ---------------------------------------------------------------------------
// Memories
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    Fact,
    Preference,
    Event,
    Note,
    Goal,
    Profile,
}

impl MemoryKind {
    pub const ALL: [MemoryKind; 6] = [
        MemoryKind::Fact,
        MemoryKind::Preference,
        MemoryKind::Event,
        MemoryKind::Note,
        MemoryKind::Goal,
        MemoryKind::Profile,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MemoryKind::Fact => "fact",
            MemoryKind::Preference => "preference",
            MemoryKind::Event => "event",
            MemoryKind::Note => "note",
            MemoryKind::Goal => "goal",
            MemoryKind::Profile => "profile",
        }
    }
}

impl fmt::Display for MemoryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MemoryKind {
    type Err = AppError;

    fn from_str(input: &str) -> Result<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "fact" => Ok(MemoryKind::Fact),
            "preference" | "pref" => Ok(MemoryKind::Preference),
            "event" => Ok(MemoryKind::Event),
            "note" => Ok(MemoryKind::Note),
            "goal" => Ok(MemoryKind::Goal),
            "profile" => Ok(MemoryKind::Profile),
            other => Err(AppError::invalid(format!("unknown memory kind '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub id: String,
    pub kind: MemoryKind,
    pub content: String,
    pub tags: Vec<String>,
    pub source: Option<String>,
    /// Importance from 1 (low) to 5 (critical).
    pub importance: u8,
    pub created_at: String,
    pub updated_at: String,
    pub last_accessed_at: Option<String>,
    pub archived: bool,
}

impl Memory {
    pub fn new(kind: MemoryKind, content: impl Into<String>) -> Self {
        let now = now_rfc3339();
        Memory {
            id: new_id("mem"),
            kind,
            content: content.into(),
            tags: Vec::new(),
            source: None,
            importance: 3,
            created_at: now.clone(),
            updated_at: now,
            last_accessed_at: None,
            archived: false,
        }
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let created_at = timestamp_or_now(value, "created_at");
        Ok(Memory {
            id: value
                .get_str("id")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_id("mem")),
            kind: value
                .get_str("kind")
                .unwrap_or("fact")
                .parse()
                .unwrap_or(MemoryKind::Fact),
            content: required_str(value, "content")?,
            tags: value.get_str_array("tags"),
            source: optional_str(value, "source"),
            importance: value
                .get_i64("importance")
                .map(|value| value.clamp(1, 5) as u8)
                .unwrap_or(3),
            updated_at: value
                .get_str("updated_at")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| created_at.clone()),
            created_at,
            last_accessed_at: optional_str(value, "last_accessed_at"),
            archived: value.get_bool("archived").unwrap_or(false),
        })
    }
}

impl ToJson for Memory {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("kind", Json::from(self.kind.as_str())),
            ("content", Json::from(&self.content)),
            ("tags", Json::from(self.tags.clone())),
            ("source", Json::from(&self.source)),
            ("importance", Json::from(self.importance as u64)),
            ("created_at", Json::from(&self.created_at)),
            ("updated_at", Json::from(&self.updated_at)),
            ("last_accessed_at", Json::from(&self.last_accessed_at)),
            ("archived", Json::from(self.archived)),
        ])
    }
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Todo,
    Doing,
    Done,
    Cancelled,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 4] = [
        TaskStatus::Todo,
        TaskStatus::Doing,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Todo => "todo",
            TaskStatus::Doing => "doing",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskStatus {
    type Err = AppError;

    fn from_str(input: &str) -> Result<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "todo" | "open" | "pending" | "backlog" => Ok(TaskStatus::Todo),
            "doing" | "in_progress" | "in-progress" | "active" => Ok(TaskStatus::Doing),
            "done" | "completed" | "complete" => Ok(TaskStatus::Done),
            "cancelled" | "canceled" | "archived" => Ok(TaskStatus::Cancelled),
            other => Err(AppError::invalid(format!("unknown task status '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub details: String,
    pub status: TaskStatus,
    /// Priority from 1 (low) to 3 (high).
    pub priority: u8,
    pub tags: Vec<String>,
    pub due: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
}

impl Task {
    pub fn new(title: impl Into<String>) -> Self {
        let now = now_rfc3339();
        Task {
            id: new_id("task"),
            title: title.into(),
            details: String::new(),
            status: TaskStatus::Todo,
            priority: 2,
            tags: Vec::new(),
            due: None,
            created_at: now.clone(),
            updated_at: now,
            completed_at: None,
        }
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let created_at = timestamp_or_now(value, "created_at");
        Ok(Task {
            id: value
                .get_str("id")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_id("task")),
            title: required_str(value, "title")?,
            details: value.get_str("details").unwrap_or("").to_string(),
            status: value
                .get_str("status")
                .unwrap_or("todo")
                .parse()
                .unwrap_or(TaskStatus::Todo),
            priority: value
                .get_i64("priority")
                .map(|value| value.clamp(1, 3) as u8)
                .unwrap_or(2),
            tags: value.get_str_array("tags"),
            due: optional_str(value, "due"),
            updated_at: value
                .get_str("updated_at")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| created_at.clone()),
            created_at,
            completed_at: optional_str(value, "completed_at"),
        })
    }
}

impl ToJson for Task {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("title", Json::from(&self.title)),
            ("details", Json::from(&self.details)),
            ("status", Json::from(self.status.as_str())),
            ("priority", Json::from(self.priority as u64)),
            ("tags", Json::from(self.tags.clone())),
            ("due", Json::from(&self.due)),
            ("created_at", Json::from(&self.created_at)),
            ("updated_at", Json::from(&self.updated_at)),
            ("completed_at", Json::from(&self.completed_at)),
        ])
    }
}

// ---------------------------------------------------------------------------
// Agents
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct AgentDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub tools: Vec<String>,
    pub model: Option<String>,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl AgentDefinition {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        let now = now_rfc3339();
        AgentDefinition {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            system_prompt: String::new(),
            tools: Vec::new(),
            model: None,
            enabled: true,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let created_at = timestamp_or_now(value, "created_at");
        Ok(AgentDefinition {
            id: required_str(value, "id")?,
            name: value.get_str("name").unwrap_or("Agent").to_string(),
            description: value.get_str("description").unwrap_or("").to_string(),
            system_prompt: value.get_str("system_prompt").unwrap_or("").to_string(),
            tools: value.get_str_array("tools"),
            model: optional_str(value, "model"),
            enabled: value.get_bool("enabled").unwrap_or(true),
            updated_at: value
                .get_str("updated_at")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| created_at.clone()),
            created_at,
        })
    }
}

impl ToJson for AgentDefinition {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("name", Json::from(&self.name)),
            ("description", Json::from(&self.description)),
            ("system_prompt", Json::from(&self.system_prompt)),
            ("tools", Json::from(self.tools.clone())),
            ("model", Json::from(&self.model)),
            ("enabled", Json::from(self.enabled)),
            ("created_at", Json::from(&self.created_at)),
            ("updated_at", Json::from(&self.updated_at)),
        ])
    }
}

/// Every built-in tool name exposed to the agent and the HTTP API.
pub const TOOL_NAMES: [&str; 27] = [
    "calculator",
    "astrology",
    "knowledge_search",
    "knowledge_get",
    "memory_search",
    "memory_save",
    "tasks",
    "time",
    "contents",
    "read",
    "glob",
    "grep",
    "edit",
    "write",
    "patch",
    "shell",
    "webfetch",
    "websearch",
    "image_generate",
    "question",
    "skill",
    "subagent",
    "execute",
    "sessions",
    "worktrees",
    "browser",
    "extensions",
];

pub fn default_agents() -> Vec<AgentDefinition> {
    let mut assistant = AgentDefinition::new(
        "personal-assistant",
        "ผู้ช่วยส่วนตัว",
        "ผู้ช่วยหลักที่จำข้อมูลส่วนตัว วางแผนงาน และเรียกใช้เครื่องมือที่จำเป็น",
    );
    assistant.system_prompt =
        "You are the user's personal assistant. Reply in the user's language. \
Be concise, practical and honest about uncertainty. Use the available tools for arithmetic, \
astrology charts, knowledge search, memory and tasks. You can also work with files, run shell \
commands, fetch and search the web, generate images and delegate to other agents when the task \
clearly requires it. Inspect before you modify, avoid destructive commands, never invent tool \
results or personal facts, and ask the user when an action could be risky or irreversible."
            .to_string();
    assistant.tools = TOOL_NAMES.iter().map(|name| name.to_string()).collect();

    let mut astrologer = AgentDefinition::new(
        "astrologer",
        "นักโหราศาสตร์",
        "คำนวณและตีความ BaZi, Vedic, Western และ Human Design พร้อมสรุปรวม",
    );
    astrologer.system_prompt =
        "You are a careful astrology research assistant. Use the astrology tool for \
every chart and clearly separate computed facts from rule-based and symbolic interpretation. \
Never present astrology as medical, financial or legal advice."
            .to_string();
    astrologer.tools = vec![
        "astrology".into(),
        "calculator".into(),
        "knowledge_search".into(),
        "memory_search".into(),
        "time".into(),
        "skill".into(),
        "webfetch".into(),
        "websearch".into(),
    ];

    let mut researcher = AgentDefinition::new(
        "researcher",
        "นักวิจัย",
        "ค้นและสรุปคลังความรู้ส่วนตัว พร้อมบันทึกข้อค้นพบกลับเข้า Second Brain",
    );
    researcher.system_prompt =
        "You are an evidence-first research assistant. Search the local knowledge \
base, cite note ids, state uncertainty and save durable findings as memories when useful."
            .to_string();
    researcher.tools = vec![
        "knowledge_search".into(),
        "knowledge_get".into(),
        "memory_search".into(),
        "memory_save".into(),
        "calculator".into(),
        "time".into(),
        "contents".into(),
        "read".into(),
        "glob".into(),
        "grep".into(),
        "skill".into(),
        "webfetch".into(),
        "websearch".into(),
        "sessions".into(),
    ];

    let mut planner = AgentDefinition::new(
        "planner",
        "ผู้วางแผน",
        "จัดการงานและเป้าหมายส่วนตัวจากความจำและรายการงาน",
    );
    planner.system_prompt =
        "You are a personal planning assistant. Turn intentions into concrete tasks, \
prioritise honestly and review open work. Use the tasks and memory tools instead of guessing."
            .to_string();
    planner.tools = vec![
        "tasks".into(),
        "memory_search".into(),
        "memory_save".into(),
        "time".into(),
        "sessions".into(),
        "skill".into(),
        "execute".into(),
    ];

    vec![assistant, astrologer, researcher, planner]
}

// ---------------------------------------------------------------------------
// Profile, events and settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub timezone: String,
    pub locale: String,
    pub birth_date: Option<String>,
    pub birth_time: Option<String>,
    pub birth_place: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub bio: String,
    pub preferences: BTreeMap<String, String>,
    pub updated_at: String,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: String::new(),
            timezone: "Asia/Bangkok".into(),
            locale: "th".into(),
            birth_date: None,
            birth_time: None,
            birth_place: None,
            latitude: None,
            longitude: None,
            bio: String::new(),
            preferences: BTreeMap::new(),
            updated_at: now_rfc3339(),
        }
    }
}

impl Profile {
    pub fn from_json(value: &Json) -> Result<Self> {
        let preferences = value
            .get_object("preferences")
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| value.as_str().map(|v| (key.clone(), v.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let default = Profile::default();
        Ok(Profile {
            name: value.get_str("name").unwrap_or("").to_string(),
            timezone: value
                .get_str("timezone")
                .unwrap_or(&default.timezone)
                .to_string(),
            locale: value
                .get_str("locale")
                .unwrap_or(&default.locale)
                .to_string(),
            birth_date: optional_str(value, "birth_date"),
            birth_time: optional_str(value, "birth_time"),
            birth_place: optional_str(value, "birth_place"),
            latitude: value.get_f64("latitude"),
            longitude: value.get_f64("longitude"),
            bio: value.get_str("bio").unwrap_or("").to_string(),
            preferences,
            updated_at: timestamp_or_now(value, "updated_at"),
        })
    }
}

impl ToJson for Profile {
    fn to_json(&self) -> Json {
        let preferences = self
            .preferences
            .iter()
            .map(|(key, value)| (key.clone(), Json::from(value)))
            .collect::<BTreeMap<_, _>>();
        Json::object_from([
            ("name", Json::from(&self.name)),
            ("timezone", Json::from(&self.timezone)),
            ("locale", Json::from(&self.locale)),
            ("birth_date", Json::from(&self.birth_date)),
            ("birth_time", Json::from(&self.birth_time)),
            ("birth_place", Json::from(&self.birth_place)),
            ("latitude", Json::from(self.latitude)),
            ("longitude", Json::from(self.longitude)),
            ("bio", Json::from(&self.bio)),
            ("preferences", Json::Object(preferences)),
            ("updated_at", Json::from(&self.updated_at)),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: String,
    pub kind: String,
    pub summary: String,
    pub actor: String,
    pub created_at: String,
    pub data: Json,
}

impl Event {
    pub fn new(
        kind: impl Into<String>,
        summary: impl Into<String>,
        actor: impl Into<String>,
    ) -> Self {
        Event {
            id: new_id("evt"),
            kind: kind.into(),
            summary: summary.into(),
            actor: actor.into(),
            created_at: now_rfc3339(),
            data: Json::object(),
        }
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Event {
            id: value
                .get_str("id")
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| new_id("evt")),
            kind: value.get_str("kind").unwrap_or("event").to_string(),
            summary: value.get_str("summary").unwrap_or("").to_string(),
            actor: value.get_str("actor").unwrap_or("system").to_string(),
            created_at: timestamp_or_now(value, "created_at"),
            data: value.get("data").cloned().unwrap_or_else(Json::object),
        })
    }
}

impl ToJson for Event {
    fn to_json(&self) -> Json {
        Json::object_from([
            ("id", Json::from(&self.id)),
            ("kind", Json::from(&self.kind)),
            ("summary", Json::from(&self.summary)),
            ("actor", Json::from(&self.actor)),
            ("created_at", Json::from(&self.created_at)),
            ("data", self.data.clone()),
        ])
    }
}

// Keep helpers used by future persistence code from producing warnings.
#[allow(dead_code)]
fn _required_helpers(value: &Json) -> Result<(bool, u8)> {
    Ok((
        required_bool(value, "enabled")?,
        required_u8(value, "priority")?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_roundtrip_preserves_messages() {
        let mut conversation = Conversation::new("Test");
        let mut message = Message::user("hello");
        message.metadata = Json::object_from([("source", Json::from("test"))]);
        conversation.messages.push(message);
        conversation
            .messages
            .push(Message::assistant("hi", "personal-assistant"));
        let value = conversation.to_json();
        assert_eq!(Conversation::from_json(&value).unwrap(), conversation);
        assert_eq!(
            conversation.summary_json().get_usize("message_count"),
            Some(2)
        );
    }

    #[test]
    fn memory_task_and_profile_roundtrip() {
        let mut memory = Memory::new(MemoryKind::Preference, "Prefers concise answers");
        memory.tags.push("style".into());
        memory.importance = 5;
        let value = memory.to_json();
        assert_eq!(Memory::from_json(&value).unwrap(), memory);

        let mut task = Task::new("Write tests");
        task.status = TaskStatus::Doing;
        task.due = Some("2026-12-31".into());
        let value = task.to_json();
        assert_eq!(Task::from_json(&value).unwrap(), task);

        let mut profile = Profile::default();
        profile.name = "Demo".into();
        profile.preferences.insert("tone".into(), "friendly".into());
        let value = profile.to_json();
        assert_eq!(Profile::from_json(&value).unwrap(), profile);
    }

    #[test]
    fn status_and_role_parsing_is_flexible() {
        assert_eq!(
            "in_progress".parse::<TaskStatus>().unwrap(),
            TaskStatus::Doing
        );
        assert_eq!("Completed".parse::<TaskStatus>().unwrap(), TaskStatus::Done);
        assert_eq!("ASSISTANT".parse::<Role>().unwrap(), Role::Assistant);
        assert!("unknown".parse::<TaskStatus>().is_err());
    }

    #[test]
    fn default_agents_cover_all_tools() {
        let agents = default_agents();
        assert_eq!(agents.len(), 4);
        for tool in TOOL_NAMES {
            assert!(agents
                .iter()
                .any(|agent| agent.tools.iter().any(|name| name == tool)));
        }
    }
}
