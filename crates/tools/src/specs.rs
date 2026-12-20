//! Tool specifications for the extended Files, Commands, Web, Images,
//! Interaction and Automation groups.

use agent_core::json::Json;

use crate::ToolSpec;

pub(crate) fn category_for(name: &str) -> &'static str {
    match name {
        "calculator" | "astrology" | "knowledge_search" | "knowledge_get" | "memory_search"
        | "memory_save" | "tasks" | "time" => "Core",
        "contents" | "read" | "glob" | "grep" | "edit" | "write" | "patch" => "Files",
        "shell" => "Commands",
        "webfetch" | "websearch" => "Web",
        "image_generate" => "Images",
        "question" | "skill" => "Interaction",
        "subagent" | "execute" | "sessions" | "worktrees" | "browser" | "extensions" => {
            "Automation"
        }
        _ => "Other",
    }
}

fn string_prop(description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("string")),
        ("description", Json::from(description)),
    ])
}

fn integer_prop(description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("integer")),
        ("description", Json::from(description)),
    ])
}

fn boolean_prop(description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("boolean")),
        ("description", Json::from(description)),
    ])
}

fn array_prop(item_type: &str, description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("array")),
        ("description", Json::from(description)),
        (
            "items",
            Json::object_from([("type", Json::from(item_type))]),
        ),
    ])
}

fn enum_prop(values: &[&str], description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("string")),
        ("description", Json::from(description)),
        (
            "enum",
            Json::Array(values.iter().map(|value| Json::from(*value)).collect()),
        ),
    ])
}

fn object_prop(description: &str) -> Json {
    Json::object_from([
        ("type", Json::from("object")),
        ("description", Json::from(description)),
        ("additionalProperties", Json::from(true)),
    ])
}

fn schema(properties: &[(&str, Json)], required: &[&str]) -> Json {
    let properties: Vec<(String, Json)> = properties
        .iter()
        .map(|(key, value)| ((*key).to_string(), value.clone()))
        .collect();
    let required: Vec<Json> = required.iter().map(|key| Json::from(*key)).collect();
    Json::object_from([
        ("type", Json::from("object")),
        ("properties", Json::object_from(properties)),
        ("required", Json::Array(required)),
    ])
}

fn spec(
    name: &'static str,
    description: &'static str,
    properties: &[(&str, Json)],
    required: &[&str],
) -> ToolSpec {
    ToolSpec {
        name,
        description,
        parameters: schema(properties, required),
    }
}

