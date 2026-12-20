use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use agent_core::json::Json;
use agent_core::model::Message;
use agent_core::time::now_unix_millis;
use database::Database;
use knowledge::{install_defaults, KnowledgeBase};
use tools::{
    SubagentRequest, SubagentResult, SubagentRunner, ToolContext, ToolRegistry, ToolResult,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    root: PathBuf,
    home: PathBuf,
    workspace: PathBuf,
    db: Database,
    kb: KnowledgeBase,
}

impl TestEnv {
    fn new(label: &str) -> Self {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
        fs::create_dir_all(&base).unwrap();
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = base.join(format!(
            "extended-{label}-{}-{}-{}",
            std::process::id(),
            now_unix_millis(),
            count
        ));
        let home = root.join("home");
        let workspace = root.join("workspace");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&workspace).unwrap();
        let db = Database::open(&home).unwrap();
        let kb = KnowledgeBase::open(db.knowledge_root()).unwrap();
        install_defaults(&kb, false).unwrap();
        TestEnv {
            root,
            home,
            workspace,
            db,
            kb,
        }
    }

    fn context(&self) -> ToolContext<'_> {
        ToolContext::new(&self.db, Some(&self.kb), &self.workspace, &self.home)
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn object<const N: usize>(pairs: [(&str, Json); N]) -> Json {
    Json::object_from(pairs)
}

fn call(env: &TestEnv, name: &str, input: Json) -> ToolResult {
    let registry = ToolRegistry::new();
    let context = env.context();
    registry.call(&context, name, &input)
}

fn assert_ok(result: &ToolResult) {
    assert!(
        result.ok,
        "tool {} failed: {}",
        result.name,
        result.error.clone().unwrap_or_default()
    );
}

