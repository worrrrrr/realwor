use agent_core::json::Json;
use agent_core::model::{Memory, MemoryKind, Task, TaskStatus, ToJson};
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};
use knowledge::SearchQuery;

use crate::{optional_str, required_str, timezone_offset_minutes, Outcome, ToolContext};

const DEFAULT_SEARCH_LIMIT: usize = 5;

fn clamp_limit(input: &Json, key: &str, default: usize, max: usize) -> usize {
    input
        .get_i64(key)
        .map(|value| value.max(1) as usize)
        .unwrap_or(default)
        .min(max)
}

pub(crate) fn calculator(input: &Json) -> Result<Outcome> {
    let query = required_str(input, "query")?;
    let result = calc::calculate(query)
        .map_err(|error| AppError::tool(format!("calculation failed: {error}")))?;
    let data = Json::object_from([
        ("kind", Json::from(&result.kind)),
        ("interpreted", Json::from(&result.interpreted)),
        ("answer", Json::from(result.answer.clone())),
        ("steps", Json::from(result.steps.clone())),
        ("notes", Json::from(result.notes.clone())),
    ]);
    Ok(Outcome::new(result.render(), data))
}

pub(crate) fn knowledge_search(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let kb = context
        .knowledge
        .ok_or_else(|| AppError::tool("knowledge base is not available"))?;
    let query = required_str(input, "query")?;
    let limit = clamp_limit(input, "limit", DEFAULT_SEARCH_LIMIT, 20);
    let parsed = SearchQuery::new(query).with_limit(limit);
    let results = kb
        .search_query(&parsed)
        .map_err(|error| AppError::tool(format!("knowledge search failed: {error}")))?;

    let mut lines = Vec::new();
    if results.hits.is_empty() {
        lines.push(format!("No knowledge notes matched '{query}'."));
    } else {
        lines.push(format!(
            "{} matching note(s), showing {}:",
            results.total,
            results.hits.len()
        ));
        for hit in &results.hits {
            lines.push(format!(
                "- [{}] {} (category: {}, status: {}, score {:.2})",
                hit.id, hit.title, hit.category, hit.status, hit.score
            ));
            if let Some(description) = &hit.description {
                lines.push(format!("  {description}"));
            }
            if !hit.snippet.is_empty() {
                lines.push(format!("  > {}", hit.snippet));
            }
        }
    }
    let data = Json::object_from([
        ("total", Json::from(results.total)),
        (
            "hits",
            Json::Array(
                results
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
                    .collect(),
            ),
        ),
    ]);
    Ok(Outcome::new(lines.join("\n"), data))
}

pub(crate) fn knowledge_get(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let kb = context
        .knowledge
        .ok_or_else(|| AppError::tool("knowledge base is not available"))?;
    let id = required_str(input, "id")?;
    let note = kb.get_str(id).map_err(|error| {
        AppError::tool(format!("knowledge note '{id}' could not be read: {error}"))
    })?;
    let tags = note.tags();
    let mut content = String::new();
    content.push_str(&format!("# {}\n", note.title()));
    content.push_str(&format!("id: {}\n", note.id()));
    content.push_str(&format!("category: {}\n", note.category));
    if let Some(description) = &note.frontmatter.description {
        content.push_str(&format!("description: {description}\n"));
    }
    if !tags.is_empty() {
        content.push_str(&format!("tags: {}\n", tags.join(", ")));
    }
    content.push_str("\n");
    content.push_str(&truncate_chars(&note.body, 8000));

    let data = Json::object_from([
        ("id", Json::from(note.id().to_string())),
        ("title", Json::from(note.title())),
        ("category", Json::from(note.category.to_string())),
        ("slug", Json::from(&note.slug)),
        ("description", Json::from(&note.frontmatter.description)),
        ("tags", Json::from(tags)),
        ("status", Json::from(note.frontmatter.status.to_string())),
        (
            "path",
            Json::from(
                note.path
                    .as_ref()
                    .map(|path| path.to_string_lossy().to_string()),
            ),
        ),
        ("body", Json::from(truncate_chars(&note.body, 20_000))),
    ]);
    Ok(Outcome::new(content, data))
}

