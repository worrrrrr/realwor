//! JSON HTTP API for the Personal Agent System.
//!
//! Routing and business logic live in [`handle`], which is independent of the
//! socket layer and easy to test. [`server`] wraps it in a small threaded HTTP
//! server.

pub mod server;

use std::collections::BTreeMap;

use agent::{AgentEngine, ChatRequest};
use agent_core::json::Json;
use agent_core::model::{AgentDefinition, Memory, MemoryKind, Profile, Task, TaskStatus, ToJson};
use agent_core::time::new_id;
use agent_core::{AppError, Result};
use knowledge::{KnowledgeError, Note, NoteSummary, SearchQuery};

pub use server::{serve, serve_listener};

/// A transport-independent API response.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Json,
}

impl ApiResponse {
    pub fn ok(body: Json) -> Self {
        ApiResponse { status: 200, body }
    }

    pub fn created(body: Json) -> Self {
        ApiResponse { status: 201, body }
    }

    pub fn no_content() -> Self {
        ApiResponse {
            status: 204,
            body: Json::Null,
        }
    }

    pub fn error(status: u16, code: &str, message: impl Into<String>) -> Self {
        ApiResponse {
            status,
            body: Json::object_from([(
                "error",
                Json::object_from([
                    ("code", Json::from(code)),
                    ("message", Json::from(message.into())),
                ]),
            )]),
        }
    }

    pub fn from_error(error: AppError) -> Self {
        ApiResponse::error(error.kind.http_status(), error.kind.code(), error.message)
    }
}

/// Route one API request. `target` includes the optional query string.
pub fn handle(engine: &AgentEngine, method: &str, target: &str, body: &[u8]) -> ApiResponse {
    match dispatch(engine, &method.to_ascii_uppercase(), target, body) {
        Ok(response) => response,
        Err(error) => ApiResponse::from_error(error),
    }
}

