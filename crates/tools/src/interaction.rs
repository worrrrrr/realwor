//! Interaction tools: asking the user structured questions and loading skills
//! from the local Second Brain.

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};
use knowledge::{Category, KnowledgeError, SearchQuery};

use crate::{optional_str, Outcome, ToolContext};

pub(crate) fn question(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let raw_questions = if let Some(value) = input.get("questions") {
        let items = value
            .as_array()
            .ok_or_else(|| AppError::invalid("'questions' must be an array"))?;
        items.to_vec()
    } else if let Some(text) = input.get_str("question") {
        vec![Json::object_from([
            ("id", Json::from("q1")),
            ("question", Json::from(text)),
        ])]
    } else {
        return Err(AppError::invalid(
            "provide 'questions' (an array) or 'question' (a string)",
        ));
    };
    if raw_questions.is_empty() {
        return Err(AppError::invalid("at least one question is required"));
    }
    if raw_questions.len() > 10 {
        return Err(AppError::invalid("at most 10 questions are allowed"));
    }
    let mut normalized = Vec::new();
    let mut lines = vec![
        "Questions for the user. Ask these questions and wait for the reply before continuing:"
            .to_string(),
    ];
    for (index, raw) in raw_questions.iter().enumerate() {
        let question = raw
            .get_str("question")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::invalid(format!("question {} needs text", index + 1)))?;
        let id = raw
            .get_str("id")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("q{}", index + 1));
        let header = raw
            .get_str("header")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let multi_select = raw.get_bool("multi_select").unwrap_or(false);
        let options = raw
            .get_array("options")
            .map(|items| {
                items
                    .iter()
                    .map(|option| {
                        let label = option
                            .get_str("label")
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .ok_or_else(|| {
                                AppError::invalid("each option needs a non-empty label")
                            })?;
                        Ok(Json::object_from([
                            ("label", Json::from(label)),
                            ("description", Json::from(option.get_str("description"))),
                        ]))
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        let options: Vec<Json> = options;
        let mut preview = Vec::new();
        for (option_index, option) in options.iter().enumerate() {
            let label = option.get_str("label").unwrap_or("");
            match option.get_str("description") {
                Some(description) if !description.is_empty() => {
                    preview.push(format!(
                        "   {}. {} — {}",
                        option_index + 1,
                        label,
                        description
                    ));
                }
                _ => preview.push(format!("   {}. {}", option_index + 1, label)),
            }
        }
        lines.push(String::new());
        if let Some(header) = &header {
            lines.push(format!("{}. [{}] {}", index + 1, header, question));
        } else {
            lines.push(format!("{}. {}", index + 1, question));
        }
        if multi_select {
            lines.push("   (multiple selections allowed)".to_string());
        }
        lines.extend(preview);
        normalized.push(Json::object_from([
            ("id", Json::from(&id)),
            ("question", Json::from(question)),
            ("header", Json::from(&header)),
            ("options", Json::Array(options)),
            ("multi_select", Json::from(multi_select)),
        ]));
    }
    let data = Json::object_from([
        ("status", Json::from("awaiting_user_reply")),
        ("questions", Json::Array(normalized)),
    ]);
    let _ = context.db.log_event(
        "question",
        truncate_chars(&lines.join(" "), 160),
        "tool",
        data.clone(),
    );
    Ok(Outcome::new(lines.join("\n"), data))
}

pub(crate) fn skill(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let kb = context
        .knowledge
        .ok_or_else(|| AppError::tool("knowledge base is not available"))?;
    let requested_action = optional_str(input, "action").map(|value| value.to_ascii_lowercase());
    let name = optional_str(input, "name").or_else(|| optional_str(input, "id"));
    let action = requested_action.unwrap_or_else(|| {
        if name.is_some() {
            "load".to_string()
        } else {
            "list".to_string()
        }
    });
    match action.as_str() {
        "list" => {
            let mut skills = kb.list(Category::Skill).map_err(knowledge_error)?;
            skills.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
            let data_skills: Vec<Json> = skills
                .iter()
                .map(|summary| {
                    Json::object_from([
                        ("id", Json::from(summary.id.to_string())),
                        ("title", Json::from(&summary.title)),
                        ("description", Json::from(&summary.description)),
                        ("tags", Json::from(summary.tags.clone())),
                        ("status", Json::from(summary.status.to_string())),
                    ])
                })
                .collect();
            let mut content = String::new();
            if skills.is_empty() {
                content.push_str("No skills are installed in the knowledge base.");
            } else {
                content.push_str(&format!("Available skills ({}):", skills.len()));
                for skill in &skills {
                    content.push_str(&format!(
                        "\n- {} — {}{}",
                        skill.id,
                        skill.title,
                        skill
                            .description
                            .as_deref()
                            .map(|description| format!(": {}", truncate_chars(description, 140)))
                            .unwrap_or_default()
                    ));
                }
            }
            Ok(Outcome::new(
                content,
                Json::object_from([("skills", Json::Array(data_skills))]),
            ))
        }
        "load" | "get" => {
            let requested =
                name.ok_or_else(|| AppError::invalid("skill load requires 'name' or 'id'"))?;
            let summary_list = kb.list(Category::Skill).map_err(knowledge_error)?;
            let slug = if requested.contains('/') {
                None
            } else {
                let lower = requested.to_lowercase();
                let slugified = knowledge::slugify(&requested);
                summary_list
                    .iter()
                    .find(|summary| {
                        summary.id.slug.eq_ignore_ascii_case(&requested)
                            || summary.title.eq_ignore_ascii_case(&requested)
                            || summary.id.slug == slugified
                            || summary.title.to_lowercase() == lower
                    })
                    .map(|summary| summary.id.slug.clone())
            };
            let note = if let Some(slug) = slug {
                kb.get(Category::Skill, &slug)
            } else {
                kb.get_str(&requested)
            }
            .map_err(|error| match error {
                KnowledgeError::NotFound(_) => AppError::not_found(format!(
                    "skill '{requested}' was not found; use the skill tool with action 'list'"
                )),
                other => knowledge_error(other),
            })?;
            if note.category != Category::Skill {
                return Err(AppError::invalid(format!(
                    "'{requested}' is a {} note, not a skill",
                    note.category
                )));
            }
            let body = if note.body.chars().count() > 24_000 {
                format!(
                    "{}\n\n… (skill body truncated at 24,000 characters)",
                    truncate_chars(&note.body, 24_000)
                )
            } else {
                note.body.clone()
            };
            let mut content = String::new();
            content.push_str(&format!("# {}\n", note.title()));
            content.push_str(&format!("id: {}\n", note.id()));
            if let Some(description) = &note.frontmatter.description {
                content.push_str(&format!("description: {description}\n"));
            }
            let tags = note.tags();
            if !tags.is_empty() {
                content.push_str(&format!("tags: {}\n", tags.join(", ")));
            }
            content.push('\n');
            content.push_str(&body);
            Ok(Outcome::new(
                content,
                Json::object_from([
                    ("id", Json::from(note.id().to_string())),
                    ("title", Json::from(note.title())),
                    ("description", Json::from(&note.frontmatter.description)),
                    ("tags", Json::from(tags)),
                    ("body", Json::from(body)),
                ]),
            ))
        }
        "search" => {
            let query = optional_str(input, "query")
                .or_else(|| optional_str(input, "name"))
                .ok_or_else(|| AppError::invalid("skill search requires 'query'"))?;
            let limit = input
                .get_i64("limit")
                .map(|value| value.clamp(1, 50) as usize)
                .unwrap_or(10);
            let parsed = SearchQuery::new(format!("category:skill {query}")).with_limit(limit);
            let results = kb.search_query(&parsed).map_err(knowledge_error)?;
            let mut lines = Vec::new();
            if results.hits.is_empty() {
                lines.push(format!("No skills matched '{query}'."));
            } else {
                lines.push(format!("{} skill(s) matched:", results.hits.len()));
                for hit in &results.hits {
                    lines.push(format!("- [{}] {} ({:.2})", hit.id, hit.title, hit.score));
                    if !hit.snippet.is_empty() {
                        lines.push(format!("  {}", truncate_chars(&hit.snippet, 220)));
                    }
                }
            }
            let data_hits: Vec<Json> = results
                .hits
                .iter()
                .map(|hit| {
                    Json::object_from([
                        ("id", Json::from(hit.id.to_string())),
                        ("title", Json::from(&hit.title)),
                        ("description", Json::from(&hit.description)),
                        ("score", Json::from(hit.score)),
                        ("snippet", Json::from(&hit.snippet)),
                    ])
                })
                .collect();
            Ok(Outcome::new(
                lines.join("\n"),
                Json::object_from([
                    ("query", Json::from(query)),
                    ("hits", Json::Array(data_hits)),
                ]),
            ))
        }
        other => Err(AppError::invalid(format!(
            "unknown skill action '{other}' (use list, load, get or search)"
        ))),
    }
}

fn knowledge_error(error: KnowledgeError) -> AppError {
    match error {
        KnowledgeError::NotFound(message) => {
            AppError::not_found(format!("knowledge note not found: {message}"))
        }
        KnowledgeError::AlreadyExists(message) => {
            AppError::conflict(format!("knowledge note already exists: {message}"))
        }
        KnowledgeError::InvalidSlug(message) => AppError::invalid(message),
        other => AppError::storage(other.to_string()),
    }
}