struct TestServer {
    url: String,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TestServer {
    fn start(body: &str, content_type: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let body = body.to_string();
        let content_type = content_type.to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(AtomicUsize::new(0));
        let thread_stop = Arc::clone(&stop);
        let thread_requests = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !thread_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut buffer = [0u8; 8192];
                        let _ = stream.read(&mut buffer);
                        thread_requests.fetch_add(1, Ordering::Relaxed);
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });
        TestServer {
            url: format!("http://{address}"),
            requests,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[test]
fn file_tools_roundtrip_and_respect_the_workspace() {
    let env = TestEnv::new("files");
    let write = call(
        &env,
        "write",
        object([
            ("file_path", Json::from("notes/hello.txt")),
            ("content", Json::from("alpha\nbeta\n")),
        ]),
    );
    assert_ok(&write);
    assert_eq!(
        fs::read_to_string(env.workspace.join("notes/hello.txt")).unwrap(),
        "alpha\nbeta\n"
    );

    let read = call(
        &env,
        "read",
        object([
            ("file_path", Json::from("notes/hello.txt")),
            ("offset", Json::from(2)),
            ("limit", Json::from(1)),
        ]),
    );
    assert_ok(&read);
    assert!(read.content.contains("2\tbeta"));
    assert_eq!(read.data.get_usize("total_lines"), Some(2));

    let edit = call(
        &env,
        "edit",
        object([
            ("file_path", Json::from("notes/hello.txt")),
            ("old_string", Json::from("beta")),
            ("new_string", Json::from("gamma")),
        ]),
    );
    assert_ok(&edit);
    assert_eq!(
        fs::read_to_string(env.workspace.join("notes/hello.txt")).unwrap(),
        "alpha\ngamma\n"
    );
    let ambiguous = call(
        &env,
        "edit",
        object([
            ("file_path", Json::from("notes/hello.txt")),
            ("old_string", Json::from("a")),
            ("new_string", Json::from("A")),
        ]),
    );
    assert!(!ambiguous.ok);
    assert!(ambiguous
        .error
        .unwrap_or_default()
        .contains("occurs 4 times"));

    let glob = call(
        &env,
        "glob",
        object([
            ("pattern", Json::from("**/*.txt")),
            ("path", Json::from("notes")),
        ]),
    );
    assert_ok(&glob);
    assert!(glob.content.contains("notes/hello.txt"));

    let grep = call(
        &env,
        "grep",
        object([
            ("pattern", Json::from("gamm.")),
            ("path", Json::from("notes")),
            ("include", Json::from("*.txt")),
        ]),
    );
    assert_ok(&grep);
    assert!(grep.content.contains("2: gamma"));

    let contents = call(
        &env,
        "contents",
        object([("path", Json::from(".")), ("depth", Json::from(2))]),
    );
    assert_ok(&contents);
    assert!(contents.content.contains("notes/"));
    assert!(contents.content.contains("hello.txt"));

    fs::write(env.root.join("outside.txt"), "secret").unwrap();
    let escaped = call(
        &env,
        "read",
        object([("file_path", Json::from("../outside.txt"))]),
    );
    assert!(!escaped.ok);
    assert!(escaped
        .error
        .unwrap_or_default()
        .contains("outside the workspace"));
}

#[test]
fn patch_supports_add_update_move_and_delete() {
    let env = TestEnv::new("patch");
    let write = call(
        &env,
        "write",
        object([
            ("file_path", Json::from("base.txt")),
            ("content", Json::from("one\ntwo\nthree\n")),
        ]),
    );
    assert_ok(&write);
    let patch = r#"*** Begin Patch
*** Add File: patch/new.txt
+hello
+world
*** Update File: base.txt
@@
 one
-two
+TWO
 three
*** End Patch"#;
    let applied = call(&env, "patch", object([("input", Json::from(patch))]));
    assert_ok(&applied);
    assert_eq!(
        fs::read_to_string(env.workspace.join("base.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    assert_eq!(
        fs::read_to_string(env.workspace.join("patch/new.txt")).unwrap(),
        "hello\nworld"
    );

    let second = r#"*** Begin Patch
*** Update File: patch/new.txt
*** Move to: patch/moved.txt
*** Delete File: base.txt
*** End Patch"#;
    let moved = call(&env, "patch", object([("input", Json::from(second))]));
    assert_ok(&moved);
    assert!(!env.workspace.join("base.txt").exists());
    assert!(!env.workspace.join("patch/new.txt").exists());
    assert_eq!(
        fs::read_to_string(env.workspace.join("patch/moved.txt")).unwrap(),
        "hello\nworld"
    );

    let bad = r#"*** Begin Patch
*** Update File: patch/moved.txt
@@
 absent
-line
+LINE
*** End Patch"#;
    let rejected = call(&env, "patch", object([("input", Json::from(bad))]));
    assert!(!rejected.ok);
    assert!(rejected.error.unwrap_or_default().contains("did not match"));
}

#[test]
fn shell_reports_exit_code_and_run_directory() {
    let env = TestEnv::new("shell");
    fs::create_dir_all(env.workspace.join("notes")).unwrap();
    let result = call(
        &env,
        "shell",
        object([
            ("command", Json::from("echo shell-ok")),
            ("workdir", Json::from("notes")),
        ]),
    );
    assert_ok(&result);
    assert_eq!(result.data.get_i64("exit_code"), Some(0));
    assert_eq!(result.data.get_str("cwd"), Some("notes"));
    assert!(result.content.contains("shell-ok"));

    let outside = call(
        &env,
        "shell",
        object([
            ("command", Json::from("echo nope")),
            ("workdir", Json::from("..")),
        ]),
    );
    assert!(!outside.ok);
}

#[test]
fn web_fetch_and_image_generation_work_locally() {
    let env = TestEnv::new("web-image");
    let html = "<html><head><title>Local Probe</title><script>bad()</script></head><body><h1>Hello from test server</h1><p>Second paragraph</p></body></html>";
    let server = TestServer::start(html, "text/html; charset=utf-8");
    let fetched = call(
        &env,
        "webfetch",
        object([("url", Json::from(format!("{}/page", server.url)))]),
    );
    assert_ok(&fetched);
    assert!(server.requests.load(Ordering::Relaxed) > 0);
    assert!(fetched.content.contains("Hello from test server"));
    assert!(fetched.content.contains("Title: Local Probe"));
    assert!(!fetched.content.contains("bad()"));

    let remote_configured = [
        "PERSONAL_AGENT_IMAGE_API_URL",
        "PERSONAL_AGENT_IMAGE_PROVIDER",
    ]
    .iter()
    .any(|name| {
        std::env::var(name)
            .ok()
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
    });
    if !remote_configured {
        let generated = call(
            &env,
            "image_generate",
            object([
                ("prompt", Json::from("A calm sea at sunset")),
                ("size", Json::from("512x512")),
            ]),
        );
        assert_ok(&generated);
        assert_eq!(generated.data.get_str("provider"), Some("local-svg"));
        let path = generated.data.get_str("path").unwrap();
        let svg = fs::read_to_string(path).unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("calm sea at sunset"));
    }
}

#[test]
fn questions_skills_and_sessions_work() {
    let env = TestEnv::new("interaction");
    let question = call(
        &env,
        "question",
        object([("question", Json::from("Proceed with the plan?"))]),
    );
    assert_ok(&question);
    assert_eq!(question.data.get_str("status"), Some("awaiting_user_reply"));
    assert!(question.content.contains("Proceed with the plan?"));
    assert!(!env.db.list_events(10).unwrap().is_empty());

    let list = call(&env, "skill", object([("action", Json::from("list"))]));
    assert_ok(&list);
    assert!(list.content.contains("skills/prompt-engineering"));
    let loaded = call(
        &env,
        "skill",
        object([
            ("action", Json::from("load")),
            ("name", Json::from("prompt-engineering")),
        ]),
    );
    assert_ok(&loaded);
    assert!(loaded.content.contains("Prompt Engineering"));
    let searched = call(
        &env,
        "skill",
        object([
            ("action", Json::from("search")),
            ("query", Json::from("prompt")),
        ]),
    );
    assert_ok(&searched);
    assert!(searched.content.contains("skills/prompt-engineering"));

    let conversation = env.db.create_conversation("Session Test", None).unwrap();
    env.db
        .add_message(&conversation.id, Message::user("find this needle"))
        .unwrap();
    let sessions = call(&env, "sessions", object([("action", Json::from("list"))]));
    assert_ok(&sessions);
    assert!(sessions.content.contains(&conversation.id));
    let found = call(
        &env,
        "sessions",
        object([
            ("action", Json::from("search")),
            ("query", Json::from("needle")),
        ]),
    );
    assert_ok(&found);
    assert!(found.content.contains("Session Test"));
    let renamed = call(
        &env,
        "sessions",
        object([
            ("action", Json::from("rename")),
            ("id", Json::from(&conversation.id)),
            ("title", Json::from("Renamed Session")),
        ]),
    );
    assert_ok(&renamed);
    assert_eq!(
        env.db.get_conversation(&conversation.id).unwrap().title,
        "Renamed Session"
    );
    let delete_without_confirm = call(
        &env,
        "sessions",
        object([
            ("action", Json::from("delete")),
            ("id", Json::from(&conversation.id)),
        ]),
    );
    assert!(!delete_without_confirm.ok);
    let deleted = call(
        &env,
        "sessions",
        object([
            ("action", Json::from("delete")),
            ("id", Json::from(&conversation.id)),
            ("confirm", Json::from(true)),
        ]),
    );
    assert_ok(&deleted);
    assert!(env.db.get_conversation(&conversation.id).is_err());
}

struct TestRunner;

impl SubagentRunner for TestRunner {
    fn run(&self, request: &SubagentRequest) -> agent_core::Result<SubagentResult> {
        Ok(SubagentResult {
            content: format!("delegated: {}", request.prompt),
            conversation_id: Some("sub-conv".to_string()),
            agent_id: request.agent_id.clone(),
        })
    }
}

#[test]
fn execute_and_subagent_bridge_work() {
    let env = TestEnv::new("automation");
    let registry = ToolRegistry::new();
    let plan = object([(
        "steps",
        Json::Array(vec![
            object([
                ("tool", Json::from("calculator")),
                ("input", object([("query", Json::from("6*7"))])),
                ("label", Json::from("multiply")),
            ]),
            object([("tool", Json::from("time")), ("input", Json::object())]),
        ]),
    )]);
    let context = env.context();
    let executed = registry.call(&context, "execute", &plan);
    assert_ok(&executed);
    assert_eq!(executed.data.get_bool("ok"), Some(true));
    assert_eq!(executed.data.get_usize("executed"), Some(2));
    assert!(executed.content.contains("42"));

    let allowed: Vec<String> = ["execute", "calculator"]
        .iter()
        .map(|name| name.to_string())
        .collect();
    let restricted = context.with_allowed_tools(&allowed);
    let denied_plan = object([(
        "steps",
        Json::Array(vec![
            object([
                ("tool", Json::from("calculator")),
                ("input", object([("query", Json::from("1+1"))])),
            ]),
            object([
                ("tool", Json::from("read")),
                ("input", object([("file_path", Json::from("nope.txt"))])),
            ]),
        ]),
    )]);
    let denied = registry.call(&restricted, "execute", &denied_plan);
    assert_ok(&denied);
    assert_eq!(denied.data.get_bool("ok"), Some(false));
    let results = denied.data.get_array("results").unwrap();
    assert_eq!(results.len(), 2);
    assert!(!results[1].get_bool("ok").unwrap_or(true));
    assert!(results[1]
        .get_str("error")
        .unwrap_or_default()
        .contains("not enabled"));

    let runner = TestRunner;
    let delegated_context = env.context().with_subagent(&runner).with_agent("worker");
    let delegated = registry.call(
        &delegated_context,
        "subagent",
        &object([("prompt", Json::from("investigate the question"))]),
    );
    assert_ok(&delegated);
    assert!(delegated
        .content
        .contains("delegated: investigate the question"));
    assert_eq!(delegated.data.get_str("agent_id"), Some("worker"));
}

#[test]
fn extensions_catalog_lists_tools_and_assets() {
    let env = TestEnv::new("extensions");
    let catalog = call(&env, "extensions", object([]));
    assert_ok(&catalog);
    assert!(catalog.content.contains("Native tool extensions"));
    assert!(catalog.content.contains("Automation"));
    assert!(catalog.content.contains("Files"));
    let tools = call(
        &env,
        "extensions",
        object([("action", Json::from("tools"))]),
    );
    assert_ok(&tools);
    assert!(tools.content.contains("browser"));
    assert!(tools.content.contains("webfetch"));
    let search = call(
        &env,
        "extensions",
        object([
            ("action", Json::from("search")),
            ("query", Json::from("research")),
        ]),
    );
    assert_ok(&search);
    assert!(search.content.contains("prompts/deep-research-analyst"));
    let asset = call(
        &env,
        "extensions",
        object([
            ("action", Json::from("get")),
            ("id", Json::from("skills/prompt-engineering")),
        ]),
    );
    assert_ok(&asset);
    assert!(asset.content.contains("Prompt Engineering"));
    let seeded = call(
        &env,
        "extensions",
        object([("action", Json::from("install_defaults"))]),
    );
    assert_ok(&seeded);
    assert!(seeded.content.contains("already installed"));
}

#[test]
fn worktrees_manage_a_git_repository() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let env = TestEnv::new("worktrees");
    let init = Command::new("git")
        .args(["init"])
        .current_dir(&env.workspace)
        .output()
        .unwrap();
    assert!(init.status.success(), "git init failed");
    let commit = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ])
        .current_dir(&env.workspace)
        .output()
        .unwrap();
    assert!(commit.status.success(), "git commit failed");

