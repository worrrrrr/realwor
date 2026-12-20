//! Deterministic local assistant.
//!
//! This is the default provider. It recognises common personal-assistant
//! intents, invokes the real tools, and returns their output. It is honest
//! about being a rule-based engine: open-ended conversation is delegated to an
//! optional OpenAI-compatible provider instead of being faked.

use agent_core::json::Json;
use agent_core::model::{AgentDefinition, MemoryKind};
use agent_core::text::truncate_chars;
use agent_core::Result;
use tools::ToolResult;

use crate::AgentEngine;

pub(crate) struct LocalReply {
    pub content: String,
    pub tool_trace: Vec<Json>,
}

pub(crate) fn handle(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    message: &str,
) -> Result<LocalReply> {
    let text = message.trim();
    let thai = contains_thai(text);
    let lower = text.to_lowercase();
    let mut trace = Vec::new();

    // ---- Explicit slash commands ----------------------------------------
    if let Some(rest) = strip_prefix_ci(text, "/tool") {
        return explicit_tool(engine, agent, rest, trace, thai);
    }
    if let Some(rest) = strip_prefix_ci(text, "/calc") {
        if rest.is_empty() {
            return Ok(LocalReply {
                content: localized(
                    thai,
                    "ใส่ выраженияหลัง /calc เช่น /calc solve x^2 - 5x + 6 = 0",
                    "Add an expression after /calc, e.g. /calc solve x^2 - 5x + 6 = 0",
                ),
                tool_trace: trace,
            });
        }
        let result = invoke(
            engine,
            agent,
            "calculator",
            Json::object_from([("query", Json::from(rest))]),
            &mut trace,
        );
        return Ok(tool_reply(&result, trace, thai));
    }
    if let Some(rest) = strip_prefix_ci(text, "/remember") {
        return remember(engine, agent, rest, trace, thai);
    }
    if let Some(rest) = strip_prefix_ci(text, "/memory") {
        return search_memory(engine, agent, rest, trace, thai);
    }
    if let Some(rest) =
        strip_prefix_ci(text, "/search").or_else(|| strip_prefix_ci(text, "/knowledge"))
    {
        return search_knowledge(engine, agent, rest, trace, thai);
    }
    if let Some(rest) = strip_prefix_ci(text, "/astro") {
        return handle_astrology(engine, agent, rest, trace, thai);
    }
    if let Some(rest) = strip_prefix_ci(text, "/task") {
        return handle_task_command(engine, agent, rest, trace, thai);
    }
    if strip_prefix_ci(text, "/time").is_some() {
        let result = invoke(engine, agent, "time", Json::object(), &mut trace);
        return Ok(tool_reply(&result, trace, thai));
    }
    if let Some(rest) = strip_prefix_ci(text, "/name") {
        return set_name(engine, rest, trace, thai);
    }
    if strip_prefix_ci(text, "/profile").is_some() {
        return profile_reply(engine, trace, thai);
    }
    if strip_prefix_ci(text, "/tools").is_some() {
        return Ok(LocalReply {
            content: tools_text(engine, thai),
            tool_trace: trace,
        });
    }
    if strip_prefix_ci(text, "/help").is_some() || strip_prefix_ci(text, "/start").is_some() {
        return Ok(LocalReply {
            content: help_text(engine, thai),
            tool_trace: trace,
        });
    }
    if text.starts_with('/') {
        return Ok(LocalReply {
            content: localized(
                thai,
                "ไม่รู้จักคำสั่งนี้ ใช้ /help เพื่อดูคำสั่งที่รองรับ",
                "Unknown command. Use /help to see the available commands.",
            ),
            tool_trace: trace,
        });
    }

    // ---- Name and profile ------------------------------------------------
    for prefix in ["my name is ", "call me ", "ฉันชื่อ", "ผมชื่อ", "เรียกฉันว่า"]
    {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return set_name(engine, rest, trace, thai);
        }
    }
    if is_profile_query(&lower) {
        return profile_reply(engine, trace, thai);
    }

    // ---- Tasks: completion and creation before generic memory ------------
    if let Some(id) = task_completion_id(&lower, text) {
        if id.is_empty() {
            let result = invoke(
                engine,
                agent,
                "tasks",
                Json::object_from([("action", Json::from("list"))]),
                &mut trace,
            );
            let mut content = localized(
                thai,
                "ระบุ id ของงานที่ต้องการทำเครื่องหมายว่าเสร็จ เช่น /task complete task-...",
                "Include the task id to mark as done, e.g. /task complete task-...",
            );
            content.push_str("\n\n");
            content.push_str(&result.content);
            return Ok(LocalReply {
                content,
                tool_trace: trace,
            });
        }
        let result = invoke(
            engine,
            agent,
            "tasks",
            Json::object_from([("action", Json::from("complete")), ("id", Json::from(id))]),
            &mut trace,
        );
        return Ok(tool_reply(&result, trace, thai));
    }

    let task_add_prefixes = [
        "todo:",
        "todo :",
        "todo -",
        "todo —",
        "add task to ",
        "add task ",
        "add a task to ",
        "add a task ",
        "new task ",
        "create task ",
        "remind me to ",
        "remember to ",
    ];
    for prefix in task_add_prefixes {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return add_task(engine, agent, rest, trace, thai);
        }
    }
    for prefix in ["เพิ่มงาน", "งานใหม่", "จำไว้ทำ", "เตือนฉันให้", "เตือนฉัน"]
    {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            if rest.is_empty() {
                if prefix == "เตือนฉัน" {
                    continue;
                }
                return Ok(LocalReply {
                    content: localized(
                        thai,
                        "ใส่ชื่องานหลังคำสั่ง เช่น จำไว้ทำ: ซื้อนม",
                        "Add a task title, e.g. todo: buy milk",
                    ),
                    tool_trace: trace,
                });
            }
            return add_task(engine, agent, rest, trace, thai);
        }
    }
    if is_task_list_query(&lower) {
        let result = invoke(
            engine,
            agent,
            "tasks",
            Json::object_from([("action", Json::from("list"))]),
            &mut trace,
        );
        return Ok(tool_reply(&result, trace, thai));
    }

    // ---- Explicit memory -------------------------------------------------
    for prefix in [
        "please remember that ",
        "please remember ",
        "remember that ",
        "remember: ",
        "remember ",
        "จำไว้ว่า",
        "จำว่า",
        "จำไว้",
        "จดไว้ว่า",
        "จดไว้",
        "บันทึกความจำว่า",
        "บันทึกความจำ",
        "บันทึกว่า",
        "ความจำ:",
    ] {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return remember(engine, agent, rest, trace, thai);
        }
    }

    // ---- Memory search ----------------------------------------------------
    for prefix in [
        "what do you remember about ",
        "what do you remember",
        "what do you know about me",
        "search memory for ",
        "search my memory for ",
        "search my memory",
        "search memories for ",
        "find in memory ",
        "my memories",
        "search memory",
        "ความจำเกี่ยวกับ",
        "ข้อมูลที่จำไว้เกี่ยวกับ",
        "จำอะไรได้บ้าง",
        "จำอะไรได้",
        "ค้นความจำ",
        "ดูความจำ",
    ] {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return search_memory(engine, agent, rest, trace, thai);
        }
    }

    // ---- Knowledge search -------------------------------------------------
    for prefix in [
        "search knowledge for ",
        "search knowledge",
        "search my notes for ",
        "search my notes",
        "search notes for ",
        "search notes",
        "look up in my notes ",
        "look up in my notes",
        "second brain:",
        "second brain ",
        "knowledge:",
        "knowledge ",
        "knowledge base:",
        "ค้นหาในคลังความรู้",
        "ค้นคลังความรู้",
        "ค้นหาโน้ต",
        "ค้นโน้ต",
        "ค้นใน second brain",
    ] {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return search_knowledge(engine, agent, rest, trace, thai);
        }
    }

    // ---- Astrology --------------------------------------------------------
    if wants_astrology(&lower) {
        return handle_astrology(engine, agent, text, trace, thai);
    }

    // ---- Time -------------------------------------------------------------
    if is_time_query(&lower) {
        let result = invoke(engine, agent, "time", Json::object(), &mut trace);
        return Ok(tool_reply(&result, trace, thai));
    }

    // ---- Calculator -------------------------------------------------------
    if let Some(strength) = calc_intent(&lower) {
        let result = invoke(
            engine,
            agent,
            "calculator",
            Json::object_from([("query", Json::from(text))]),
            &mut trace,
        );
        if result.ok || strength == CalcStrength::Strong {
            return Ok(tool_reply(&result, trace, thai));
        }
        // Weak guesses that failed are not math; drop the failed trace and
        // continue with the conversational fallback.
        trace.pop();
    }

    // ---- Small talk and capability help ----------------------------------
    if is_help_query(&lower) {
        return Ok(LocalReply {
            content: help_text(engine, thai),
            tool_trace: trace,
        });
    }
    if is_greeting(&lower) {
        let name = engine
            .db
            .profile()
            .ok()
            .map(|profile| profile.name)
            .unwrap_or_default();
        let greeting = if thai {
            if name.trim().is_empty() {
                "สวัสดี ฉันคือผู้ช่วยส่วนตัวแบบ local".to_string()
            } else {
                format!("สวัสดี {} ฉันคือผู้ช่วยส่วนตัวแบบ local", name.trim())
            }
        } else if name.trim().is_empty() {
            "Hello, I'm your local personal assistant.".to_string()
        } else {
            format!("Hello {}, I'm your local personal assistant.", name.trim())
        };
        let suggestions = localized(
            thai,
            "ลอง: \"solve x^2 - 5x + 6 = 0\", \"ดูดวง BaZi 1992-08-08 16:49\", \"จำว่า ฉันชอบคำตอบสั้น ๆ\", \"todo: ซื้อนม\", \"knowledge: research\"\nพิมพ์ /help เพื่อดูทั้งหมด",
            "Try: \"solve x^2 - 5x + 6 = 0\", \"bazi 1992-08-08 16:49\", \"remember that I prefer concise answers\", \"todo: buy milk\", \"knowledge: research\"\nType /help for everything.",
        );
        return Ok(LocalReply {
            content: format!("{greeting}\n{suggestions}"),
            tool_trace: trace,
        });
    }
    if is_thanks(&lower) {
        return Ok(LocalReply {
            content: localized(thai, "ยินดีค่ะ", "You're welcome."),
            tool_trace: trace,
        });
    }

    Ok(LocalReply {
        content: fallback_text(engine, thai),
        tool_trace: trace,
    })
}