fn dispatch(engine: &AgentEngine, method: &str, target: &str, body: &[u8]) -> Result<ApiResponse> {
    if method == "OPTIONS" {
        return Ok(ApiResponse::no_content());
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    match (method, segments.as_slice()) {
        ("GET", []) | ("GET", ["api"]) => Ok(ApiResponse::ok(Json::object_from([
            ("name", Json::from("Personal Agent System")),
            ("version", Json::from(env!("CARGO_PKG_VERSION"))),
            (
                "endpoints",
                Json::Array(
                    vec![
                        "GET /api/health",
                        "GET /api/tools",
                        "POST /api/tools/execute",
                        "POST /api/chat",
                        "GET|POST /api/conversations",
                        "GET|PUT|DELETE /api/conversations/:id",
                        "GET|POST /api/agents",
                        "GET|PUT|DELETE /api/agents/:id",
                        "GET|PUT /api/profile",
                        "GET|POST /api/memories",
                        "GET|PUT|DELETE /api/memories/:id",
                        "GET|POST /api/tasks",
                        "GET|PUT|DELETE /api/tasks/:id",
                        "POST /api/tasks/:id/complete",
                        "GET /api/knowledge?q=",
                        "GET /api/knowledge/note?id=",
                        "GET /api/events",
                        "GET /api/stats",
                    ]
                    .into_iter()
                    .map(Json::from)
                    .collect(),
                ),
            ),
        ]))),
        ("GET", ["api", "health"]) => Ok(ApiResponse::ok(Json::object_from([
            ("status", Json::from("ok")),
            ("version", Json::from(env!("CARGO_PKG_VERSION"))),
            ("provider", Json::from(&engine.config().provider)),
            ("time", Json::from(agent_core::time::now_rfc3339())),
        ]))),
        ("GET", ["api", "tools"]) => {
            let tools: Vec<Json> = engine
                .registry()
                .specs()
                .iter()
                .map(|spec| spec.to_json())
                .collect();
            Ok(ApiResponse::ok(Json::object_from([(
                "tools",
                Json::Array(tools),
            )])))
        }
        ("POST", ["api", "tools", "execute"]) => {
            let body = object_body(body)?;
            let name = required_str(&body, "name")?;
            let input = body.get("input").cloned().unwrap_or_else(Json::object);
            if input.as_object().is_none() {
                return Err(AppError::invalid("'input' must be a JSON object"));
            }
            let result = engine.execute_tool(name, &input, None, None);
            Ok(ApiResponse::ok(Json::object_from([(
                "result",
                result.to_json(),
            )])))
        }
        ("POST", ["api", "chat"]) => {
            let body = object_body(body)?;
            let message = required_str(&body, "message")?;
            let request = ChatRequest {
                message: message.to_string(),
                conversation_id: optional_nonempty_string(&body, "conversation_id"),
                agent_id: optional_nonempty_string(&body, "agent_id"),
            };
            let response = engine.chat(&request)?;
            Ok(ApiResponse::ok(response.to_json()))
        }
        ("GET", ["api", "conversations"]) => {
            let conversations = engine.db().list_conversations()?;
            let total = conversations.len();
            let summaries: Vec<Json> = conversations
                .iter()
                .map(|conversation| conversation.summary_json())
                .collect();
            Ok(ApiResponse::ok(Json::object_from([
                ("conversations", Json::Array(summaries)),
                ("total", Json::from(total)),
            ])))
        }
        ("POST", ["api", "conversations"]) => {
            let body = optional_object_body(body)?;
            let title = body.get_str("title").unwrap_or("New chat").to_string();
            let agent_id = optional_nonempty_string(&body, "agent_id");
            let conversation = engine.db().create_conversation(title, agent_id)?;
            Ok(ApiResponse::created(Json::object_from([(
                "conversation",
                conversation.to_json(),
            )])))
        }
        ("GET", ["api", "conversations", id]) => {
            let conversation = engine.db().get_conversation(id)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "conversation",
                conversation.to_json(),
            )])))
        }
        ("PUT", ["api", "conversations", id]) | ("PATCH", ["api", "conversations", id]) => {
            let body = object_body(body)?;
            let title = match body.get("title") {
                Some(Json::String(title)) => Some(title.clone()),
                Some(Json::Null) | None => None,
                Some(_) => return Err(AppError::invalid("'title' must be a string")),
            };
            let agent_id = match body.get("agent_id") {
                Some(Json::String(agent)) if !agent.trim().is_empty() => Some(Some(agent.clone())),
                Some(Json::Null) | Some(Json::String(_)) => Some(None),
                None => None,
                Some(_) => return Err(AppError::invalid("'agent_id' must be a string or null")),
            };
            let conversation = engine.db().update_conversation(id, title, agent_id)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "conversation",
                conversation.to_json(),
            )])))
        }
        ("DELETE", ["api", "conversations", id]) => {
            let conversation = engine.db().delete_conversation(id)?;
            Ok(ApiResponse::ok(Json::object_from([
                ("deleted", Json::from(true)),
                ("id", Json::from(&conversation.id)),
            ])))
        }
        ("GET", ["api", "agents"]) => {
            let agents: Vec<Json> = engine
                .db()
                .list_agents()?
                .iter()
                .map(ToJson::to_json)
                .collect();
            Ok(ApiResponse::ok(Json::object_from([(
                "agents",
                Json::Array(agents),
            )])))
        }
        ("POST", ["api", "agents"]) => {
            let body = object_body(body)?;
            let mut agent = AgentDefinition::new("", "Agent", "");
            merge_agent(&mut agent, &body, true)?;
            if agent.id.trim().is_empty() {
                let slug = slugify_id(&agent.name);
                agent.id = if slug.is_empty() {
                    new_id("agent")
                } else {
                    slug
                };
            }
            let agent = engine.db().save_agent(agent)?;
            Ok(ApiResponse::created(Json::object_from([(
                "agent",
                agent.to_json(),
            )])))
        }
        ("GET", ["api", "agents", id]) => {
            let agent = engine.db().get_agent(id)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "agent",
                agent.to_json(),
            )])))
        }
        ("PUT", ["api", "agents", id]) | ("PATCH", ["api", "agents", id]) => {
            let body = object_body(body)?;
            let mut agent = engine.db().get_agent(id)?;
            merge_agent(&mut agent, &body, false)?;
            let agent = engine.db().save_agent(agent)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "agent",
                agent.to_json(),
            )])))
        }
        ("DELETE", ["api", "agents", id]) => {
            let agent = engine.db().delete_agent(id)?;
            Ok(ApiResponse::ok(Json::object_from([
                ("deleted", Json::from(true)),
                ("id", Json::from(&agent.id)),
            ])))
        }
        ("GET", ["api", "profile"]) => Ok(ApiResponse::ok(Json::object_from([(
            "profile",
            engine.db().profile()?.to_json(),
        )]))),
        ("PUT", ["api", "profile"]) | ("PATCH", ["api", "profile"]) => {
            let body = object_body(body)?;
            let mut profile = engine.db().profile()?;
            merge_profile(&mut profile, &body)?;
            if profile.timezone.trim().is_empty() {
                return Err(AppError::invalid("timezone must not be empty"));
            }
            let profile = engine.db().update_profile(profile)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "profile",
                profile.to_json(),
            )])))
        }
        ("GET", ["api", "memories"]) => {
            let include_archived = query_bool(query, "include_archived");
            let q = query_param(query, "q").unwrap_or_default();
            if q.trim().is_empty() {
                let memories: Vec<Json> = engine
                    .db()
                    .list_memories(include_archived)?
                    .iter()
                    .map(ToJson::to_json)
                    .collect();
                Ok(ApiResponse::ok(Json::object_from([(
                    "memories",
                    Json::Array(memories),
                )])))
            } else {
                let limit = query_param(query, "limit")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(10)
                    .clamp(1, 50);
                let hits = engine.db().search_memories(&q, limit)?;
                let memories: Vec<Json> = hits.iter().map(|hit| hit.memory.to_json()).collect();
                let hit_values: Vec<Json> = hits
                    .iter()
                    .map(|hit| {
                        Json::object_from([
                            ("memory", hit.memory.to_json()),
                            ("score", Json::from(hit.score)),
                        ])
                    })
                    .collect();
                Ok(ApiResponse::ok(Json::object_from([
                    ("query", Json::from(q)),
                    ("memories", Json::Array(memories)),
                    ("hits", Json::Array(hit_values)),
                ])))
            }
        }
        ("POST", ["api", "memories"]) => {
            let body = object_body(body)?;
            let content = required_str(&body, "content")?;
            let kind = body
                .get_str("kind")
                .map(|value| value.parse::<MemoryKind>())
                .transpose()?
                .unwrap_or(MemoryKind::Fact);
            let tags = body.get_str_array("tags");
            let importance = body
                .get_i64("importance")
                .map(|value| value.clamp(1, 5) as u8)
                .unwrap_or(3);
            let source = optional_nonempty_string(&body, "source");
            let mut memory = Memory::new(kind, content);
            memory.tags = tags;
            memory.importance = importance;
            memory.source = source;
            let memory = engine.db().save_memory(memory)?;
            Ok(ApiResponse::created(Json::object_from([(
                "memory",
                memory.to_json(),
            )])))
        }
        ("GET", ["api", "memories", id]) => {
            let memory = engine.db().get_memory(id)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "memory",
                memory.to_json(),
            )])))
        }
        ("PUT", ["api", "memories", id]) | ("PATCH", ["api", "memories", id]) => {
            let body = object_body(body)?;
            let mut memory = engine.db().get_memory(id)?;
            merge_memory(&mut memory, &body)?;
            let memory = engine.db().save_memory(memory)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "memory",
                memory.to_json(),
            )])))
        }
        ("DELETE", ["api", "memories", id]) => {
            let memory = engine.db().delete_memory(id)?;
            Ok(ApiResponse::ok(Json::object_from([
                ("deleted", Json::from(true)),
                ("id", Json::from(&memory.id)),
            ])))
        }
        ("GET", ["api", "tasks"]) => {
            let status = match query_param(query, "status") {
                Some(value) if !value.trim().is_empty() && !value.eq_ignore_ascii_case("all") => {
                    Some(value.parse::<TaskStatus>()?)
                }
                _ => None,
            };
            let tasks: Vec<Json> = engine
                .db()
                .list_tasks(status)?
                .iter()
                .map(ToJson::to_json)
                .collect();
            Ok(ApiResponse::ok(Json::object_from([(
                "tasks",
                Json::Array(tasks),
            )])))
        }
        ("POST", ["api", "tasks"]) => {
            let body = object_body(body)?;
            let title = required_str(&body, "title")?;
            let mut task = Task::new(title);
            merge_task(&mut task, &body, true)?;
            let task = engine.db().create_task(task)?;
            Ok(ApiResponse::created(Json::object_from([(
                "task",
                task.to_json(),
            )])))
        }
        ("GET", ["api", "tasks", id]) => {
            let task = engine.db().get_task(id)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "task",
                task.to_json(),
            )])))
        }
        ("PUT", ["api", "tasks", id]) | ("PATCH", ["api", "tasks", id]) => {
            let body = object_body(body)?;
            let mut task = engine.db().get_task(id)?;
            merge_task(&mut task, &body, false)?;
            let task = engine.db().update_task(task)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "task",
                task.to_json(),
            )])))
        }
        ("POST", ["api", "tasks", id, "complete"]) => {
            let task = engine.db().set_task_status(id, TaskStatus::Done)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "task",
                task.to_json(),
            )])))
        }
        ("DELETE", ["api", "tasks", id]) => {
            let task = engine.db().delete_task(id)?;
            Ok(ApiResponse::ok(Json::object_from([
                ("deleted", Json::from(true)),
                ("id", Json::from(&task.id)),
            ])))
        }
        ("GET", ["api", "events"]) => {
            let limit = query_param(query, "limit")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 500);
            let events: Vec<Json> = engine
                .db()
                .list_events(limit)?
                .iter()
                .map(ToJson::to_json)
                .collect();
            Ok(ApiResponse::ok(Json::object_from([(
                "events",
                Json::Array(events),
            )])))
        }
        ("GET", ["api", "stats"]) => Ok(ApiResponse::ok(engine.db().stats()?.to_json())),
        ("GET", ["api", "knowledge"]) => {
            let q = query_param(query, "q").unwrap_or_default();
            if q.trim().is_empty() {
                let notes = engine.knowledge().list_all().map_err(knowledge_error)?;
                let mut summaries: Vec<Json> = notes.iter().map(note_summary_json).collect();
                summaries.sort_by(|a, b| {
                    a.get_str("title")
                        .unwrap_or("")
                        .to_lowercase()
                        .cmp(&b.get_str("title").unwrap_or("").to_lowercase())
                });
                let total = summaries.len();
                Ok(ApiResponse::ok(Json::object_from([
                    ("notes", Json::Array(summaries)),
                    ("total", Json::from(total)),
                ])))
            } else {
                let limit = query_param(query, "limit")
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(20)
                    .clamp(1, 100);
                let results = engine
                    .knowledge()
                    .search_query(&SearchQuery::new(&q).with_limit(limit))
                    .map_err(knowledge_error)?;
                let hits: Vec<Json> = results
                    .hits
                    .iter()
                    .map(|hit| {
                        Json::object_from([
                            ("id", Json::from(hit.id.to_string())),
                            ("title", Json::from(&hit.title)),
                            ("category", Json::from(hit.category.to_string())),
                            ("description", Json::from(&hit.description)),
                            ("tags", Json::from(hit.tags.clone())),
                            ("status", Json::from(hit.status.to_string())),
                            ("score", Json::from(hit.score)),
                            ("snippet", Json::from(&hit.snippet)),
                        ])
                    })
                    .collect();
                Ok(ApiResponse::ok(Json::object_from([
                    ("query", Json::from(q)),
                    ("total", Json::from(results.total)),
                    ("hits", Json::Array(hits)),
                ])))
            }
        }
        ("GET", ["api", "knowledge", "note"]) => {
            let id = query_param(query, "id")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| AppError::invalid("missing query parameter 'id'"))?;
            let note = engine.knowledge().get_str(&id).map_err(knowledge_error)?;
            Ok(ApiResponse::ok(Json::object_from([(
                "note",
                note_json(&note),
            )])))
        }
        ("GET", ["api", "settings"]) => Ok(ApiResponse::ok(Json::object_from([
            ("provider", Json::from(&engine.config().provider)),
            ("model", Json::from(&engine.config().model)),
            ("max_tool_steps", Json::from(engine.config().max_tool_steps)),
            (
                "data_directory",
                Json::from(engine.config().home.display().to_string()),
            ),
            (
                "workspace",
                Json::from(engine.config().workspace.display().to_string()),
            ),
        ]))),
        _ => Err(AppError::not_found(format!("no route for {method} {path}"))),
    }
}