pub(crate) fn memory_search(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let query = input.get_str("query").unwrap_or("").trim();
    let limit = clamp_limit(input, "limit", DEFAULT_SEARCH_LIMIT, 20);
    let hits = context.db.search_memories(query, limit)?;
    let ids: Vec<String> = hits.iter().map(|hit| hit.memory.id.clone()).collect();
    if !ids.is_empty() {
        let _ = context.db.touch_memories(&ids);
    }
    let mut lines = Vec::new();
    if hits.is_empty() {
        if query.is_empty() {
            lines.push("No memories saved yet.".to_string());
        } else {
            lines.push(format!("No memories matched '{query}'."));
        }
    } else {
        if query.is_empty() {
            lines.push(format!("{} saved memory(ies):", hits.len()));
        } else {
            lines.push(format!("{} memory(ies) matched:", hits.len()));
        }
        for hit in &hits {
            lines.push(format!(
                "- [{}] ({}, importance {}/5, score {:.2}) {}",
                hit.memory.id,
                hit.memory.kind,
                hit.memory.importance,
                hit.score,
                hit.memory.content
            ));
            if !hit.memory.tags.is_empty() {
                lines.push(format!("  tags: {}", hit.memory.tags.join(", ")));
            }
        }
    }
    let data = Json::Array(
        hits.iter()
            .map(|hit| {
                Json::object_from([
                    ("memory", hit.memory.to_json()),
                    ("score", Json::from(hit.score)),
                ])
            })
            .collect(),
    );
    Ok(Outcome::new(lines.join("\n"), data))
}

pub(crate) fn memory_save(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let content = required_str(input, "content")?;
    if content.chars().count() > 20_000 {
        return Err(AppError::invalid("memory content is too long"));
    }
    let kind = input
        .get_str("kind")
        .map(|value| value.parse::<MemoryKind>())
        .transpose()?
        .unwrap_or(MemoryKind::Fact);
    let tags = input.get_str_array("tags");
    let importance = input
        .get_i64("importance")
        .map(|value| value.clamp(1, 5) as u8)
        .unwrap_or(3);
    let source = optional_str(input, "source").or_else(|| Some("agent".to_string()));

    // Avoid duplicate memories for identical content by updating the existing
    // record instead.
    let normalized = content.trim().to_lowercase();
    let existing = context
        .db
        .list_memories(true)?
        .into_iter()
        .find(|memory| memory.content.trim().to_lowercase() == normalized);

    let memory = if let Some(mut memory) = existing {
        memory.importance = memory.importance.max(importance);
        for tag in tags {
            if !memory.tags.iter().any(|existing| existing == &tag) {
                memory.tags.push(tag);
            }
        }
        memory.source = source.or(memory.source);
        if memory.archived {
            memory.archived = false;
        }
        context.db.save_memory(memory)?
    } else {
        let mut memory = Memory::new(kind, content);
        memory.tags = tags;
        memory.importance = importance;
        memory.source = source;
        context.db.save_memory(memory)?
    };

    let data = memory.to_json();
    Ok(Outcome::new(
        format!(
            "Saved memory [{}] ({}, importance {}/5): {}",
            memory.id, memory.kind, memory.importance, memory.content
        ),
        data,
    ))
}