// ---------------------------------------------------------------------------
// Tool helpers
// ---------------------------------------------------------------------------

fn invoke(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    name: &str,
    input: Json,
    trace: &mut Vec<Json>,
) -> ToolResult {
    let allowed = agent.tools.iter().any(|tool| tool == name);
    let result = if allowed {
        engine.execute_tool(name, &input, Some(&agent.tools), Some(&agent.id))
    } else {
        ToolResult::failure(
            name,
            format!("tool '{name}' is not enabled for agent '{}'", agent.id),
        )
    };
    trace.push(Json::object_from([
        ("name", Json::from(name)),
        ("input", input),
        ("ok", Json::from(result.ok)),
        ("output", Json::from(truncate_chars(&result.content, 4000))),
        ("error", Json::from(&result.error)),
    ]));
    result
}

fn tool_reply(result: &ToolResult, trace: Vec<Json>, thai: bool) -> LocalReply {
    let content = if result.ok {
        result.content.clone()
    } else {
        localized(
            thai,
            &format!(
                "เรียกใช้เครื่องมือ {} ไม่สำเร็จ: {}",
                result.name,
                result.error.as_deref().unwrap_or("unknown error")
            ),
            &format!(
                "Tool {} failed: {}",
                result.name,
                result.error.as_deref().unwrap_or("unknown error")
            ),
        )
    };
    LocalReply {
        content,
        tool_trace: trace,
    }
}

