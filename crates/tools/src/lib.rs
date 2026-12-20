//! Tool layer: typed contracts and deterministic implementations for the
//! assistant, Files, Commands, Web, Images, Interaction and Automation groups.

mod astrology;
mod automation;
mod browser;
mod builtins;
mod extensions;
mod files;
mod globmatch;
mod image;
mod interaction;
mod net;
mod patch;
mod process;
mod regexlite;
mod sessions;
mod shell;
mod specs;
mod web;
mod worktree;

use std::path::Path;

use agent_core::json::Json;
use agent_core::Result;
use database::Database;
use knowledge::KnowledgeBase;

pub use browser::find_browser_executable;

/// Request for a delegated subagent task.
#[derive(Debug, Clone)]
pub struct SubagentRequest {
    pub prompt: String,
    pub agent_id: Option<String>,
    pub name: Option<String>,
}

/// Final answer from a delegated subagent.
#[derive(Debug, Clone)]
pub struct SubagentResult {
    pub content: String,
    pub conversation_id: Option<String>,
    pub agent_id: Option<String>,
}

/// Runtime hook implemented by the agent crate so the `subagent` tool can
/// delegate work without introducing a dependency cycle.
pub trait SubagentRunner: Send + Sync {
    fn run(&self, request: &SubagentRequest) -> Result<SubagentResult>;
}

/// Context passed to every tool invocation.
pub struct ToolContext<'a> {
    pub db: &'a Database,
    pub knowledge: Option<&'a KnowledgeBase>,
    /// Directory used for file tools, shell working directories and git.
    pub workspace_root: &'a Path,
    /// Data directory used for temporary files and generated artifacts.
    pub data_dir: &'a Path,
    /// When set, only these tools (and the tools they are allowed to wrap via
    /// `execute`) may run.
    pub allowed_tools: Option<&'a [String]>,
    /// Nesting depth for composite tools such as `execute`.
    pub depth: usize,
    /// Optional subagent bridge supplied by the agent runtime.
    pub subagent: Option<&'a dyn SubagentRunner>,
    /// Current agent definition, used as the default target for `subagent`.
    pub agent_id: Option<&'a str>,
}

impl<'a> ToolContext<'a> {
    pub fn new(
        db: &'a Database,
        knowledge: Option<&'a KnowledgeBase>,
        workspace_root: &'a Path,
        data_dir: &'a Path,
    ) -> Self {
        ToolContext {
            db,
            knowledge,
            workspace_root,
            data_dir,
            allowed_tools: None,
            depth: 0,
            subagent: None,
            agent_id: None,
        }
    }

    pub fn with_allowed_tools(mut self, tools: &'a [String]) -> Self {
        self.allowed_tools = Some(tools);
        self
    }

    pub fn with_subagent(mut self, runner: &'a dyn SubagentRunner) -> Self {
        self.subagent = Some(runner);
        self
    }

    pub fn with_agent(mut self, agent_id: &'a str) -> Self {
        self.agent_id = Some(agent_id);
        self
    }
}

/// Description of a callable tool, suitable for a model's system prompt and
/// for the HTTP `/api/tools` endpoint.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Json,
}

impl ToolSpec {
    pub fn category(&self) -> &'static str {
        specs::category_for(self.name)
    }

    pub fn to_json(&self) -> Json {
        Json::object_from([
            ("name", Json::from(self.name)),
            (
                "category",
                Json::from(crate::specs::category_for(self.name)),
            ),
            ("description", Json::from(self.description)),
            ("parameters", self.parameters.clone()),
        ])
    }
}

/// The result of one tool call. Tool failures are reported as `ok: false`
/// rather than aborting the agent loop.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub name: String,
    pub ok: bool,
    pub content: String,
    pub data: Json,
    pub error: Option<String>,
}

impl ToolResult {
    pub fn success(name: impl Into<String>, content: impl Into<String>, data: Json) -> Self {
        ToolResult {
            name: name.into(),
            ok: true,
            content: content.into(),
            data,
            error: None,
        }
    }

    pub fn failure(name: impl Into<String>, error: impl Into<String>) -> Self {
        let error = error.into();
        ToolResult {
            name: name.into(),
            ok: false,
            content: error.clone(),
            data: Json::Null,
            error: Some(error),
        }
    }

    pub fn to_json(&self) -> Json {
        Json::object_from([
            ("name", Json::from(&self.name)),
            ("ok", Json::from(self.ok)),
            ("content", Json::from(&self.content)),
            ("data", self.data.clone()),
            ("error", Json::from(&self.error)),
        ])
    }
}

