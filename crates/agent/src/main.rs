use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;

use agent::{AgentEngine, ChatRequest};
use agent_core::json::Json;
use agent_core::model::{MemoryKind, Task, TaskStatus, ToJson};
use agent_core::{AppConfig, AppError, Result};

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

#[derive(Debug, Default)]
struct CliOptions {
    config: AppConfig,
    agent_id: Option<String>,
    conversation_id: Option<String>,
    show_trace: bool,
    json: bool,
    command: Vec<String>,
}

fn run() -> Result<()> {
    let options = parse_options()?;
    if options.command.is_empty() {
        let engine = AgentEngine::open(options.config)?;
        return interactive(
            &engine,
            options.conversation_id,
            options.agent_id,
            options.show_trace,
            options.json,
        );
    }
    match options.command[0].as_str() {
        "help" | "--help" | "-h" => {
            print_help();
            return Ok(());
        }
        "version" | "--version" | "-V" => {
            println!("personal-agent {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    let engine = AgentEngine::open(options.config)?;
    let command: Vec<&str> = options.command.iter().map(String::as_str).collect();
    match command[0] {
        "chat" => interactive(
            &engine,
            options.conversation_id,
            options.agent_id,
            options.show_trace,
            options.json,
        ),
        "ask" => ask(
            &engine,
            &command[1..],
            options.conversation_id,
            options.agent_id,
            options.show_trace,
            options.json,
        ),
        "agents" => agents(&engine, &command[1..], options.json),
        "tools" => tools(&engine, options.json),
        "conversations" => conversations(&engine, &command[1..], options.json),
        "memories" => memories(&engine, &command[1..], options.json),
        "tasks" => tasks(&engine, &command[1..], options.json),
        "profile" => profile(&engine, &command[1..], options.json),
        "events" => events(&engine, &command[1..], options.json),
        "stats" => stats(&engine, options.json),
        other => Err(AppError::invalid(format!(
            "unknown command '{other}' (try --help)"
        ))),
    }
}

fn parse_options() -> Result<CliOptions> {
    let mut options = CliOptions {
        config: AppConfig::default(),
        ..Default::default()
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--home" => {
                options.config.home = PathBuf::from(take_value(&args, &mut index, "--home")?)
            }
            "--workspace" => {
                options.config.workspace =
                    PathBuf::from(take_value(&args, &mut index, "--workspace")?)
            }
            "--provider" => {
                options.config.provider =
                    take_value(&args, &mut index, "--provider")?.to_ascii_lowercase()
            }
            "--model" => options.config.model = Some(take_value(&args, &mut index, "--model")?),
            "--base-url" => {
                options.config.base_url = Some(take_value(&args, &mut index, "--base-url")?)
            }
            "--agent" => options.agent_id = Some(take_value(&args, &mut index, "--agent")?),
            "--conversation" => {
                options.conversation_id = Some(take_value(&args, &mut index, "--conversation")?)
            }
            "--trace" => options.show_trace = true,
            "--json" => options.json = true,
            "--version" | "-V" => {
                println!("personal-agent {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            _ if arg.starts_with("--") => {
                return Err(AppError::invalid(format!(
                    "unknown option '{arg}' (try --help)"
                )))
            }
            _ => {
                options.command = args[index..].to_vec();
                break;
            }
        }
        index += 1;
    }
    Ok(options)
}

fn take_value(args: &[String], index: &mut usize, name: &str) -> Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| AppError::invalid(format!("{name} requires a value")))
}