fn explicit_tool(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    rest: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let mut parts = rest.splitn(2, char::is_whitespace);
    let name = parts.next().unwrap_or("").trim();
    if name.is_empty() {
        return Ok(LocalReply {
            content: localized(
                thai,
                "รูปแบบ: /tool <ชื่อเครื่องมือ> <JSON> เช่น /tool calculator {\"query\":\"2+2\"}",
                "Format: /tool <tool-name> <JSON>, e.g. /tool calculator {\"query\":\"2+2\"}",
            ),
            tool_trace: trace,
        });
    }
    let raw = parts.next().unwrap_or("").trim();
    let input = if raw.is_empty() {
        Json::object()
    } else {
        match Json::parse(raw) {
            Ok(value) if value.as_object().is_some() => value,
            Ok(_) => {
                return Ok(LocalReply {
                    content: localized(
                        thai,
                        "อินพุตของเครื่องมือต้องเป็น JSON object เช่น {\"query\":\"2+2\"}",
                        "Tool input must be a JSON object, e.g. {\"query\":\"2+2\"}",
                    ),
                    tool_trace: trace,
                })
            }
            Err(error) => {
                return Ok(LocalReply {
                    content: localized(
                        thai,
                        &format!("JSON ไม่ถูกต้อง: {error}"),
                        &format!("Invalid JSON: {error}"),
                    ),
                    tool_trace: trace,
                })
            }
        }
    };
    let result = invoke(engine, agent, name, input, &mut trace);
    Ok(tool_reply(&result, trace, thai))
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

fn remember(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    content: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let content = content.trim();
    if content.is_empty() {
        return Ok(LocalReply {
            content: localized(
                thai,
                "ใส่สิ่งที่ต้องการให้จำ เช่น \"จำว่า ฉันชอบคำตอบสั้น ๆ\"",
                "Tell me what to remember, e.g. \"remember that I prefer concise answers\".",
            ),
            tool_trace: trace,
        });
    }
    let lower = content.to_lowercase();
    let kind = if [
        "i prefer",
        "i like",
        "i love",
        "i dislike",
        "i hate",
        "ชอบ",
        "ไม่ชอบ",
        "ถนัด",
        "ไม่ถนัด",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        MemoryKind::Preference
    } else if [
        "my goal",
        "i want to",
        "i plan to",
        "เป้าหมาย",
        "อยากจะ",
        "ตั้งใจจะ",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        MemoryKind::Goal
    } else {
        MemoryKind::Fact
    };
    let input = Json::object_from([
        ("content", Json::from(content)),
        ("kind", Json::from(kind.as_str())),
        ("importance", Json::from(4u64)),
        ("source", Json::from("explicit")),
        (
            "tags",
            Json::from(vec!["explicit".to_string(), kind.as_str().to_string()]),
        ),
    ]);
    let result = invoke(engine, agent, "memory_save", input, &mut trace);
    if !result.ok {
        return Ok(tool_reply(&result, trace, thai));
    }
    let id = result.data.get_str("id").unwrap_or("?").to_string();
    let content = localized(
        thai,
        &format!("จำไว้แล้ว ({kind}, importance 4/5): {content} [{id}]"),
        &format!("Saved to memory ({kind}, importance 4/5): {content} [{id}]"),
    );
    Ok(LocalReply {
        content,
        tool_trace: trace,
    })
}

fn set_name(engine: &AgentEngine, name: &str, trace: Vec<Json>, thai: bool) -> Result<LocalReply> {
    let name = name
        .trim()
        .trim_matches(|ch| matches!(ch, '.' | '!' | ',' | '?'));
    if name.is_empty() {
        return Ok(LocalReply {
            content: localized(
                thai,
                "บอกชื่อที่ต้องการให้เรียกได้เลย เช่น \"ฉันชื่อนนท์\" หรือ /name Non",
                "Tell me the name to use, e.g. \"my name is Non\" or /name Non.",
            ),
            tool_trace: trace,
        });
    }
    let mut profile = engine.db.profile()?;
    profile.name = truncate_chars(name, 80);
    let profile = engine.db.update_profile(profile)?;
    let _ = engine.db.log_event(
        "profile",
        format!("Name updated to {}", profile.name),
        "local-agent",
        Json::object(),
    );
    Ok(LocalReply {
        content: localized(
            thai,
            &format!("ยินดีที่ได้รู้จัก {} — ฉันจะใช้ชื่อนี้ต่อไป", profile.name),
            &format!(
                "Nice to meet you, {}. I'll use that name from now on.",
                profile.name
            ),
        ),
        tool_trace: trace,
    })
}

fn add_task(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    title: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let title = title
        .trim()
        .trim_matches(|ch| matches!(ch, ':' | '-' | '—'));
    if title.is_empty() {
        return Ok(LocalReply {
            content: localized(
                thai,
                "ใส่ชื่องาน เช่น \"todo: ซื้อนม\"",
                "Give the task a title, e.g. \"todo: buy milk\".",
            ),
            tool_trace: trace,
        });
    }
    let input = Json::object_from([
        ("action", Json::from("create")),
        ("title", Json::from(title)),
    ]);
    let result = invoke(engine, agent, "tasks", input, &mut trace);
    Ok(tool_reply(&result, trace, thai))
}

fn search_memory(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    query: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let query = query
        .trim()
        .trim_start_matches(|ch| matches!(ch, ':' | '-' | '—'))
        .trim();
    let input = Json::object_from([("query", Json::from(query))]);
    let result = invoke(engine, agent, "memory_search", input, &mut trace);
    Ok(tool_reply(&result, trace, thai))
}

fn search_knowledge(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    query: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let query = query
        .trim()
        .trim_start_matches(|ch| matches!(ch, ':' | '-' | '—'))
        .trim();
    if query.is_empty() {
        return Ok(LocalReply {
            content: localized(
                thai,
                "ใส่คำค้นหา เช่น \"knowledge: prompt engineering\"",
                "Add search terms, e.g. \"knowledge: prompt engineering\".",
            ),
            tool_trace: trace,
        });
    }
    let input = Json::object_from([("query", Json::from(query)), ("limit", Json::from(5u64))]);
    let result = invoke(engine, agent, "knowledge_search", input, &mut trace);
    if !result.ok {
        return Ok(tool_reply(&result, trace, thai));
    }
    let mut content = result.content.clone();
    content.push('\n');
    content.push_str(&localized(
        thai,
        "อ่านโน้ตเต็มได้ด้วย /tool knowledge_get {\"id\":\"<id>\"}",
        "Read a full note with /tool knowledge_get {\"id\":\"<id>\"}.",
    ));
    Ok(LocalReply {
        content,
        tool_trace: trace,
    })
}

fn handle_astrology(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    text: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let lower = text.to_lowercase();
    let system = detect_astrology_system(&lower);
    let extracted = extract_datetime(text);
    let mut input = Json::object_from([("system", Json::from(system))]);
    let mut warning = String::new();
    if let Some((datetime, has_time)) = extracted {
        input.set("datetime", Json::from(datetime));
        if !has_time {
            warning = localized(
                thai,
                "ไม่ได้ระบุเวลาเกิด จึงใช้ 12:00 น. เป็นค่าประมาณ — ลัคนา/เรือน/เสาโมงอาจคลาดเคลื่อน\n",
                "No birth time was given, so 12:00 is used as an approximation — ascendant, houses and the hour pillar may be inaccurate.\n",
            );
        }
    }
    let result = invoke(engine, agent, "astrology", input, &mut trace);
    if !result.ok {
        let mut content = localized(
            thai,
            &format!(
                "เรียกใช้เครื่องมือ astrology ไม่สำเร็จ: {}",
                result.error.as_deref().unwrap_or("unknown error")
            ),
            &format!(
                "Tool astrology failed: {}",
                result.error.as_deref().unwrap_or("unknown error")
            ),
        );
        content.push('\n');
        content.push_str(&localized(
            thai,
            "หากยังไม่มีข้อมูลเกิดในโปรไฟล์ ให้ระบุวันเวลาในข้อความ เช่น \"ดูดวง BaZi 1992-08-08 16:49\" และบันทึกพิกัดเกิดผ่าน API /api/profile",
            "If the profile has no birth data, include it in the message, e.g. \"bazi 1992-08-08 16:49\", and save birth coordinates via /api/profile.",
        ));
        return Ok(LocalReply {
            content,
            tool_trace: trace,
        });
    }
    let mut content = warning;
    content.push_str(&result.content);
    Ok(LocalReply {
        content,
        tool_trace: trace,
    })
}

fn handle_task_command(
    engine: &AgentEngine,
    agent: &AgentDefinition,
    rest: &str,
    mut trace: Vec<Json>,
    thai: bool,
) -> Result<LocalReply> {
    let rest = rest.trim();
    let mut parts = rest.splitn(2, char::is_whitespace);
    let action = parts.next().unwrap_or("list").to_ascii_lowercase();
    let arg = parts.next().unwrap_or("").trim();
    match action.as_str() {
        "list" | "ls" => {
            let mut input = Json::object_from([("action", Json::from("list"))]);
            if !arg.is_empty() {
                input.set("status", Json::from(arg));
            }
            let result = invoke(engine, agent, "tasks", input, &mut trace);
            Ok(tool_reply(&result, trace, thai))
        }
        "add" | "create" | "new" => add_task(engine, agent, arg, trace, thai),
        "done" | "complete" | "finish" => {
            if arg.is_empty() {
                return Ok(LocalReply {
                    content: localized(
                        thai,
                        "ระบุ id ของงาน เช่น /task complete task-...",
                        "Include the task id, e.g. /task complete task-...",
                    ),
                    tool_trace: trace,
                });
            }
            let input =
                Json::object_from([("action", Json::from("complete")), ("id", Json::from(arg))]);
            let result = invoke(engine, agent, "tasks", input, &mut trace);
            Ok(tool_reply(&result, trace, thai))
        }
        "delete" | "remove" => {
            if arg.is_empty() {
                return Ok(LocalReply {
                    content: localized(
                        thai,
                        "ระบุ id ของงาน เช่น /task delete task-...",
                        "Include the task id, e.g. /task delete task-...",
                    ),
                    tool_trace: trace,
                });
            }
            let input =
                Json::object_from([("action", Json::from("delete")), ("id", Json::from(arg))]);
            let result = invoke(engine, agent, "tasks", input, &mut trace);
            Ok(tool_reply(&result, trace, thai))
        }
        other => Ok(LocalReply {
            content: localized(
                thai,
                &format!("ไม่รู้จักคำสั่งงาน '{other}' — ใช้ list, add, done, delete"),
                &format!("Unknown task command '{other}' — use list, add, done or delete."),
            ),
            tool_trace: trace,
        }),
    }
}

fn profile_reply(engine: &AgentEngine, trace: Vec<Json>, thai: bool) -> Result<LocalReply> {
    let profile = engine.db.profile()?;
    let mut lines = Vec::new();
    lines.push(localized(thai, "โปรไฟล์ส่วนตัว:", "Personal profile:"));
    lines.push(format!("- name: {}", optional_value(&profile.name, thai)));
    lines.push(format!("- timezone: {}", profile.timezone));
    let birth = match (&profile.birth_date, &profile.birth_time) {
        (Some(date), Some(time)) => format!("{date} {time}"),
        (Some(date), None) => date.clone(),
        _ => optional_value("", thai),
    };
    lines.push(format!("- birth: {birth}"));
    lines.push(format!(
        "- birth place: {}",
        profile
            .birth_place
            .as_deref()
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| optional_value("", thai))
    ));
    if profile.latitude.is_some() || profile.longitude.is_some() {
        lines.push(format!(
            "- coordinates: lat {}, lon {}",
            profile
                .latitude
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_string()),
            profile
                .longitude
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_string())
        ));
    }
    if !profile.bio.trim().is_empty() {
        lines.push(format!("- bio: {}", profile.bio.trim()));
    }
    if !profile.preferences.is_empty() {
        let preferences: Vec<String> = profile
            .preferences
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        lines.push(format!("- preferences: {}", preferences.join(", ")));
    }
    let memories = engine.db.list_memories(false)?;
    if !memories.is_empty() {
        lines.push(String::new());
        lines.push(localized(thai, "ความจำล่าสุด:", "Recent memories:"));
        for memory in memories.iter().take(5) {
            lines.push(format!(
                "- [{}] ({}) {}",
                memory.id,
                memory.kind,
                agent_core::text::snippet(&memory.content, 160)
            ));
        }
    }
    lines.push(String::new());
    lines.push(localized(
        thai,
        "แก้ชื่อได้ด้วย \"ฉันชื่อ ...\" หรือ /name <ชื่อ>; ข้อมูลอื่นแก้ผ่าน API /api/profile",
        "Change your name with \"my name is ...\" or /name <name>; edit other fields via /api/profile.",
    ));
    Ok(LocalReply {
        content: lines.join("\n"),
        tool_trace: trace,
    })
}