/// Internal successful tool outcome before wrapping it into [`ToolResult`].
pub(crate) struct Outcome {
    pub content: String,
    pub data: Json,
}

impl Outcome {
    pub fn new(content: impl Into<String>, data: Json) -> Self {
        Outcome {
            content: content.into(),
            data,
        }
    }
}

/// The built-in tool registry.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToolRegistry;

impl ToolRegistry {
    pub fn new() -> Self {
        ToolRegistry
    }

    /// All tool specifications in a stable order.
    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = vec![
            ToolSpec {
                name: "calculator",
                description: "Exact mathematics and natural-language calculation: arithmetic, algebra, \
solve, simplify, expand, factor, derivative, integral, unit conversion, statistics, number theory, percentages.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([(
                            "query",
                            Json::object_from([
                                ("type", Json::from("string")),
                                (
                                    "description",
                                    Json::from(
                                        "A calculation or math question, e.g. 'solve x^2 - 5x + 6 = 0'",
                                    ),
                                ),
                            ]),
                        )]),
                    ),
                    ("required", Json::from(vec!["query".to_string()])),
                ]),
            },
            ToolSpec {
                name: "astrology",
                description: "Compute astrology charts with the bundled engines. Systems: bazi, vedic, \
western, human_design, or reading (all four plus synthesis). Missing datetime/latitude/longitude \
can be filled from the saved profile. Results are symbolic, not medical/financial/legal advice.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([
                            (
                                "system",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "bazi".to_string(),
                                            "vedic".to_string(),
                                            "western".to_string(),
                                            "human_design".to_string(),
                                            "reading".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "datetime",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "description",
                                        Json::from("Local birth date/time, e.g. '1992-08-08 16:49'"),
                                    ),
                                ]),
                            ),
                            (
                                "tz",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "description",
                                        Json::from("UTC offset or common IANA zone, e.g. '+07:00'"),
                                    ),
                                ]),
                            ),
                            ("latitude", Json::object_from([("type", Json::from("number"))])),
                            (
                                "longitude",
                                Json::object_from([("type", Json::from("number"))]),
                            ),
                            (
                                "gender",
                                Json::object_from([("type", Json::from("string"))]),
                            ),
                            (
                                "houses",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "placidus".to_string(),
                                            "porphyry".to_string(),
                                            "equal".to_string(),
                                            "whole-sign".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "ayanamsa",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "lahiri".to_string(),
                                            "krishnamurti".to_string(),
                                            "raman".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("annual", Json::object_from([("type", Json::from("integer"))])),
                            ("monthly", Json::object_from([("type", Json::from("integer"))])),
                            (
                                "now",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "description",
                                        Json::from("Optional reference time for dashas/luck cycles"),
                                    ),
                                ]),
                            ),
                            (
                                "interpret",
                                Json::object_from([
                                    ("type", Json::from("boolean")),
                                    (
                                        "description",
                                        Json::from("Include rule-based interpretation (default true)"),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            },
            ToolSpec {
                name: "knowledge_search",
                description: "Full-text search over the local Markdown Second Brain (prompts, agents, \
skills, tools). Supports filters such as category:prompt, tag:research, status:active and quoted phrases.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([
                            ("query", Json::object_from([("type", Json::from("string"))])),
                            ("limit", Json::object_from([("type", Json::from("integer"))])),
                        ]),
                    ),
                    ("required", Json::from(vec!["query".to_string()])),
                ]),
            },
            ToolSpec {
                name: "knowledge_get",
                description: "Read one knowledge note by id, for example 'prompts/deep-research-analyst'.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([("id", Json::object_from([("type", Json::from("string"))]))]),
                    ),
                    ("required", Json::from(vec!["id".to_string()])),
                ]),
            },
            ToolSpec {
                name: "memory_search",
                description: "Search the user's persistent long-term memory (facts, preferences, goals, notes). \
Omit the query to list the most important recent memories.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([
                            ("query", Json::object_from([("type", Json::from("string"))])),
                            ("limit", Json::object_from([("type", Json::from("integer"))])),
                        ]),
                    ),
                ]),
            },
            ToolSpec {
                name: "memory_save",
                description: "Save a durable fact, preference, event, goal or note to long-term memory. \
Repeating the same content updates the existing memory instead of duplicating it.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([
                            ("content", Json::object_from([("type", Json::from("string"))])),
                            (
                                "kind",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "fact".to_string(),
                                            "preference".to_string(),
                                            "event".to_string(),
                                            "note".to_string(),
                                            "goal".to_string(),
                                            "profile".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            (
                                "tags",
                                Json::object_from([
                                    ("type", Json::from("array")),
                                    ("items", Json::object_from([("type", Json::from("string"))])),
                                ]),
                            ),
                            (
                                "importance",
                                Json::object_from([("type", Json::from("integer"))]),
                            ),
                        ]),
                    ),
                    ("required", Json::from(vec!["content".to_string()])),
                ]),
            },
            ToolSpec {
                name: "tasks",
                description: "Manage the user's tasks. Actions: list, create, update, complete, delete.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    (
                        "properties",
                        Json::object_from([
                            (
                                "action",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "list".to_string(),
                                            "create".to_string(),
                                            "update".to_string(),
                                            "complete".to_string(),
                                            "delete".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("id", Json::object_from([("type", Json::from("string"))])),
                            ("title", Json::object_from([("type", Json::from("string"))])),
                            ("details", Json::object_from([("type", Json::from("string"))])),
                            (
                                "status",
                                Json::object_from([
                                    ("type", Json::from("string")),
                                    (
                                        "enum",
                                        Json::from(vec![
                                            "todo".to_string(),
                                            "doing".to_string(),
                                            "done".to_string(),
                                            "cancelled".to_string(),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("priority", Json::object_from([("type", Json::from("integer"))])),
                            ("due", Json::object_from([("type", Json::from("string"))])),
                            (
                                "tags",
                                Json::object_from([
                                    ("type", Json::from("array")),
                                    ("items", Json::object_from([("type", Json::from("string"))])),
                                ]),
                            ),
                        ]),
                    ),
                    ("required", Json::from(vec!["action".to_string()])),
                ]),
            },
            ToolSpec {
                name: "time",
                description: "Current UTC date/time and the user's configured timezone.",
                parameters: Json::object_from([
                    ("type", Json::from("object")),
                    ("properties", Json::object_from([] as [(&str, Json); 0])),
                ]),
            },
        ];
        specs.extend(specs::extended());
        specs
    }

    pub fn spec(&self, name: &str) -> Option<ToolSpec> {
        self.specs().into_iter().find(|spec| spec.name == name)
    }

    /// Execute a tool. Unknown tools and invalid input produce a failed
    /// `ToolResult`; the agent loop can decide what to do next.
    pub fn call(&self, context: &ToolContext<'_>, name: &str, input: &Json) -> ToolResult {
        if let Some(allowed) = context.allowed_tools {
            if !allowed.iter().any(|tool| tool == name) {
                return ToolResult::failure(
                    name,
                    format!("tool '{name}' is not enabled for this agent"),
                );
            }
        }
        let outcome: Result<Outcome> = match name {
            "calculator" => builtins::calculator(input),
            "astrology" => astrology::astrology(context, input),
            "knowledge_search" => builtins::knowledge_search(context, input),
            "knowledge_get" => builtins::knowledge_get(context, input),
            "memory_search" => builtins::memory_search(context, input),
            "memory_save" => builtins::memory_save(context, input),
            "tasks" => builtins::tasks(context, input),
            "time" => builtins::time(context),
            "contents" => files::contents(context, input),
            "read" => files::read(context, input),
            "glob" => files::glob(context, input),
            "grep" => files::grep(context, input),
            "edit" => files::edit(context, input),
            "write" => files::write(context, input),
            "patch" => patch::patch(context, input),
            "shell" => shell::shell(context, input),
            "webfetch" => web::webfetch(context, input),
            "websearch" => web::websearch(context, input),
            "image_generate" => image::image_generate(context, input),
            "question" => interaction::question(context, input),
            "skill" => interaction::skill(context, input),
            "subagent" => automation::subagent(context, input),
            "execute" => automation::execute(self, context, input),
            "sessions" => sessions::sessions(context, input),
            "worktrees" => worktree::worktrees(context, input),
            "browser" => browser::browser(context, input),
            "extensions" => extensions::extensions(self, context, input),
            other => Err(agent_core::AppError::tool(format!(
                "unknown tool '{other}'"
            ))),
        };
        match outcome {
            Ok(outcome) => ToolResult::success(name, outcome.content, outcome.data),
            Err(error) => ToolResult::failure(name, error.message),
        }
    }
}

// Shared input helpers for the tool modules.
pub(crate) fn required_str<'a>(input: &'a Json, key: &str) -> Result<&'a str> {
    input
        .get_str(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| agent_core::AppError::invalid(format!("missing required field '{key}'")))
}