pub(crate) fn tasks(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let action = required_str(input, "action")?.to_ascii_lowercase();
    match action.as_str() {
        "list" => {
            let status = match input.get_str("status") {
                Some(value) if value.eq_ignore_ascii_case("all") => None,
                Some(value) => Some(value.parse::<TaskStatus>()?),
                None => None,
            };
            let tasks = context.db.list_tasks(status)?;
            let data = Json::Array(tasks.iter().map(ToJson::to_json).collect());
            let content = if tasks.is_empty() {
                "No tasks found.".to_string()
            } else {
                let mut lines = vec![format!("{} task(s):", tasks.len())];
                for task in &tasks {
                    lines.push(format_task(task));
                }
                lines.join("\n")
            };
            Ok(Outcome::new(content, data))
        }
        "create" => {
            let title = required_str(input, "title")?;
            let mut task = Task::new(title);
            if let Some(details) = optional_str(input, "details") {
                task.details = details;
            }
            if let Some(status) = input.get_str("status") {
                task.status = status.parse()?;
            }
            if let Some(priority) = input.get_i64("priority") {
                task.priority = priority.clamp(1, 3) as u8;
            }
            task.due = optional_str(input, "due");
            task.tags = input.get_str_array("tags");
            let task = context.db.create_task(task)?;
            Ok(Outcome::new(
                format!("Created task {}: {}", task.id, format_task(&task)),
                task.to_json(),
            ))
        }
        "update" => {
            let id = required_str(input, "id")?;
            let mut task = context.db.get_task(id)?;
            if let Some(title) = optional_str(input, "title") {
                task.title = title;
            }
            if let Some(details) = input.get_str("details") {
                task.details = details.to_string();
            }
            if let Some(status) = input.get_str("status") {
                task.status = status.parse()?;
            }
            if let Some(priority) = input.get_i64("priority") {
                task.priority = priority.clamp(1, 3) as u8;
            }
            if let Some(due) = optional_str(input, "due") {
                task.due = Some(due);
            }
            if input.get("tags").is_some() {
                task.tags = input.get_str_array("tags");
            }
            let task = context.db.update_task(task)?;
            Ok(Outcome::new(
                format!("Updated task {}: {}", task.id, format_task(&task)),
                task.to_json(),
            ))
        }
        "complete" => {
            let id = required_str(input, "id")?;
            let task = context.db.set_task_status(id, TaskStatus::Done)?;
            Ok(Outcome::new(
                format!("Completed task {}: {}", task.id, format_task(&task)),
                task.to_json(),
            ))
        }
        "delete" => {
            let id = required_str(input, "id")?;
            let task = context.db.delete_task(id)?;
            Ok(Outcome::new(
                format!("Deleted task {}: {}", task.id, task.title),
                task.to_json(),
            ))
        }
        other => Err(AppError::invalid(format!(
            "unknown task action '{other}' (use list, create, update, complete or delete)"
        ))),
    }
}

fn format_task(task: &Task) -> String {
    let mut line = format!(
        "- [{}] {} (id: {}, priority {}/3",
        task.status, task.title, task.id, task.priority
    );
    if let Some(due) = &task.due {
        line.push_str(&format!(", due {due}"));
    }
    line.push(')');
    if !task.tags.is_empty() {
        line.push_str(&format!(" tags: {}", task.tags.join(", ")));
    }
    line
}

pub(crate) fn time(context: &ToolContext<'_>) -> Result<Outcome> {
    let profile = context.db.profile().unwrap_or_default();
    let offset = timezone_offset_minutes(&profile.timezone);
    let utc = astro::time::Moment::now_utc();
    let local = offset
        .map(|offset| utc.with_offset_minutes(offset).format_with_offset())
        .unwrap_or_else(|| {
            "unknown (set profile.timezone or use an explicit UTC offset)".to_string()
        });
    let now = agent_core::time::now_rfc3339();
    let content = format!(
        "UTC: {now}\nLocal: {local}\nProfile timezone: {} (fixed-offset mapping; DST is not modelled)",
        profile.timezone
    );
    let data = Json::object_from([
        ("utc", Json::from(now)),
        ("local", Json::from(local)),
        ("timezone", Json::from(&profile.timezone)),
        ("unix_ms", Json::from(agent_core::time::now_unix_millis())),
    ]);
    Ok(Outcome::new(content, data))
}