fn interactive(
    engine: &AgentEngine,
    mut conversation_id: Option<String>,
    mut agent_id: Option<String>,
    mut show_trace: bool,
    json_mode: bool,
) -> Result<()> {
    let terminal = io::stdin().is_terminal();
    if terminal {
        println!("Personal Agent — provider: {}", engine.config().provider);
        println!("Type /quit to exit, /new for a new conversation, /help for CLI help.");
        println!();
    }
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        if terminal {
            print!("you> ");
            let _ = io::stdout().flush();
        }
        line.clear();
        let read = input
            .read_line(&mut line)
            .map_err(|error| AppError::storage(format!("cannot read input: {error}")))?;
        if read == 0 {
            break;
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        match text {
            "/quit" | "/exit" => break,
            "/new" => {
                conversation_id = None;
                if terminal {
                    println!("[a new conversation will start on the next message]");
                }
                continue;
            }
            "/trace" => {
                show_trace = !show_trace;
                println!("[tool trace {}]", if show_trace { "on" } else { "off" });
                continue;
            }
            "/help" => {
                print_repl_help();
                continue;
            }
            _ => {}
        }
        if let Some(rest) = text.strip_prefix("/agent ") {
            let id = rest.trim();
            match engine.db().get_agent(id) {
                Ok(_) => {
                    agent_id = Some(id.to_string());
                    println!("[agent set to {id}]");
                }
                Err(error) => eprintln!("error: {error}"),
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("/conversation ") {
            let id = rest.trim().to_string();
            engine.db().get_conversation(&id)?;
            conversation_id = Some(id.clone());
            println!("[conversation set to {id}]");
            continue;
        }
        let is_new = conversation_id.is_none();
        let request = ChatRequest {
            message: text.to_string(),
            conversation_id: conversation_id.clone(),
            agent_id: agent_id.clone(),
        };
        match engine.chat(&request) {
            Ok(response) => {
                conversation_id = Some(response.conversation.id.clone());
                if is_new && terminal {
                    println!("[conversation {}]", response.conversation.id);
                }
                if show_trace {
                    print_trace(&response.tool_trace);
                }
                if json_mode {
                    println!("{}", response.to_json().pretty());
                } else {
                    println!("{}", response.reply.content);
                    println!();
                }
            }
            Err(error) => eprintln!("error: {error}"),
        }
    }
    Ok(())
}

fn ask(
    engine: &AgentEngine,
    args: &[&str],
    conversation_id: Option<String>,
    agent_id: Option<String>,
    show_trace: bool,
    json_mode: bool,
) -> Result<()> {
    let message = args.join(" ");
    if message.trim().is_empty() {
        return Err(AppError::invalid("ask requires a message"));
    }
    let response = engine.chat(&ChatRequest {
        message,
        conversation_id,
        agent_id,
    })?;
    if show_trace {
        print_trace(&response.tool_trace);
    }
    if json_mode {
        println!("{}", response.to_json().pretty());
    } else {
        println!("{}", response.reply.content);
    }
    Ok(())
}

fn agents(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    if args.first() == Some(&"show") {
        let id = args
            .get(1)
            .ok_or_else(|| AppError::invalid("agents show requires an id"))?;
        let agent = engine.db().get_agent(id)?;
        if json_mode {
            println!(
                "{}",
                Json::object_from([("agent", agent.to_json())]).pretty()
            );
        } else {
            print_agent(&agent);
        }
        return Ok(());
    }
    let agents = engine.db().list_agents()?;
    if json_mode {
        println!(
            "{}",
            Json::object_from([("agents", agents.to_json())]).pretty()
        );
    } else {
        for agent in &agents {
            println!(
                "- {} ({}){}",
                agent.id,
                agent.name,
                if agent.enabled { "" } else { " [disabled]" }
            );
            println!("  tools: {}", agent.tools.join(", "));
        }
    }
    Ok(())
}

fn print_agent(agent: &agent_core::model::AgentDefinition) {
    println!("id: {}", agent.id);
    println!("name: {}", agent.name);
    println!("description: {}", agent.description);
    println!("tools: {}", agent.tools.join(", "));
    println!("model: {}", agent.model.as_deref().unwrap_or("(default)"));
    println!("enabled: {}", agent.enabled);
    if !agent.system_prompt.trim().is_empty() {
        println!("\nsystem prompt:\n{}", agent.system_prompt);
    }
}

fn tools(engine: &AgentEngine, json_mode: bool) -> Result<()> {
    let specs = engine.registry().specs();
    if json_mode {
        let values: Vec<Json> = specs.iter().map(|spec| spec.to_json()).collect();
        println!(
            "{}",
            Json::object_from([("tools", Json::Array(values))]).pretty()
        );
    } else {
        for spec in &specs {
            println!("- {}: {}", spec.name, spec.description);
        }
    }
    Ok(())
}

fn conversations(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    if args.first() == Some(&"show") {
        let id = args
            .get(1)
            .ok_or_else(|| AppError::invalid("conversations show requires an id"))?;
        let conversation = engine.db().get_conversation(id)?;
        if json_mode {
            println!("{}", conversation.to_json().pretty());
        } else {
            println!("{} — {}", conversation.id, conversation.title);
            println!(
                "created: {} | updated: {}",
                conversation.created_at, conversation.updated_at
            );
            println!();
            for message in &conversation.messages {
                println!(
                    "[{}]{}",
                    message.role,
                    if let Some(agent) = &message.agent {
                        format!(" ({agent})")
                    } else {
                        String::new()
                    }
                );
                println!("{}", message.content);
                println!();
            }
        }
        return Ok(());
    }
    let conversations = engine.db().list_conversations()?;
    if json_mode {
        let summaries: Vec<Json> = conversations
            .iter()
            .map(|conversation| conversation.summary_json())
            .collect();
        println!(
            "{}",
            Json::object_from([("conversations", Json::Array(summaries))]).pretty()
        );
    } else {
        for conversation in &conversations {
            println!(
                "- {} | {} | {} messages | {}",
                conversation.id,
                conversation.title,
                conversation.messages.len(),
                conversation.updated_at
            );
        }
    }
    Ok(())
}

fn memories(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    match args.first().copied() {
        Some("search") => {
            let query = args[1..].join(" ");
            let hits = engine.db().search_memories(&query, 20)?;
            if json_mode {
                let hits_json: Vec<Json> = hits
                    .iter()
                    .map(|hit| {
                        Json::object_from([
                            ("memory", hit.memory.to_json()),
                            ("score", Json::from(hit.score)),
                        ])
                    })
                    .collect();
                println!(
                    "{}",
                    Json::object_from([("hits", Json::Array(hits_json))]).pretty()
                );
            } else if hits.is_empty() {
                println!("No memories matched '{query}'.");
            } else {
                for hit in &hits {
                    print_memory(&hit.memory);
                    println!("  score: {:.2}", hit.score);
                }
            }
        }
        Some("add") => {
            let (kind, importance, tags, content) = parse_memory_flags(&args[1..])?;
            let memory =
                engine
                    .db()
                    .add_memory(kind, content, tags, importance, Some("cli".into()))?;
            if json_mode {
                println!("{}", memory.to_json().pretty());
            } else {
                println!("saved memory {} ({})", memory.id, memory.kind);
            }
        }
        Some("delete") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("memories delete requires an id"))?;
            let memory = engine.db().delete_memory(id)?;
            println!("deleted memory {}", memory.id);
        }
        Some("show") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("memories show requires an id"))?;
            let memory = engine.db().get_memory(id)?;
            if json_mode {
                println!("{}", memory.to_json().pretty());
            } else {
                print_memory(&memory);
            }
        }
        _ => {
            let include_archived = args.contains(&"--all");
            let memories = engine.db().list_memories(include_archived)?;
            if json_mode {
                println!(
                    "{}",
                    Json::object_from([("memories", memories.to_json())]).pretty()
                );
            } else if memories.is_empty() {
                println!("No memories saved yet.");
            } else {
                for memory in &memories {
                    print_memory(memory);
                }
            }
        }
    }
    Ok(())
}