// ---------------------------------------------------------------------------
// Recognition helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalcStrength {
    Strong,
    Weak,
}

fn calc_intent(lower: &str) -> Option<CalcStrength> {
    let trimmed = lower.trim();
    const STRONG_PREFIXES: &[&str] = &[
        "calculate ",
        "compute ",
        "calculator ",
        "solve ",
        "simplify ",
        "expand ",
        "factor ",
        "derivative ",
        "differentiate ",
        "second derivative ",
        "integral ",
        "integrate ",
        "convert ",
        "gcd ",
        "lcm ",
        "mean of ",
        "average of ",
        "median of ",
        "standard deviation ",
        "variance of ",
        "sum of ",
        "fibonacci ",
        "next prime ",
        "prime factors ",
    ];
    if STRONG_PREFIXES
        .iter()
        .any(|prefix| starts_with_any(trimmed, prefix))
    {
        return Some(CalcStrength::Strong);
    }
    if trimmed.starts_with("what is ")
        || trimmed.starts_with("what's ")
        || trimmed.starts_with("whats ")
        || trimmed.starts_with("how many ")
        || trimmed.starts_with("how much ")
    {
        let has_math_hint = trimmed.chars().any(|ch| ch.is_ascii_digit())
            && (trimmed.contains('%')
                || trimmed.contains('+')
                || trimmed.contains('*')
                || trimmed.contains('/')
                || trimmed.contains('^')
                || trimmed.contains('=')
                || trimmed.contains(" of ")
                || trimmed.contains(" in ")
                || trimmed.contains(" to ")
                || trimmed.contains(" prime"));
        if has_math_hint {
            return Some(CalcStrength::Weak);
        }
    }
    // Bare expressions such as "1/3 + 1/4", "2x + 3 = 7" or "sin(pi/2)".
    let has_digit = trimmed.chars().any(|ch| ch.is_ascii_digit());
    let has_operator = trimmed.contains('+')
        || trimmed.contains('-')
        || trimmed.contains('*')
        || trimmed.contains('/')
        || trimmed.contains('^')
        || trimmed.contains('=');
    let math_chars_only = trimmed.chars().all(|ch| {
        ch.is_ascii_alphanumeric()
            || ch.is_whitespace()
            || matches!(
                ch,
                '+' | '-' | '*' | '/' | '^' | '(' | ')' | '.' | ',' | '=' | '!' | '%' | '_'
            )
    });
    if has_digit && has_operator && math_chars_only && !contains_thai(trimmed) {
        return Some(CalcStrength::Weak);
    }
    None
}