// ---------------------------------------------------------------------------
// Request body helpers
// ---------------------------------------------------------------------------

fn object_body(body: &[u8]) -> Result<Json> {
    let value = parse_body(body)?;
    if value.as_object().is_none() {
        return Err(AppError::invalid("request body must be a JSON object"));
    }
    Ok(value)
}

fn optional_object_body(body: &[u8]) -> Result<Json> {
    if body.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Ok(Json::object());
    }
    object_body(body)
}

fn parse_body(body: &[u8]) -> Result<Json> {
    let text = std::str::from_utf8(body)
        .map_err(|_| AppError::invalid("request body must be valid UTF-8"))?;
    if text.trim().is_empty() {
        return Ok(Json::object());
    }
    Json::parse(text).map_err(|error| AppError::invalid(error.to_string()))
}

fn required_str<'a>(body: &'a Json, key: &str) -> Result<&'a str> {
    body.get_str(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::invalid(format!("missing required field '{key}'")))
}

fn optional_nonempty_string(body: &Json, key: &str) -> Option<String> {
    body.get_str(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn merge_agent(agent: &mut AgentDefinition, body: &Json, creating: bool) -> Result<()> {
    if let Some(value) = body.get("id") {
        match value {
            Json::String(id) => agent.id = id.trim().to_ascii_lowercase(),
            Json::Null if creating => {}
            _ => return Err(AppError::invalid("'id' must be a string")),
        }
    }
    if let Some(value) = body.get("name") {
        agent.name = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'name' must be a string"))?
            .trim()
            .to_string();
    } else if creating {
        return Err(AppError::invalid("missing required field 'name'"));
    }
    if agent.name.trim().is_empty() {
        return Err(AppError::invalid("agent name must not be empty"));
    }
    if let Some(value) = body.get("description") {
        agent.description = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'description' must be a string"))?
            .to_string();
    }
    if let Some(value) = body.get("system_prompt") {
        agent.system_prompt = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'system_prompt' must be a string"))?
            .to_string();
    }
    if let Some(value) = body.get("tools") {
        agent.tools = value
            .as_array()
            .ok_or_else(|| AppError::invalid("'tools' must be an array of strings"))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| AppError::invalid("'tools' must be an array of strings"))
            })
            .collect::<Result<Vec<_>>>()?;
    }
    if let Some(value) = body.get("model") {
        agent.model = match value {
            Json::String(model) if !model.trim().is_empty() => Some(model.clone()),
            Json::Null => None,
            Json::String(_) => None,
            _ => return Err(AppError::invalid("'model' must be a string or null")),
        };
    }
    if let Some(value) = body.get("enabled") {
        agent.enabled = value
            .as_bool()
            .ok_or_else(|| AppError::invalid("'enabled' must be a boolean"))?;
    }
    Ok(())
}