fn parse_memory_flags(args: &[&str]) -> Result<(MemoryKind, u8, Vec<String>, String)> {
    let mut kind = MemoryKind::Fact;
    let mut importance = 3u8;
    let mut tags = Vec::new();
    let mut content = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index] {
            "--kind" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--kind requires a value"))?;
                kind = value.parse()?;
            }
            "--importance" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--importance requires a value"))?;
                importance = value
                    .parse::<u8>()
                    .map_err(|_| AppError::invalid("--importance must be 1-5"))?
                    .clamp(1, 5);
            }
            "--tags" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--tags requires a value"))?;
                tags.extend(value.split(',').map(|tag| tag.trim().to_string()));
            }
            value => content.push(value),
        }
        index += 1;
    }
    let content = content.join(" ");
    if content.trim().is_empty() {
        return Err(AppError::invalid("memories add requires content"));
    }
    Ok((kind, importance, tags, content))
}

fn print_memory(memory: &agent_core::model::Memory) {
    println!(
        "- [{}] ({}, {}/5) {}{}",
        memory.id,
        memory.kind,
        memory.importance,
        memory.content,
        if memory.archived { " [archived]" } else { "" }
    );
    if !memory.tags.is_empty() {
        println!("  tags: {}", memory.tags.join(", "));
    }
}

