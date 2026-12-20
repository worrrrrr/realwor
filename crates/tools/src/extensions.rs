//! Extension catalog: native tool groups, the Second Brain asset library and
//! installation of the bundled starter notes.

use std::collections::BTreeMap;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};
use knowledge::{install_defaults, Category, KnowledgeError, SearchQuery};

use crate::{optional_str, Outcome, ToolContext, ToolRegistry, ToolSpec};

pub(crate) fn extensions(
    registry: &ToolRegistry,
    context: &ToolContext<'_>,
    input: &Json,
) -> Result<Outcome> {
    let action = input
        .get_str("action")
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();
    let specs = registry.specs();
    match action.as_str() {
        "list" | "ls" => catalog(context, &specs),
        "tools" => tool_catalog(&specs),
        "search" | "find" => search_assets(context, input),
        "get" | "show" => get_asset(context, input),
        "install_defaults" | "seed" | "install" => seed_defaults(context),
        other => Err(AppError::invalid(format!(
            "unknown extensions action '{other}' (use list, tools, search, get or install_defaults)"
        ))),
    }
}

fn grouped(specs: &[ToolSpec]) -> BTreeMap<String, Vec<&ToolSpec>> {
    let mut groups: BTreeMap<String, Vec<&ToolSpec>> = BTreeMap::new();
    for spec in specs {
        groups
            .entry(crate::specs::category_for(spec.name).to_string())
            .or_default()
            .push(spec);
    }
    groups
}

fn catalog(context: &ToolContext<'_>, specs: &[ToolSpec]) -> Result<Outcome> {
    let groups = grouped(specs);
    let kb = context
        .knowledge
        .ok_or_else(|| AppError::tool("knowledge base is not available"))?;
    let mut knowledge_counts = Vec::new();
    let mut knowledge_total = 0usize;
    let mut lines = vec![format!(
        "Native tool extensions: {} tools in {} categories:",
        specs.len(),
        groups.len()
    )];
    for (category, tools) in &groups {
        lines.push(format!("- {} ({}):", category, tools.len()));
        let names: Vec<&str> = tools.iter().map(|spec| spec.name).collect();
        lines.push(format!("  {}", names.join(", ")));
    }
    let mut knowledge_data = Vec::new();
    for category in Category::ALL {
        let summaries = kb.list(category).map_err(knowledge_error)?;
        knowledge_total += summaries.len();
        knowledge_counts.push(format!("{} {}", category.dir_name(), summaries.len()));
        knowledge_data.push(Json::object_from([
            ("category", Json::from(category.singular())),
            ("notes", Json::from(summaries.len())),
        ]));
    }
    lines.push(format!(
        "\nSecond Brain extensions: {} notes ({}) across prompts, agents, skills and tools.",
        knowledge_total,
        knowledge_counts.join(", ")
    ));
    lines.push(
        "Use action 'tools' for the full tool list, 'search' or 'get' for knowledge assets, and 'install_defaults' to install missing starter notes."
            .to_string(),
    );
    let category_data: Vec<Json> = groups
        .iter()
        .map(|(category, tools)| {
            Json::object_from([
                ("name", Json::from(category)),
                (
                    "tools",
                    Json::from(
                        tools
                            .iter()
                            .map(|tool| Json::from(tool.name))
                            .collect::<Vec<_>>(),
                    ),
                ),
                ("count", Json::from(tools.len())),
            ])
        })
        .collect();
    Ok(Outcome::new(
        lines.join("\n"),
        Json::object_from([
            ("tool_count", Json::from(specs.len())),
            ("tool_categories", Json::Array(category_data)),
            ("knowledge_total", Json::from(knowledge_total)),
            ("knowledge_categories", Json::Array(knowledge_data)),
            (
                "note",
                Json::from(
                    "Third-party executable extensions are not loaded by this version; the catalog covers built-in tools and Second Brain assets.",
                ),
            ),
        ]),
    ))
}

fn tool_catalog(specs: &[ToolSpec]) -> Result<Outcome> {
    let groups = grouped(specs);
    let mut lines = Vec::new();
    let mut data_groups = Vec::new();
    for (category, tools) in &groups {
        lines.push(format!("[{}]", category));
        for tool in tools {
            lines.push(format!(
                "- {}: {}",
                tool.name,
                truncate_chars(tool.description, 220)
            ));
        }
        lines.push(String::new());
        let tool_data: Vec<Json> = tools
            .iter()
            .map(|tool| {
                Json::object_from([
                    ("name", Json::from(tool.name)),
                    ("description", Json::from(tool.description)),
                ])
            })
            .collect();
        data_groups.push(Json::object_from([
            ("name", Json::from(category)),
            ("tools", Json::Array(tool_data)),
        ]));
    }
    Ok(Outcome::new(
        lines.join("\n").trim_end().to_string(),
        Json::object_from([("categories", Json::Array(data_groups))]),
    ))
}