fn merge_profile(profile: &mut Profile, body: &Json) -> Result<()> {
    for (key, target) in [
        ("name", &mut profile.name),
        ("timezone", &mut profile.timezone),
        ("locale", &mut profile.locale),
        ("bio", &mut profile.bio),
    ] {
        if let Some(value) = body.get(key) {
            *target = value
                .as_str()
                .ok_or_else(|| AppError::invalid(format!("'{key}' must be a string")))?
                .trim()
                .to_string();
        }
    }
    merge_optional_string(body, "birth_date", &mut profile.birth_date)?;
    merge_optional_string(body, "birth_time", &mut profile.birth_time)?;
    merge_optional_string(body, "birth_place", &mut profile.birth_place)?;
    merge_optional_number(body, "latitude", &mut profile.latitude)?;
    merge_optional_number(body, "longitude", &mut profile.longitude)?;
    if let Some(value) = body.get("preferences") {
        match value {
            Json::Null => profile.preferences.clear(),
            Json::Object(map) => {
                for (key, value) in map {
                    match value {
                        Json::String(text) => {
                            profile.preferences.insert(key.clone(), text.clone());
                        }
                        Json::Null => {
                            profile.preferences.remove(key);
                        }
                        _ => {
                            return Err(AppError::invalid(
                                "preference values must be strings or null",
                            ))
                        }
                    }
                }
            }
            _ => return Err(AppError::invalid("'preferences' must be an object")),
        }
    }
    Ok(())
}