fn tasks(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    match args.first().copied() {
        Some("list") => {
            let status = args
                .get(1)
                .map(|value| value.parse::<TaskStatus>())
                .transpose()?;
            let tasks = engine.db().list_tasks(status)?;
            if json_mode {
                println!(
                    "{}",
                    Json::object_from([("tasks", tasks.to_json())]).pretty()
                );
            } else if tasks.is_empty() {
                println!("No tasks found.");
            } else {
                for task in &tasks {
                    print_task(task);
                }
            }
        }
        Some("add") => {
            let (task, title) = parse_task_flags(&args[1..])?;
            let task = engine.db().create_task(task)?;
            let _ = title;
            if json_mode {
                println!("{}", task.to_json().pretty());
            } else {
                println!("created task {}", task.id);
                print_task(&task);
            }
        }
        Some("done") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("tasks done requires an id"))?;
            let task = engine.db().set_task_status(id, TaskStatus::Done)?;
            if json_mode {
                println!("{}", task.to_json().pretty());
            } else {
                print_task(&task);
            }
        }
        Some("delete") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("tasks delete requires an id"))?;
            let task = engine.db().delete_task(id)?;
            println!("deleted task {}", task.id);
        }
        Some("show") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("tasks show requires an id"))?;
            let task = engine.db().get_task(id)?;
            if json_mode {
                println!("{}", task.to_json().pretty());
            } else {
                print_task(&task);
                if !task.details.trim().is_empty() {
                    println!("  details: {}", task.details);
                }
            }
        }
        Some("status") => {
            let id = args
                .get(1)
                .ok_or_else(|| AppError::invalid("tasks status requires an id"))?;
            let status = args
                .get(2)
                .ok_or_else(|| AppError::invalid("tasks status requires a status"))?
                .parse::<TaskStatus>()?;
            let task = engine.db().set_task_status(id, status)?;
            if json_mode {
                println!("{}", task.to_json().pretty());
            } else {
                print_task(&task);
            }
        }
        None => {
            let tasks = engine.db().list_tasks(None)?;
            if json_mode {
                println!(
                    "{}",
                    Json::object_from([("tasks", tasks.to_json())]).pretty()
                );
            } else if tasks.is_empty() {
                println!("No tasks found.");
            } else {
                for task in &tasks {
                    print_task(task);
                }
            }
        }
        Some(other) => {
            return Err(AppError::invalid(format!(
                "unknown tasks command '{other}' (use list, add, done, delete, show, status)"
            )))
        }
    }
    Ok(())
}

fn parse_task_flags(args: &[&str]) -> Result<(Task, String)> {
    let mut priority = 2u8;
    let mut due = None;
    let mut details = String::new();
    let mut status = TaskStatus::Todo;
    let mut title_parts = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index] {
            "--priority" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--priority requires a value"))?;
                priority = value
                    .parse::<u8>()
                    .map_err(|_| AppError::invalid("--priority must be 1-3"))?
                    .clamp(1, 3);
            }
            "--due" => {
                index += 1;
                due = Some(
                    args.get(index)
                        .ok_or_else(|| AppError::invalid("--due requires a value"))?
                        .to_string(),
                );
            }
            "--details" => {
                index += 1;
                details = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--details requires a value"))?
                    .to_string();
            }
            "--status" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| AppError::invalid("--status requires a value"))?;
                status = value.parse()?;
            }
            value => title_parts.push(value),
        }
        index += 1;
    }
    let title = title_parts.join(" ");
    if title.trim().is_empty() {
        return Err(AppError::invalid("tasks add requires a title"));
    }
    let mut task = Task::new(title.clone());
    task.priority = priority;
    task.due = due;
    task.details = details;
    task.status = status;
    Ok((task, title))
}

