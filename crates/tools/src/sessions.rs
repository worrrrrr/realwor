//! Session (conversation) management over the local database.

use agent_core::json::Json;
use agent_core::model::ToJson;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};

use crate::{optional_str, Outcome, ToolContext};

pub(crate) fn sessions(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let action = input
        .get_str("action")
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();
    match action.as_str() {
        "list" | "ls" => {
            let limit = input
                .get_i64("limit")
                .map(|value| value.clamp(1, 100) as usize)
                .unwrap_or(20);
            let conversations = context.db.list_conversations()?;
            let summaries: Vec<Json> = conversations
                .iter()
                .take(limit)
                .map(|conversation| conversation.summary_json())
                .collect();
            let mut content = if conversations.is_empty() {
                "No sessions yet.".to_string()
            } else {
                format!(
                    "Sessions ({}{}):",
                    summaries.len(),
                    if conversations.len() > summaries.len() {
                        format!(" of {}", conversations.len())
                    } else {
                        String::new()
                    }
                )
            };
            for (index, conversation) in conversations.iter().take(limit).enumerate() {
                content.push_str(&format!(
                    "\n{}. [{}] {} — {} message(s), updated {}",
                    index + 1,
                    conversation.id,
                    truncate_chars(&conversation.title, 90),
                    conversation.messages.len(),
                    conversation.updated_at
                ));
            }
            Ok(Outcome::new(
                content,
                Json::object_from([("conversations", Json::Array(summaries))]),
            ))
        }
        "get" | "show" => {
            let id = required_id(input)?;
            let conversation = context.db.get_conversation(id)?;
            let include_messages = input.get_bool("include_messages").unwrap_or(true);
            let message_limit = input
                .get_i64("message_limit")
                .map(|value| value.clamp(1, 100) as usize)
                .unwrap_or(20);
            let mut content = format!(
                "Session {} — {}\ncreated {}\nupdated {}\n{} message(s)\n",
                conversation.id,
                conversation.title,
                conversation.created_at,
                conversation.updated_at,
                conversation.messages.len()
            );
            if include_messages {
                let start = conversation.messages.len().saturating_sub(message_limit);
                for message in &conversation.messages[start..] {
                    content.push_str(&format!(
                        "\n[{}] {}: {}",
                        message.role,
                        message.created_at,
                        truncate_chars(message.content.trim(), 1000)
                    ));
                }
            }
            let data = if include_messages {
                conversation.to_json()
            } else {
                conversation.summary_json()
            };
            Ok(Outcome::new(
                content,
                Json::object_from([("conversation", data)]),
            ))
        }
        "search" | "find" => {
            let query = optional_str(input, "query")
                .or_else(|| optional_str(input, "q"))
                .ok_or_else(|| AppError::invalid("sessions search requires 'query'"))?;
            let needle = query.to_lowercase();
            let limit = input
                .get_i64("limit")
                .map(|value| value.clamp(1, 100) as usize)
                .unwrap_or(20);
            let conversations = context.db.list_conversations()?;
            let mut results = Vec::new();
            for conversation in conversations {
                let title_match = conversation.title.to_lowercase().contains(&needle);
                let matched_messages = conversation
                    .messages
                    .iter()
                    .filter(|message| message.content.to_lowercase().contains(&needle))
                    .count();
                if !title_match && matched_messages == 0 {
                    continue;
                }
                let mut summary = conversation.summary_json();
                summary.set("match_count", Json::from(matched_messages));
                results.push((summary, matched_messages, conversation));
                if results.len() >= limit {
                    break;
                }
            }
            let mut content = if results.is_empty() {
                format!("No sessions matched '{query}'.")
            } else {
                format!("{} session(s) matched '{query}':", results.len())
            };
            for (summary, matched_messages, _) in &results {
                content.push_str(&format!(
                    "\n- [{}] {} — {} message match(es)",
                    summary.get_str("id").unwrap_or("?"),
                    summary.get_str("title").unwrap_or("Untitled"),
                    matched_messages
                ));
            }
            Ok(Outcome::new(
                content,
                Json::object_from([
                    ("query", Json::from(query)),
                    (
                        "results",
                        Json::Array(results.into_iter().map(|(summary, _, _)| summary).collect()),
                    ),
                ]),
            ))
        }
        "create" => {
            let title = input.get_str("title").unwrap_or("New chat").to_string();
            let agent_id = optional_str(input, "agent_id");
            let conversation = context.db.create_conversation(title, agent_id)?;
            let summary = conversation.summary_json();
            Ok(Outcome::new(
                format!(
                    "Created session {} ({})",
                    conversation.id, conversation.title
                ),
                Json::object_from([("conversation", summary)]),
            ))
        }
        "rename" => {
            let id = required_id(input)?;
            let title = optional_str(input, "title")
                .ok_or_else(|| AppError::invalid("sessions rename requires 'title'"))?;
            let conversation = context.db.update_conversation(id, Some(title), None)?;
            let summary = conversation.summary_json();
            Ok(Outcome::new(
                format!(
                    "Renamed session {} to '{}'",
                    conversation.id, conversation.title
                ),
                Json::object_from([("conversation", summary)]),
            ))
        }
        "delete" | "remove" => {
            let id = required_id(input)?;
            if !input.get_bool("confirm").unwrap_or(false) {
                return Err(AppError::invalid(
                    "sessions delete requires confirm: true because it permanently removes the conversation",
                ));
            }
            let conversation = context.db.delete_conversation(id)?;
            Ok(Outcome::new(
                format!(
                    "Deleted session {} ({})",
                    conversation.id, conversation.title
                ),
                Json::object_from([
                    ("deleted", Json::from(true)),
                    ("id", Json::from(&conversation.id)),
                ]),
            ))
        }
        other => Err(AppError::invalid(format!(
            "unknown sessions action '{other}' (use list, get, search, create, rename or delete)"
        ))),
    }
}

fn required_id<'a>(input: &'a Json) -> Result<&'a str> {
    input
        .get_str("id")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| AppError::invalid("missing required field 'id'"))
}