fn merge_optional_string(body: &Json, key: &str, target: &mut Option<String>) -> Result<()> {
    match body.get(key) {
        None => Ok(()),
        Some(Json::Null) => {
            *target = None;
            Ok(())
        }
        Some(Json::String(value)) => {
            *target = if value.trim().is_empty() {
                None
            } else {
                Some(value.trim().to_string())
            };
            Ok(())
        }
        Some(_) => Err(AppError::invalid(format!(
            "'{key}' must be a string or null"
        ))),
    }
}

fn merge_optional_number(body: &Json, key: &str, target: &mut Option<f64>) -> Result<()> {
    match body.get(key) {
        None => Ok(()),
        Some(Json::Null) => {
            *target = None;
            Ok(())
        }
        Some(Json::Number(value)) => {
            *target = Some(*value);
            Ok(())
        }
        Some(Json::String(text)) if text.trim().is_empty() => {
            *target = None;
            Ok(())
        }
        Some(Json::String(text)) => {
            let value: f64 = text
                .trim()
                .parse()
                .map_err(|_| AppError::invalid(format!("'{key}' must be a number or null")))?;
            *target = Some(value);
            Ok(())
        }
        Some(_) => Err(AppError::invalid(format!(
            "'{key}' must be a number or null"
        ))),
    }
}