fn print_task(task: &agent_core::model::Task) {
    println!(
        "- [{}] {} (id: {}, priority {}/3{})",
        task.status,
        task.title,
        task.id,
        task.priority,
        task.due
            .as_ref()
            .map(|due| format!(", due {due}"))
            .unwrap_or_default()
    );
    if !task.tags.is_empty() {
        println!("  tags: {}", task.tags.join(", "));
    }
}

fn profile(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    match args.first().copied() {
        Some("show") | None => {
            let profile = engine.db().profile()?;
            if json_mode {
                println!("{}", profile.to_json().pretty());
            } else {
                print_profile(&profile);
            }
        }
        Some("set") => {
            let field = args
                .get(1)
                .ok_or_else(|| AppError::invalid("profile set requires a field"))?;
            let value = args[2..].join(" ");
            if value.trim().is_empty() {
                return Err(AppError::invalid("profile set requires a value"));
            }
            let mut profile = engine.db().profile()?;
            match *field {
                "name" => profile.name = value.trim().to_string(),
                "timezone" => profile.timezone = value.trim().to_string(),
                "locale" => profile.locale = value.trim().to_string(),
                "bio" => profile.bio = value,
                "birth-date" | "birth_date" => profile.birth_date = Some(value.trim().to_string()),
                "birth-time" | "birth_time" => profile.birth_time = Some(value.trim().to_string()),
                "birth-place" | "birth_place" => {
                    profile.birth_place = Some(value.trim().to_string())
                }
                "latitude" => {
                    profile.latitude = Some(parse_f64(&value, field)?);
                }
                "longitude" => {
                    profile.longitude = Some(parse_f64(&value, field)?);
                }
                other => {
                    return Err(AppError::invalid(format!(
                        "unknown profile field '{other}'"
                    )))
                }
            }
            let profile = engine.db().update_profile(profile)?;
            if json_mode {
                println!("{}", profile.to_json().pretty());
            } else {
                println!("profile updated");
            }
        }
        Some("preference") => {
            let key = args
                .get(1)
                .ok_or_else(|| AppError::invalid("profile preference requires a key"))?;
            let value = args[2..].join(" ");
            if value.trim().is_empty() {
                return Err(AppError::invalid("profile preference requires a value"));
            }
            let mut profile = engine.db().profile()?;
            profile.preferences.insert(key.to_string(), value);
            let profile = engine.db().update_profile(profile)?;
            if json_mode {
                println!("{}", profile.to_json().pretty());
            } else {
                println!("preference saved");
            }
        }
        Some(other) => {
            return Err(AppError::invalid(format!(
                "unknown profile command '{other}' (use show, set, preference)"
            )))
        }
    }
    Ok(())
}

fn parse_f64(value: &str, field: &str) -> Result<f64> {
    value
        .trim()
        .parse::<f64>()
        .map_err(|_| AppError::invalid(format!("{field} must be a number")))
}

fn print_profile(profile: &agent_core::model::Profile) {
    println!("name: {}", profile.name);
    println!("timezone: {}", profile.timezone);
    println!("locale: {}", profile.locale);
    if let Some(date) = &profile.birth_date {
        println!("birth date: {date}");
    }
    if let Some(time) = &profile.birth_time {
        println!("birth time: {time}");
    }
    if let Some(place) = &profile.birth_place {
        println!("birth place: {place}");
    }
    if let Some(latitude) = profile.latitude {
        println!("latitude: {latitude}");
    }
    if let Some(longitude) = profile.longitude {
        println!("longitude: {longitude}");
    }
    if !profile.bio.trim().is_empty() {
        println!("bio: {}", profile.bio);
    }
    if !profile.preferences.is_empty() {
        println!("preferences:");
        for (key, value) in &profile.preferences {
            println!("  {key} = {value}");
        }
    }
}