fn starts_with_any(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn task_completion_id(lower: &str, original: &str) -> Option<String> {
    const PREFIXES: &[&str] = &[
        "complete task ",
        "mark task ",
        "finish task ",
        "done task ",
        "task done ",
        "complete task",
        "finish task",
        "ทำเสร็จแล้ว ",
        "ทำเสร็จ ",
    ];
    let lower = lower.trim();
    for prefix in PREFIXES {
        if starts_with_any(lower, prefix) {
            let id = original[prefix.len()..].trim();
            // Reject natural sentences like "mark task list as done".
            let id = id
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|ch| ch == '!' || ch == '.');
            return Some(id.to_string());
        }
    }
    None
}

fn is_task_list_query(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    const EXACT: &[&str] = &[
        "tasks",
        "my tasks",
        "list tasks",
        "show tasks",
        "show my tasks",
        "todo list",
        "todo",
        "pending tasks",
        "open tasks",
        "what are my tasks",
        "what do i need to do",
        "งานของฉัน",
        "รายการงาน",
        "งานที่ต้องทำ",
        "งานค้าง",
        "มีงานอะไรบ้าง",
        "ดูงาน",
        "งานทั้งหมด",
    ];
    EXACT.contains(&normalized)
}

fn wants_astrology(lower: &str) -> bool {
    [
        "astrology",
        "birth chart",
        "natal chart",
        "bazi",
        "ba zi",
        "八字",
        "four pillars",
        "vedic",
        "jyotish",
        "human design",
        "humandesign",
        "western chart",
        "western astrology",
        "horoscope",
        "ดูดวง",
        "ดวงเกิด",
        "ผังดวง",
        "โหราศาสตร์",
        "ลัคนา",
        "นักษัตร",
    ]
    .iter()
    .any(|keyword| lower.contains(keyword))
}