fn merge_memory(memory: &mut Memory, body: &Json) -> Result<()> {
    if let Some(value) = body.get("content") {
        memory.content = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'content' must be a string"))?
            .to_string();
    }
    if let Some(value) = body.get("kind") {
        memory.kind = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'kind' must be a string"))?
            .parse()?;
    }
    if let Some(value) = body.get("tags") {
        memory.tags = value
            .as_array()
            .ok_or_else(|| AppError::invalid("'tags' must be an array of strings"))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| AppError::invalid("'tags' must be an array of strings"))
            })
            .collect::<Result<Vec<_>>>()?;
    }
    if let Some(value) = body.get("importance") {
        memory.importance = value
            .as_i64()
            .map(|value| value.clamp(1, 5) as u8)
            .ok_or_else(|| AppError::invalid("'importance' must be a number"))?;
    }
    if let Some(value) = body.get("source") {
        memory.source = match value {
            Json::String(text) if !text.trim().is_empty() => Some(text.clone()),
            Json::Null | Json::String(_) => None,
            _ => return Err(AppError::invalid("'source' must be a string or null")),
        };
    }
    if let Some(value) = body.get("archived") {
        memory.archived = value
            .as_bool()
            .ok_or_else(|| AppError::invalid("'archived' must be a boolean"))?;
    }
    Ok(())
}

fn merge_task(task: &mut Task, body: &Json, creating: bool) -> Result<()> {
    if let Some(value) = body.get("title") {
        task.title = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'title' must be a string"))?
            .trim()
            .to_string();
    } else if creating {
        return Err(AppError::invalid("missing required field 'title'"));
    }
    if task.title.trim().is_empty() {
        return Err(AppError::invalid("task title must not be empty"));
    }
    if let Some(value) = body.get("details") {
        task.details = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'details' must be a string"))?
            .to_string();
    }
    if let Some(value) = body.get("status") {
        task.status = value
            .as_str()
            .ok_or_else(|| AppError::invalid("'status' must be a string"))?
            .parse()?;
    }
    if let Some(value) = body.get("priority") {
        task.priority = value
            .as_i64()
            .map(|value| value.clamp(1, 3) as u8)
            .ok_or_else(|| AppError::invalid("'priority' must be a number"))?;
    }
    if let Some(value) = body.get("tags") {
        task.tags = value
            .as_array()
            .ok_or_else(|| AppError::invalid("'tags' must be an array of strings"))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| AppError::invalid("'tags' must be an array of strings"))
            })
            .collect::<Result<Vec<_>>>()?;
    }
    if let Some(value) = body.get("due") {
        task.due = match value {
            Json::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
            Json::Null | Json::String(_) => None,
            _ => return Err(AppError::invalid("'due' must be a string or null")),
        };
    }
    Ok(())
}

fn slugify_id(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 48 {
            break;
        }
    }
    slug.trim_matches('-').to_string()
}

// ---------------------------------------------------------------------------
// Query-string helpers
// ---------------------------------------------------------------------------

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (name, value) = match pair.split_once('=') {
            Some((name, value)) => (name, value),
            None => (pair, ""),
        };
        if percent_decode(name).eq_ignore_ascii_case(key) {
            return Some(percent_decode(value));
        }
    }
    None
}