fn events(engine: &AgentEngine, args: &[&str], json_mode: bool) -> Result<()> {
    let limit = args
        .first()
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| AppError::invalid("event limit must be a number"))
        })
        .transpose()?
        .unwrap_or(50);
    let events = engine.db().list_events(limit)?;
    if json_mode {
        println!(
            "{}",
            Json::object_from([("events", events.to_json())]).pretty()
        );
    } else {
        for event in &events {
            println!("{} [{}] {}", event.created_at, event.kind, event.summary);
        }
    }
    Ok(())
}

fn stats(engine: &AgentEngine, json_mode: bool) -> Result<()> {
    let stats = engine.db().stats()?;
    if json_mode {
        println!("{}", stats.to_json().pretty());
    } else {
        println!("conversations: {}", stats.conversations);
        println!("messages: {}", stats.messages);
        println!("memories: {}", stats.memories);
        println!("open tasks: {}", stats.open_tasks);
        println!("done tasks: {}", stats.done_tasks);
        println!("agents: {}", stats.agents);
        println!("events: {}", stats.events);
    }
    Ok(())
}

fn print_trace(trace: &[Json]) {
    if trace.is_empty() {
        return;
    }
    let summary: Vec<String> = trace
        .iter()
        .map(|entry| {
            format!(
                "{}:{}",
                entry.get_str("name").unwrap_or("?"),
                if entry.get_bool("ok").unwrap_or(false) {
                    "ok"
                } else {
                    "failed"
                }
            )
        })
        .collect();
    eprintln!("[tools: {}]", summary.join(", "));
}

fn print_help() {
    println!(
        "personal-agent {} — local-first personal AI agent\n\n\
USAGE:\n  personal-agent [OPTIONS] [COMMAND]\n\n\
COMMANDS:\n  chat                 Interactive chat (default when no command is given)\n  ask <message...>     One-shot message; prints the reply\n  agents [show <id>]   List or inspect agent definitions\n  tools                List available tools\n  conversations [show <id>]\n                       List conversations or print one\n  memories [list | add | search <q> | show <id> | delete <id>]\n  tasks [list [status] | add <title...> | done <id> | delete <id> | status <id> <status>]\n  profile [show | set <field> <value...> | preference <key> <value...>]\n  events [limit]       Recent activity\n  stats                Database statistics\n\n\
OPTIONS:\n  --home <DIR>          Data directory (default: .personal-agent or PERSONAL_AGENT_HOME)\n  --workspace <DIR>     Directory for file, shell and git tools (default: cwd or PERSONAL_AGENT_WORKSPACE)\n  --provider <NAME>     local (default) | deepseek | openai | openai-compatible | ollama\n  --model <MODEL>       Model override for remote providers\n  --base-url <URL>      Base URL for an OpenAI-compatible provider\n  --agent <ID>          Agent used by chat/ask\n  --conversation <ID>   Continue an existing conversation\n  --trace               Show tool calls\n  --json                Machine-readable JSON output\n  -h, --help            Show this help\n  -V, --version         Show version\n\n\
Remote providers need an API key in PERSONAL_AGENT_API_KEY (or\n\
DEEPSEEK_API_KEY / OPENAI_API_KEY) and the curl executable.\n\
Serve the HTTP API with `cargo run -p api --bin agentd`.\n\
Inside chat: /quit, /new, /agent <id>, /conversation <id>, /trace, /help.",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_repl_help() {
    println!(
        "REPL commands:\n  /quit or /exit   leave\n  /new             start a fresh conversation\n  /agent <id>      switch agent\n  /conversation <id>  continue an existing conversation\n  /trace           toggle tool trace\n  /help            this help\n\
Anything else is sent to the agent. The agent understands slash commands such as /tools, /calc,\n\
/astro, /remember, /memory, /search, /task, /time, /profile and /name."
    );
}