fn detect_astrology_system(lower: &str) -> &'static str {
    if lower.contains("human design") || lower.contains("humandesign") || lower.contains("ฮิวแมน")
    {
        "human_design"
    } else if lower.contains("bazi")
        || lower.contains("ba zi")
        || lower.contains("八字")
        || lower.contains("four pillars")
        || lower.contains("สี่เสา")
    {
        "bazi"
    } else if lower.contains("vedic")
        || lower.contains("jyotish")
        || lower.contains("โหราศาสตร์อินเดีย")
        || lower.contains("ลัคนา")
        || lower.contains("นักษัตร")
    {
        "vedic"
    } else if lower.contains("western") || lower.contains("โหราศาสตร์ตะวันตก")
    {
        "western"
    } else {
        "reading"
    }
}

fn is_time_query(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    [
        "time",
        "what time is it",
        "what is the time",
        "current time",
        "today's date",
        "what is today's date",
        "what date is it",
        "date today",
        "เวลาเท่าไหร่",
        "เวลาเท่าไร",
        "กี่โมง",
        "กี่โมงแล้ว",
        "วันนี้วันที่เท่าไหร่",
        "วันนี้วันที่เท่าไร",
        "วันที่เท่าไหร่",
        "วันที่เท่าไร",
    ]
    .contains(&normalized)
}

fn is_profile_query(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    [
        "who am i",
        "what do you know about me",
        "my profile",
        "profile",
        "show my profile",
        "ฉันเป็นใคร",
        "ข้อมูลของฉัน",
        "โปรไฟล์ของฉัน",
        "โปรไฟล์",
    ]
    .contains(&normalized)
}

fn is_help_query(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    [
        "help",
        "commands",
        "what can you do",
        "how can you help",
        "capabilities",
        "วิธีใช้",
        "ช่วยอะไรได้บ้าง",
        "ทำอะไรได้บ้าง",
        "ช่วยอะไรได้",
        "คำสั่ง",
    ]
    .contains(&normalized)
}

fn is_greeting(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    [
        "hello",
        "hi",
        "hey",
        "good morning",
        "good afternoon",
        "good evening",
        "สวัสดี",
        "หวัดดี",
        "ดีครับ",
        "ดีค่ะ",
        "สวัสดีครับ",
        "สวัสดีค่ะ",
    ]
    .contains(&normalized)
}

fn is_thanks(lower: &str) -> bool {
    let normalized = lower
        .trim()
        .trim_end_matches(|ch: char| matches!(ch, '?' | '!' | '.' | ' '));
    [
        "thanks",
        "thank you",
        "ขอบคุณ",
        "ขอบคุณครับ",
        "ขอบคุณค่ะ",
        "ขอบใจ",
    ]
    .contains(&normalized)
}

fn contains_thai(text: &str) -> bool {
    text.chars()
        .any(|ch| ('\u{0E00}'..='\u{0E7F}').contains(&ch))
}

fn localized(thai: bool, thai_text: &str, english_text: &str) -> String {
    if thai {
        thai_text.to_string()
    } else {
        english_text.to_string()
    }
}

fn optional_value(value: &str, thai: bool) -> String {
    if value.trim().is_empty() {
        localized(thai, "ยังไม่ได้ตั้งค่า", "not set")
    } else {
        value.trim().to_string()
    }
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(
            text[prefix.len()..]
                .trim_start()
                .trim_start_matches(|ch| matches!(ch, ':' | '：' | '-' | '—')),
        )
    } else {
        None
    }
}