fn knowledge<'a, 'b>(context: &'a ToolContext<'b>) -> Result<&'b knowledge::KnowledgeBase> {
    context
        .knowledge
        .ok_or_else(|| AppError::tool("knowledge base is not available"))
}

fn search_assets(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let kb = knowledge(context)?;
    let query = optional_str(input, "query")
        .or_else(|| optional_str(input, "q"))
        .ok_or_else(|| AppError::invalid("extensions search requires 'query'"))?;
    let limit = input
        .get_i64("limit")
        .map(|value| value.clamp(1, 50) as usize)
        .unwrap_or(10);
    let mut search = SearchQuery::new(&query);
    if let Some(category) = optional_str(input, "category") {
        let category = Category::parse(&category)
            .ok_or_else(|| AppError::invalid(format!("unknown knowledge category '{category}'")))?;
        search.categories = vec![category];
    }
    search.limit = Some(limit);
    let results = kb.search_query(&search).map_err(knowledge_error)?;
    let mut lines = if results.hits.is_empty() {
        vec![format!("No extension assets matched '{query}'.")]
    } else {
        vec![format!(
            "{} extension asset(s) matched:",
            results.hits.len()
        )]
    };
    for hit in &results.hits {
        lines.push(format!(
            "- [{}] {} ({}, score {:.2})",
            hit.id, hit.title, hit.category, hit.score
        ));
        if !hit.snippet.is_empty() {
            lines.push(format!("  {}", truncate_chars(&hit.snippet, 220)));
        }
    }
    let hits: Vec<Json> = results
        .hits
        .iter()
        .map(|hit| {
            Json::object_from([
                ("id", Json::from(hit.id.to_string())),
                ("title", Json::from(&hit.title)),
                ("category", Json::from(hit.category.to_string())),
                ("description", Json::from(&hit.description)),
                ("score", Json::from(hit.score)),
                ("snippet", Json::from(&hit.snippet)),
            ])
        })
        .collect();
    Ok(Outcome::new(
        lines.join("\n"),
        Json::object_from([("query", Json::from(query)), ("hits", Json::Array(hits))]),
    ))
}

fn get_asset(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let kb = knowledge(context)?;
    let id = optional_str(input, "id")
        .or_else(|| optional_str(input, "name"))
        .ok_or_else(|| AppError::invalid("extensions get requires 'id'"))?;
    let note = kb.get_str(&id).map_err(|error| match error {
        KnowledgeError::NotFound(_) => AppError::not_found(format!(
            "extension asset '{id}' was not found; use action 'search' or 'list'"
        )),
        other => knowledge_error(other),
    })?;
    let body = truncate_chars(&note.body, 24_000);
    let mut content = format!(
        "# {}\nid: {}\ncategory: {}\n",
        note.title(),
        note.id(),
        note.category
    );
    if let Some(description) = &note.frontmatter.description {
        content.push_str(&format!("description: {description}\n"));
    }
    content.push('\n');
    content.push_str(&body);
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("id", Json::from(note.id().to_string())),
            ("title", Json::from(note.title())),
            ("category", Json::from(note.category.to_string())),
            ("description", Json::from(&note.frontmatter.description)),
            ("tags", Json::from(note.tags())),
            ("body", Json::from(body)),
        ]),
    ))
}

fn seed_defaults(context: &ToolContext<'_>) -> Result<Outcome> {
    let kb = knowledge(context)?;
    let report = install_defaults(kb, false).map_err(knowledge_error)?;
    let written: Vec<String> = report.written.iter().map(ToString::to_string).collect();
    let skipped: Vec<String> = report.skipped.iter().map(ToString::to_string).collect();
    let content = if written.is_empty() {
        format!("All {} starter notes are already installed.", skipped.len())
    } else {
        format!(
            "Installed {} starter note(s); {} already existed.\n{}",
            written.len(),
            skipped.len(),
            written.join(", ")
        )
    };
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("written", Json::from(written)),
            ("skipped", Json::from(skipped)),
        ]),
    ))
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