pub(crate) fn extended() -> Vec<ToolSpec> {
    vec![
        spec(
            "contents",
            "List files and directories under a workspace directory as an indented tree. Relative paths resolve against the configured workspace and paths outside it are rejected unless PERSONAL_AGENT_ALLOW_OUTSIDE_WORKSPACE=1. Generated directories such as target and node_modules are skipped unless all=true.",
            &[
                ("path", string_prop("Directory to list. Defaults to the workspace root.")),
                ("depth", integer_prop("Maximum depth (0-6, default 2).")),
                ("limit", integer_prop("Maximum entries (1-1000, default 200).")),
                ("include_hidden", boolean_prop("Include hidden files and directories (default false).")),
                ("all", boolean_prop("Include generated directories such as target and node_modules (default false).")),
            ],
            &[],
        ),
        spec(
            "read",
            "Read a UTF-8 text file from the workspace with line numbers. Use offset and limit for large files. Binary and invalid UTF-8 files are rejected.",
            &[
                ("file_path", string_prop("Path to the file, relative to the workspace or absolute inside it.")),
                ("offset", integer_prop("1-based first line to return (default 1).")),
                ("limit", integer_prop("Maximum lines to return (default 2000, max 5000).")),
            ],
            &["file_path"],
        ),
        spec(
            "glob",
            "Find files matching a glob pattern in the workspace. Supports *, ?, character classes, ** and brace expansion. A pattern without '/' matches basenames at any depth. Results are newest first.",
            &[
                ("pattern", string_prop("Glob pattern such as '**/*.rs' or '*.{js,ts}'.")),
                ("path", string_prop("Directory to search in. Defaults to the workspace root.")),
                ("max_results", integer_prop("Maximum results (1-1000, default 100).")),
            ],
            &["pattern"],
        ),
        spec(
            "grep",
            "Search text files with a regular expression. Supports literals, ., ^, $, character classes, \\d \\w \\s, groups, alternation and * + ? {m,n}. Results are grouped by file with line numbers; binary files are skipped.",
            &[
                ("pattern", string_prop("Regular expression to search for.")),
                ("path", string_prop("File or directory to search. Defaults to the workspace root.")),
                ("include", string_prop("Glob filter for files to search, e.g. '*.rs' or '*.{js,ts}'.")),
                ("ignore_case", boolean_prop("Case-insensitive matching (default false).")),
            ],
            &["pattern"],
        ),
        spec(
            "edit",
            "Edit an existing UTF-8 text file by replacing literal text. By default the old text must occur exactly once; set replace_all=true to replace every occurrence.",
            &[
                ("file_path", string_prop("File to edit.")),
                ("old_string", string_prop("Exact literal text to replace.")),
                ("new_string", string_prop("Literal replacement text; use an empty string to delete.")),
                ("replace_all", boolean_prop("Replace all occurrences instead of requiring exactly one.")),
            ],
            &["file_path", "old_string", "new_string"],
        ),
        spec(
            "write",
            "Create or fully replace a UTF-8 text file in the workspace. Parent directories are created by default. Use edit for small changes to existing files.",
            &[
                ("file_path", string_prop("File to write.")),
                ("content", string_prop("Full UTF-8 text content.")),
                ("create_dirs", boolean_prop("Create missing parent directories (default true).")),
            ],
            &["file_path", "content"],
        ),
        spec(
            "patch",
            "Apply a multi-file text patch. Provide either 'input' in *** Begin Patch format (Add File, Update File with hunks and optional Move to, Delete File) or 'edits' as an array of literal edit operations. The patch is validated before files are changed.",
            &[
                ("input", string_prop("Patch text using *** Begin Patch, *** Add File/Update File/Delete File/Move to, and *** End Patch.")),
                ("edits", Json::object_from([
                    ("type", Json::from("array")),
                    ("description", Json::from("Alternate JSON form: [{file_path, old_string, new_string, replace_all?}].")),
                    ("items", Json::object_from([("type", Json::from("object"))])),
                ])),
            ],
            &[],
        ),
        spec(
            "shell",
            "Run a shell command in the workspace with a timeout. Uses pwsh (or PowerShell/cmd fallback) on Windows and sh elsewhere. Returns exit code, stdout and bounded stderr. This is a powerful local tool: inspect commands before running them; set PERSONAL_AGENT_DISABLE_SHELL=1 to disable it.",
            &[
                ("command", string_prop("Shell command to execute.")),
                ("workdir", string_prop("Working directory relative to the workspace. Defaults to the workspace root.")),
                ("timeout_ms", integer_prop("Timeout in milliseconds (100-600000, default 30000).")),
                ("shell", enum_prop(&["auto", "pwsh", "powershell", "cmd", "bash", "sh"], "Shell implementation. Defaults to auto.")),
            ],
            &["command"],
        ),
        spec(
            "webfetch",
            "Fetch an HTTP(S) page and return readable text by default, or raw HTML with format='html'. HTML is stripped of scripts, styles and tags; results are truncated to max_chars. Uses curl.",
            &[
                ("url", string_prop("HTTP or HTTPS URL.")),
                ("format", enum_prop(&["text", "html"], "Output format (default text).")),
                ("max_chars", integer_prop("Maximum characters to return (500-100000, default 12000).")),
            ],
            &["url"],
        ),
        spec(
            "websearch",
            "Search the web for current information. Accepts queries as an array (or a single query string) and returns titles, URLs and snippets. Uses the DuckDuckGo HTML endpoint, with an instant-answer fallback.",
            &[
                ("queries", array_prop("string", "One to ten search queries.")),
                ("query", string_prop("Single-query convenience alternative to queries.")),
                ("count", integer_prop("Maximum results per query (1-10, default 5).")),
            ],
            &[],
        ),
        spec(
            "image_generate",
            "Generate an image from a prompt. If an OpenAI-compatible image endpoint is configured with PERSONAL_AGENT_IMAGE_API_URL (or PERSONAL_AGENT_IMAGE_PROVIDER + base URL/key), it is called; otherwise a local SVG poster is created offline. The generated file is returned by path.",
            &[
                ("prompt", string_prop("Image prompt (maximum 4000 characters).")),
                ("size", string_prop("Image size such as 1024x1024 (default).")),
                ("name", string_prop("Optional filename label.")),
            ],
            &["prompt"],
        ),
        spec(
            "question",
            "Ask the user one or more structured questions when confirmation, a choice or missing information is needed. Returns a question card for the model to relay; do not invent an answer.",
            &[
                ("questions", Json::object_from([
                    ("type", Json::from("array")),
                    ("description", Json::from("Questions with id, question, optional header, options and multi_select.")),
                    ("items", Json::object_from([("type", Json::from("object"))])),
                ])),
                ("question", string_prop("Single-question convenience alternative.")),
            ],
            &[],
        ),
        spec(
            "skill",
            "Load skills (detailed procedures) from the local Second Brain. Actions: list, load/get by name or id, or search by query. Load a skill before following its detailed method.",
            &[
                ("action", enum_prop(&["list", "load", "get", "search"], "Action; defaults to load when a name is given, otherwise list.")),
                ("name", string_prop("Skill slug or title.")),
                ("id", string_prop("Skill note id such as skills/prompt-engineering.")),
                ("query", string_prop("Search query.")),
                ("limit", integer_prop("Maximum search results (default 10).")),
            ],
            &[],
        ),
        spec(
            "subagent",
            "Delegate a self-contained task to another agent in this runtime and return its final answer. The subagent gets a new conversation and its own agent definition; delegation depth is bounded. Use for focused independent research or implementation work.",
            &[
                ("prompt", string_prop("Complete self-contained task for the subagent.")),
                ("agent_id", string_prop("Optional agent definition id; defaults to the current agent.")),
                ("name", string_prop("Optional short label for the delegated task.")),
            ],
            &["prompt"],
        ),
        spec(
            "execute",
            "Run a sequential plan of tool calls in one request. Supply steps as [{tool, input, label?}] (or tool plus input for one step). Allowed tools and nesting limits are still enforced. Stops at the first failing step by default.",
            &[
                ("steps", Json::object_from([
                    ("type", Json::from("array")),
                    ("description", Json::from("Tool steps: {tool, input, label?}.")),
                    ("items", Json::object_from([("type", Json::from("object"))])),
                ])),
                ("tool", string_prop("Single tool convenience alternative to steps.")),
                ("input", object_prop("Input object for the single tool.")),
                ("stop_on_error", boolean_prop("Stop at the first failed step (default true).")),
            ],
            &[],
        ),
        spec(
            "sessions",
            "Inspect and manage conversation sessions stored in the local database. Actions: list, get, search, create, rename, delete. Delete requires confirm=true.",
            &[
                ("action", enum_prop(&["list", "get", "search", "create", "rename", "delete"], "Action (default list).")),
                ("id", string_prop("Session id for get/rename/delete.")),
                ("query", string_prop("Search text.")),
                ("title", string_prop("Title for create/rename.")),
                ("agent_id", string_prop("Agent for a newly created session.")),
                ("limit", integer_prop("Result limit (default 20).")),
                ("include_messages", boolean_prop("Include messages when getting a session (default true).")),
                ("message_limit", integer_prop("Number of messages to show when getting a session (default 20).")),
                ("confirm", boolean_prop("Required true for delete.")),
            ],
            &[],
        ),
        spec(
            "worktrees",
            "Manage git worktrees for the workspace repository. Actions: list, create (optional branch/base), remove, prune, lock, unlock. Use a path inside the workspace; force removal requires confirm=true.",
            &[
                ("action", enum_prop(&["list", "create", "remove", "prune", "lock", "unlock"], "Action (default list).")),
                ("path", string_prop("Worktree path.")),
                ("branch", string_prop("New branch name for create.")),
                ("base", string_prop("Optional base commit-ish for create.")),
                ("force", boolean_prop("Force removal.")),
                ("confirm", boolean_prop("Required true when force=true.")),
                ("reason", string_prop("Reason for lock.")),
            ],
            &[],
        ),
        spec(
            "browser",
            "Open a URL in a local headless Chrome/Edge/Chromium. Actions: open/text (readable text), dom (rendered HTML), links, screenshot. This is a read/screenshot browser; it does not keep a live page or click/type. Requires a local browser or PERSONAL_AGENT_BROWSER.",
            &[
                ("action", enum_prop(&["open", "text", "dom", "links", "screenshot"], "Action (default open).")),
                ("url", string_prop("HTTP(S) URL to open.")),
                ("wait_ms", integer_prop("Virtual time budget in milliseconds (0-30000, default 3000).")),
                ("width", integer_prop("Screenshot width (320-3840, default 1280).")),
                ("height", integer_prop("Screenshot height (240-2160, default 900).")),
                ("name", string_prop("Optional screenshot filename label.")),
                ("max_chars", integer_prop("Maximum characters returned for text/DOM (default 12000).")),
            ],
            &["url"],
        ),
        spec(
            "extensions",
            "Browse the extension catalog: built-in tools grouped by category and local Second Brain assets (prompts, agents, skills, tools). Actions: list, tools, search, get, install_defaults. This version does not execute third-party extension code.",
            &[
                ("action", enum_prop(&["list", "tools", "search", "get", "install_defaults"], "Action (default list).")),
                ("query", string_prop("Search text.")),
                ("id", string_prop("Knowledge asset id.")),
                ("name", string_prop("Knowledge asset id/name alias for get.")),
                ("category", string_prop("Optional knowledge category filter: prompt, agent, skill or tool.")),
                ("limit", integer_prop("Search limit (default 10).")),
            ],
            &[],
        ),
    ]
}