fn help_text(engine: &AgentEngine, thai: bool) -> String {
    let provider = engine.config.provider.as_str();
    let mut lines = Vec::new();
    if thai {
        lines.push("โหมด local — ผู้ช่วยที่เรียกใช้เครื่องมือจริง:".to_string());
        lines.push("• คำนวณ: \"solve x^2 - 5x + 6 = 0\" หรือ /calc ...".to_string());
        lines.push(
            "• ดูดวง: \"ดูดวง BaZi 1992-08-08 16:49\" หรือ /astro bazi 1992-08-08 16:49".to_string(),
        );
        lines.push("• คลังความรู้: \"knowledge: research\" หรือ /search research".to_string());
        lines.push("• ความจำ: \"จำว่า ...\" หรือ /remember ...".to_string());
        lines.push("• ค้นความจำ: \"what do you remember about ...\" หรือ /memory ...".to_string());
        lines.push("• งาน: \"todo: ซื้อนม\", \"my tasks\", /task list|add|done|delete".to_string());
        lines.push("• เวลา: \"what time is it\" หรือ /time".to_string());
        lines.push("• โปรไฟล์: \"who am i\", /profile, \"ฉันชื่อ ...\" หรือ /name <ชื่อ>".to_string());
        lines.push("• ไฟล์/เชลล์/เว็บ/เบราว์เซอร์: ใช้ /tool <name> <JSON> เช่น /tool read {\"file_path\":\"README.md\"}".to_string());
        lines.push("• เรียกเครื่องมืออื่น ๆ: /tool <name> <JSON>, ดูรายการและหมวดด้วย /tools".to_string());
        lines.push(format!(
            "ผู้ให้บริการปัจจุบัน: {provider}. หากต้องการสนทนาปลายเปิดด้วยโมเดลภาษา ให้ตั้ง PERSONAL_AGENT_PROVIDER=deepseek และ API key"
        ));
    } else {
        lines.push("Local mode — a tool-using personal assistant:".to_string());
        lines.push("• Math: \"solve x^2 - 5x + 6 = 0\" or /calc ...".to_string());
        lines.push(
            "• Astrology: \"bazi 1992-08-08 16:49\" or /astro bazi 1992-08-08 16:49".to_string(),
        );
        lines.push("• Knowledge: \"knowledge: research\" or /search research".to_string());
        lines.push("• Memory: \"remember that ...\" or /remember ...".to_string());
        lines.push("• Recall: \"what do you remember about ...\" or /memory ...".to_string());
        lines.push(
            "• Tasks: \"todo: buy milk\", \"my tasks\", /task list|add|done|delete".to_string(),
        );
        lines.push("• Time: \"what time is it\" or /time".to_string());
        lines.push(
            "• Profile: \"who am i\", /profile, \"my name is ...\" or /name <name>".to_string(),
        );
        lines.push("• Files/shell/web/browser: use /tool <name> <JSON>, e.g. /tool read {\"file_path\":\"README.md\"}".to_string());
        lines.push(
            "• More tools: /tool <name> <JSON>; list them with categories via /tools".to_string(),
        );
        lines.push(format!(
            "Current provider: {provider}. For open-ended conversation configure PERSONAL_AGENT_PROVIDER=deepseek with an API key."
        ));
    }
    lines.join("\n")
}

fn tools_text(engine: &AgentEngine, thai: bool) -> String {
    let mut lines = vec![localized(
        thai,
        "เครื่องมือที่เรียกใช้ได้ (ผ่าน /tool <name> <JSON>):",
        "Available tools (use /tool <name> <JSON>):",
    )];
    for spec in engine.registry.specs() {
        lines.push(format!(
            "- {} [{}]: {}",
            spec.name,
            spec.category(),
            truncate_chars(spec.description, 140)
        ));
    }
    lines.join("\n")
}

fn fallback_text(engine: &AgentEngine, thai: bool) -> String {
    let provider = engine.config.provider.as_str();
    let auth_failure = provider == "local";
    localized(
        thai,
        &format!(
            "โหมด local ยังไม่ใช่โมเดลภาษาสำหรับตอบคำถามปลายเปิด แต่ฉันเรียกใช้เครื่องมือจริงได้หลายอย่าง:\n- คำนวณ/แก้สมการ: \"solve x^2 - 5x + 6 = 0\"\n- ดูดวง: \"ดูดวง BaZi 1992-08-08 16:49\"\n- ค้นคลังความรู้: \"knowledge: research\"\n- จำ/ค้นความจำ: \"จำว่า ...\", \"what do you remember about ...\"\n- งาน: \"todo: ซื้อนม\", \"my tasks\"\nพิมพ์ /help เพื่อดูคำสั่งทั้งหมด{}",
            if auth_failure {
                "\nหากต้องการสนทนาอิสระ ให้ตั้งค่า PERSONAL_AGENT_PROVIDER=deepseek และ DEEPSEEK_API_KEY (หรือ OPENAI_API_KEY)"
            } else {
                ""
            }
        ),
        &format!(
            "Local mode is not a generative model for open-ended questions, but it can use real tools:\n- Math: \"solve x^2 - 5x + 6 = 0\"\n- Astrology: \"bazi 1992-08-08 16:49\"\n- Knowledge: \"knowledge: research\"\n- Memory: \"remember that ...\", \"what do you remember about ...\"\n- Tasks: \"todo: buy milk\", \"my tasks\"\nType /help for all commands.{}",
            if auth_failure {
                "\nFor open-ended conversation, configure PERSONAL_AGENT_PROVIDER=deepseek with DEEPSEEK_API_KEY (or OPENAI_API_KEY)."
            } else {
                ""
            }
        ),
    )
}