fn query_bool(query: &str, key: &str) -> bool {
    query_param(query, key)
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let high = hex_value(bytes[index + 1]);
                let low = hex_value(bytes[index + 2]);
                match (high, low) {
                    (Some(high), Some(low)) => {
                        out.push(high * 16 + low);
                        index += 3;
                    }
                    _ => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn knowledge_error(error: KnowledgeError) -> AppError {
    match error {
        KnowledgeError::NotFound(id) => {
            AppError::not_found(format!("knowledge note not found: {id}"))
        }
        KnowledgeError::AlreadyExists(id) => {
            AppError::conflict(format!("knowledge note already exists: {id}"))
        }
        KnowledgeError::InvalidSlug(message) => AppError::invalid(message),
        other => AppError::storage(other.to_string()),
    }
}

fn note_summary_json(note: &NoteSummary) -> Json {
    Json::object_from([
        ("id", Json::from(note.id.to_string())),
        ("title", Json::from(&note.title)),
        ("category", Json::from(note.id.category.to_string())),
        ("description", Json::from(&note.description)),
        ("tags", Json::from(note.tags.clone())),
        ("status", Json::from(note.status.to_string())),
        ("version", Json::from(&note.version)),
        ("updated", Json::from(&note.updated)),
        ("chars", Json::from(note.chars)),
        ("headings", Json::from(note.headings)),
    ])
}

fn note_json(note: &Note) -> Json {
    Json::object_from([
        ("id", Json::from(note.id().to_string())),
        ("title", Json::from(note.title())),
        ("category", Json::from(note.category.to_string())),
        ("slug", Json::from(&note.slug)),
        ("description", Json::from(&note.frontmatter.description)),
        ("tags", Json::from(note.tags())),
        ("status", Json::from(note.frontmatter.status.to_string())),
        ("body", Json::from(&note.body)),
        (
            "path",
            Json::from(
                note.path
                    .as_ref()
                    .map(|path| path.to_string_lossy().to_string()),
            ),
        ),
    ])
}

/// Read a JSON body as a map, useful to callers that want a descriptor.
pub fn summary() -> BTreeMap<&'static str, &'static str> {
    let mut map = BTreeMap::new();
    map.insert("name", "Personal Agent System API");
    map.insert("version", env!("CARGO_PKG_VERSION"));
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::AppConfig;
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
                "api-{label}-{}-{}-{}",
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

    fn test_engine(label: &str) -> (AgentEngine, TestHome) {
        let home = TestHome::new(label);
        let engine = AgentEngine::open(
            AppConfig::default()
                .with_home(home.path.clone())
                .with_provider("local"),
        )
        .unwrap();
        (engine, home)
    }

    fn call(engine: &AgentEngine, method: &str, target: &str, body: &str) -> ApiResponse {
        handle(engine, method, target, body.as_bytes())
    }

    fn parse(response: &ApiResponse) -> Json {
        response.body.clone()
    }

    #[test]
    fn health_and_tools_endpoints() {
        let (engine, _home) = test_engine("health");
        let health = call(&engine, "GET", "/api/health", "");
        assert_eq!(health.status, 200);
        assert_eq!(parse(&health).get_str("status"), Some("ok"));
        let tools = call(&engine, "GET", "/api/tools", "");
        assert_eq!(tools.status, 200);
        assert_eq!(
            parse(&tools).get_array("tools").map(|items| items.len()),
            Some(agent_core::model::TOOL_NAMES.len())
        );
        let tool_values = parse(&tools);
        let tool_list = tool_values.get_array("tools").unwrap();
        assert!(tool_list
            .iter()
            .all(|tool| tool.get_str("category").is_some()));
        assert!(tool_list.iter().any(|tool| {
            tool.get_str("name") == Some("shell") && tool.get_str("category") == Some("Commands")
        }));
        let response = call(
            &engine,
            "POST",
            "/api/tools/execute",
            r#"{"name":"calculator","input":{"query":"6*7"}}"#,
        );
        assert_eq!(response.status, 200);
        assert!(parse(&response)
            .get("result")
            .and_then(|result| result.get_str("content"))
            .unwrap()
            .contains("42"));

        let notes = call(&engine, "GET", "/api/knowledge", "");
        assert_eq!(notes.status, 200);
        assert_eq!(parse(&notes).get_usize("total"), Some(9));
        let search = call(&engine, "GET", "/api/knowledge?q=research", "");
        assert_eq!(search.status, 200);
        assert!(parse(&search)
            .get_array("hits")
            .map(|hits| !hits.is_empty())
            .unwrap_or(false));
        let note = call(
            &engine,
            "GET",
            "/api/knowledge/note?id=prompts%2Fdeep-research-analyst",
            "",
        );
        assert_eq!(note.status, 200);
        assert!(parse(&note)
            .get("note")
            .and_then(|note| note.get_str("body"))
            .map(|body| !body.is_empty())
            .unwrap_or(false));
    }

    #[test]
    fn chat_creates_conversation_and_lists_it() {
        let (engine, _home) = test_engine("chat");
        let response = call(&engine, "POST", "/api/chat", r#"{"message":"1/3 + 1/4"}"#);
        assert_eq!(response.status, 200);
        let body = parse(&response);
        let conversation_id = body.get_str("conversation_id").unwrap().to_string();
        let message = body.get("message").unwrap();
        assert!(message.get_str("content").unwrap().contains("7/12"));
        assert_eq!(
            body.get_array("tool_trace").map(|items| items.len()),
            Some(1)
        );

        let conversation = call(
            &engine,
            "GET",
            &format!("/api/conversations/{conversation_id}"),
            "",
        );
        assert_eq!(conversation.status, 200);
        assert_eq!(
            parse(&conversation)
                .get("conversation")
                .and_then(|value| value.get_array("messages"))
                .map(|messages| messages.len()),
            Some(2)
        );
        let list = call(&engine, "GET", "/api/conversations", "");
        assert_eq!(
            parse(&list)
                .get_array("conversations")
                .map(|items| items.len()),
            Some(1)
        );

        let follow_up = call(
            &engine,
            "POST",
            "/api/chat",
            &format!(
                r#"{{"message":"remember that I like tea","conversation_id":"{conversation_id}"}}"#
            ),
        );
        assert_eq!(follow_up.status, 200);
        assert_eq!(
            engine
                .db()
                .get_conversation(&conversation_id)
                .unwrap()
                .messages
                .len(),
            4
        );
    }

    #[test]
    fn tasks_memories_profile_and_agents_crud() {
        let (engine, _home) = test_engine("crud");
        let created = call(
            &engine,
            "POST",
            "/api/tasks",
            r#"{"title":"Ship API","priority":3,"due":"2026-12-31","tags":["work"]}"#,
        );
        assert_eq!(created.status, 201);
        let task = parse(&created).get("task").unwrap().clone();
        let task_id = task.get_str("id").unwrap().to_string();
        let completed = call(
            &engine,
            "POST",
            &format!("/api/tasks/{task_id}/complete"),
            "",
        );
        assert_eq!(
            parse(&completed)
                .get("task")
                .and_then(|task| task.get_str("status")),
            Some("done")
        );
        let task_list = call(&engine, "GET", "/api/tasks?status=done", "");
        assert_eq!(
            parse(&task_list)
                .get_array("tasks")
                .map(|items| items.len()),
            Some(1)
        );
        assert_eq!(
            call(&engine, "DELETE", &format!("/api/tasks/{task_id}"), "").status,
            200
        );

        let memory = call(
            &engine,
            "POST",
            "/api/memories",
            r#"{"content":"I prefer concise answers","kind":"preference","importance":5}"#,
        );
        assert_eq!(memory.status, 201);
        let search = call(&engine, "GET", "/api/memories?q=concise", "");
        assert_eq!(
            parse(&search)
                .get_array("memories")
                .map(|items| items.len()),
            Some(1)
        );
        let memory_id = parse(&memory)
            .get("memory")
            .and_then(|memory| memory.get_str("id"))
            .unwrap()
            .to_string();
        let updated = call(
            &engine,
            "PUT",
            &format!("/api/memories/{memory_id}"),
            r#"{"content":"I prefer short answers","archived":true}"#,
        );
        assert_eq!(updated.status, 200);
        assert_eq!(engine.db().get_memory(&memory_id).unwrap().archived, true);

        let profile = call(
            &engine,
            "PUT",
            "/api/profile",
            r#"{"name":"Non","timezone":"+07:00","birth_date":"1992-08-08","birth_time":"16:49","latitude":6.5411,"longitude":101.2804,"preferences":{"tone":"concise"}}"#,
        );
        assert_eq!(profile.status, 200);
        assert_eq!(
            parse(&profile)
                .get("profile")
                .and_then(|profile| profile.get_str("name")),
            Some("Non")
        );
        let profile = call(&engine, "GET", "/api/profile", "");
        assert_eq!(
            parse(&profile)
                .get("profile")
                .and_then(|profile| profile.get_str("birth_time")),
            Some("16:49")
        );

        let agent = call(
            &engine,
            "POST",
            "/api/agents",
            r#"{"name":"Coach","description":"helps plan","tools":["tasks","memory_search"]}"#,
        );
        assert_eq!(agent.status, 201);
        let agent_body = parse(&agent);
        let agent_id = agent_body
            .get("agent")
            .and_then(|agent| agent.get_str("id"))
            .unwrap()
            .to_string();
        assert_eq!(agent_id, "coach");
        let delete = call(&engine, "DELETE", &format!("/api/agents/{agent_id}"), "");
        assert_eq!(delete.status, 200);
        assert_eq!(
            call(&engine, "DELETE", "/api/agents/personal-assistant", "").status,
            409
        );
    }

    #[test]
    fn validation_and_not_found_errors() {
        let (engine, _home) = test_engine("errors");
        let not_found = call(&engine, "GET", "/api/conversations/missing", "");
        assert_eq!(not_found.status, 404);
        assert_eq!(
            parse(&not_found)
                .get("error")
                .and_then(|error| error.get_str("code")),
            Some("not_found")
        );
        let invalid_json = handle(&engine, "POST", "/api/chat", b"{not json");
        assert_eq!(invalid_json.status, 400);
        let missing = call(&engine, "POST", "/api/chat", "{}");
        assert_eq!(missing.status, 400);
        let bad_route = call(&engine, "GET", "/api/nope", "");
        assert_eq!(bad_route.status, 404);
    }
}