pub(crate) fn optional_str(input: &Json, key: &str) -> Option<String> {
    input
        .get_str(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Resolve a fixed UTC offset from either a numeric UTC offset (`+07:00`,
/// `Z`, `UTC+7`) or a small set of common IANA zone names. This project has no
/// timezone database, so DST is intentionally not modelled; callers should
/// pass an explicit offset for historical dates.
pub(crate) fn timezone_offset_minutes(zone: &str) -> Option<i32> {
    if let Ok(offset) = astro::time::parse_offset(zone) {
        return Some(offset);
    }
    let key = zone.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let offset = match key.as_str() {
        "asia/bangkok" | "asia/phnom_penh" | "asia/vientiane" | "asia/jakarta"
        | "asia/ho_chi_minh" | "asia/saigon" | "indochina" => 7 * 60,
        "asia/singapore" | "asia/kuala_lumpur" | "asia/manila" | "asia/hong_kong"
        | "asia/shanghai" | "asia/taipei" | "asia/perth" => 8 * 60,
        "asia/tokyo" | "asia/seoul" | "asia/pyongyang" => 9 * 60,
        "asia/kolkata" | "asia/calcutta" | "asia/colombo" => 330,
        "asia/kathmandu" => 345,
        "asia/dubai" | "asia/muscat" => 4 * 60,
        "asia/tehran" => 210,
        "asia/riyadh" | "asia/baghdad" | "asia/kuwait" | "asia/qatar" => 3 * 60,
        "asia/jerusalem" => 2 * 60,
        "europe/istanbul" | "europe/moscow" | "europe/athens" | "europe/helsinki"
        | "europe/kyiv" | "europe/bucharest" => 2 * 60,
        "europe/berlin" | "europe/paris" | "europe/madrid" | "europe/rome" | "europe/amsterdam"
        | "europe/brussels" | "europe/vienna" | "europe/prague" | "europe/warsaw"
        | "europe/stockholm" | "europe/oslo" | "europe/copenhagen" => 60,
        "europe/london" | "europe/dublin" | "europe/lisbon" => 0,
        "america/new_york" | "america/toronto" | "america/miami" => -5 * 60,
        "america/chicago" | "america/mexico_city" => -6 * 60,
        "america/denver" => -7 * 60,
        "america/los_angeles" | "america/vancouver" | "america/seattle" => -8 * 60,
        "america/sao_paulo" | "america/argentina/buenos_aires" => -3 * 60,
        "australia/sydney" | "australia/melbourne" | "australia/brisbane" => 10 * 60,
        "australia/adelaide" => 9 * 60 + 30,
        "australia/perth" => 8 * 60,
        "pacific/auckland" => 12 * 60,
        _ => return None,
    };
    Some(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_cover_all_core_tools() {
        let registry = ToolRegistry::new();
        let specs = registry.specs();
        assert_eq!(specs.len(), agent_core::model::TOOL_NAMES.len());
        for name in agent_core::model::TOOL_NAMES {
            assert!(registry.spec(name).is_some(), "missing spec {name}");
        }
        assert!(registry
            .spec("calculator")
            .unwrap()
            .parameters
            .get("properties")
            .is_some());
    }

    #[test]
    fn resolves_numeric_and_named_timezones() {
        assert_eq!(timezone_offset_minutes("+07:00"), Some(420));
        assert_eq!(timezone_offset_minutes("Asia/Bangkok"), Some(420));
        assert_eq!(timezone_offset_minutes("UTC"), Some(0));
        assert_eq!(timezone_offset_minutes("America/New_York"), Some(-300));
        assert_eq!(timezone_offset_minutes("Mars/Olympus"), None);
    }

    #[test]
    fn extended_specs_are_grouped_into_the_requested_categories() {
        let registry = ToolRegistry::new();
        let specs = registry.specs();
        let categories: std::collections::BTreeSet<&str> = specs
            .iter()
            .map(|spec| specs::category_for(spec.name))
            .collect();
        for category in [
            "Core",
            "Files",
            "Commands",
            "Web",
            "Images",
            "Interaction",
            "Automation",
        ] {
            assert!(categories.contains(category), "missing category {category}");
        }
        let file_tools = specs
            .iter()
            .filter(|spec| specs::category_for(spec.name) == "Files")
            .count();
        assert_eq!(file_tools, 7);
        for name in [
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
        ] {
            assert!(registry.spec(name).is_some(), "missing spec {name}");
        }
    }
}