// ---------------------------------------------------------------------------
// Datetime extraction (best effort, no regex dependency)
// ---------------------------------------------------------------------------

fn extract_datetime(text: &str) -> Option<(String, bool)> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (index, raw) in tokens.iter().enumerate() {
        let token = raw.trim_matches(|ch: char| {
            matches!(
                ch,
                ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '|'
            )
        });
        // Handle 1992-08-08T16:49 directly.
        if let Some((date_part, time_part)) = token.split_once(['T', 't']) {
            if let (Some(date), Some(time)) =
                (parse_date_token(date_part), parse_time_token(time_part))
            {
                return Some((format!("{date} {time}"), true));
            }
        }
        if let Some(date) = parse_date_token(token) {
            let mut time = None;
            if index + 1 < tokens.len() {
                let next = tokens[index + 1].trim_matches(|ch: char| {
                    matches!(
                        ch,
                        ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''
                    )
                });
                if let Some(parsed) = parse_time_token(next) {
                    time = Some(parsed);
                }
            }
            return Some(match time {
                Some(time) => (format!("{date} {time}"), true),
                None => (date, false),
            });
        }
    }
    None
}

fn parse_date_token(token: &str) -> Option<String> {
    let token = token.trim();
    if token.is_empty()
        || token
            .chars()
            .any(|ch| !ch.is_ascii_digit() && !matches!(ch, '-' | '/' | '.'))
    {
        return None;
    }
    let parts: Vec<&str> = if token.contains('/') {
        token.split('/').collect()
    } else if token.contains('-') {
        token.split('-').collect()
    } else {
        return None;
    };
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let (year, month, day) = if parts[0].len() == 4 {
        (
            parts[0].parse::<i32>().ok()?,
            parts[1].parse::<u32>().ok()?,
            parts[2].parse::<u32>().ok()?,
        )
    } else if parts[2].len() == 2 || parts[2].len() == 4 {
        let day = parts[0].parse::<u32>().ok()?;
        let month = parts[1].parse::<u32>().ok()?;
        let mut year = parts[2].parse::<i32>().ok()?;
        if parts[2].len() == 2 {
            year += 2000;
        }
        (year, month, day)
    } else {
        return None;
    };
    // Buddhist Era years are common in Thai input.
    let year = if year >= 2400 { year - 543 } else { year };
    if !(1800..=2200).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if day == 0 || day > max_day {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn parse_time_token(token: &str) -> Option<String> {
    let token = token
        .trim()
        .trim_matches(|ch: char| matches!(ch, ',' | ';' | ')' | ']' | '.'));
    let token = token
        .strip_suffix("น.")
        .or_else(|| token.strip_suffix("น"))
        .unwrap_or(token)
        .trim();
    let parts: Vec<&str> = if token.contains(':') {
        token.split(':').collect()
    } else if token.contains('.') {
        token.split('.').collect()
    } else {
        return None;
    };
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let hour = parts[0].parse::<u32>().ok()?;
    let minute = parts[1].parse::<u32>().ok()?;
    if parts.len() == 3 {
        parts[2].parse::<u32>().ok()?;
    }
    if hour > 23 || minute > 59 || parts[0].len() > 2 || parts[1].len() > 2 {
        return None;
    }
    Some(format!("{hour:02}:{minute:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_common_date_formats() {
        assert_eq!(
            extract_datetime("ดูดวง bazi 1992-08-08 16:49"),
            Some(("1992-08-08 16:49".to_string(), true))
        );
        assert_eq!(
            extract_datetime("誕生日 08/08/1992 16.49"),
            Some(("1992-08-08 16:49".to_string(), true))
        );
        assert_eq!(
            extract_datetime("bazi 08/08/2535"),
            Some(("1992-08-08".to_string(), false))
        );
        assert_eq!(
            extract_datetime("1992-08-08T16:49"),
            Some(("1992-08-08 16:49".to_string(), true))
        );
        assert_eq!(extract_datetime("no date here"), None);
    }

    #[test]
    fn detects_math_intents() {
        assert_eq!(
            calc_intent("solve x^2 - 5x + 6 = 0"),
            Some(CalcStrength::Strong)
        );
        assert_eq!(calc_intent("what is 15% of 250?"), Some(CalcStrength::Weak));
        assert_eq!(calc_intent("1/3 + 1/4"), Some(CalcStrength::Weak));
        assert_eq!(calc_intent("hello there"), None);
        assert_eq!(calc_intent("what is the capital of France"), None);
    }

    #[test]
    fn strips_prefixes_and_slash_commands() {
        assert_eq!(strip_prefix_ci("Remember: tea", "remember:"), Some("tea"));
        assert_eq!(strip_prefix_ci("/calc 2+2", "/calc"), Some("2+2"));
        assert_eq!(strip_prefix_ci("hello", "/calc"), None);
    }

    #[test]
    fn recognizes_astrology_and_help_queries() {
        assert!(wants_astrology("ช่วยดูดวง bazi ให้หน่อย"));
        assert_eq!(
            detect_astrology_system("human design chart"),
            "human_design"
        );
        assert_eq!(detect_astrology_system("ดูดวง ba zi"), "bazi");
        assert!(is_help_query("what can you do?"));
        assert!(is_greeting("สวัสดี!"));
    }

    #[test]
    fn extracts_relative_time_phrases() {
        assert!(is_time_query("what time is it?"));
        assert!(is_time_query("วันนี้วันที่เท่าไหร่"));
        assert!(!is_time_query("sometimes"));
    }
}