    let listed = call(&env, "worktrees", object([]));
    assert_ok(&listed);
    assert!(listed.content.contains("worktree"));
    let created = call(
        &env,
        "worktrees",
        object([
            ("action", Json::from("create")),
            ("path", Json::from("wt-feature")),
            ("branch", Json::from("feature-x")),
        ]),
    );
    assert_ok(&created);
    assert!(env.workspace.join("wt-feature").is_dir());
    let listed = call(&env, "worktrees", object([]));
    assert_ok(&listed);
    assert!(listed.content.contains("wt-feature"));
    let removed = call(
        &env,
        "worktrees",
        object([
            ("action", Json::from("remove")),
            ("path", Json::from("wt-feature")),
        ]),
    );
    assert_ok(&removed);
    assert!(!env.workspace.join("wt-feature").exists());
}

#[test]
fn browser_renders_a_local_page() {
    let env = TestEnv::new("browser");
    let html = "<html><head><title>Headless Probe</title></head><body><h1>Rendered by a browser</h1><p>Hello</p></body></html>";
    let server = TestServer::start(html, "text/html; charset=utf-8");
    let result = call(
        &env,
        "browser",
        object([
            ("action", Json::from("text")),
            ("url", Json::from(format!("{}/page", server.url))),
        ]),
    );
    if !result.ok
        && result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("no Chrome/Edge/Chromium browser")
    {
        return;
    }
    assert_ok(&result);
    assert!(server.requests.load(Ordering::Relaxed) > 0);
    assert!(result.content.contains("Rendered by a browser"));
    assert!(result.content.contains("Headless Probe"));
}
