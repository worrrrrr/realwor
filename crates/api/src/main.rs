use std::sync::Arc;

use agent::AgentEngine;
use agent_core::AppConfig;

fn main() {
    let mut config = AppConfig::default();
    let mut args = std::env::args().skip(1);
    let mut port_override = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-V" => {
                println!("agentd {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--home" => {
                if let Some(value) = args.next() {
                    config.home = value.into();
                } else {
                    eprintln!("--home requires a directory");
                    std::process::exit(2);
                }
            }
            "--workspace" => {
                if let Some(value) = args.next() {
                    config.workspace = value.into();
                } else {
                    eprintln!("--workspace requires a directory");
                    std::process::exit(2);
                }
            }
            "--host" => {
                if let Some(value) = args.next() {
                    config.host = value;
                } else {
                    eprintln!("--host requires a value");
                    std::process::exit(2);
                }
            }
            "--port" => {
                if let Some(value) = args.next() {
                    match value.parse::<u16>() {
                        Ok(port) => port_override = Some(port),
                        Err(_) => {
                            eprintln!("invalid port '{value}'");
                            std::process::exit(2);
                        }
                    }
                } else {
                    eprintln!("--port requires a value");
                    std::process::exit(2);
                }
            }
            "--provider" => {
                if let Some(value) = args.next() {
                    config.provider = value.to_ascii_lowercase();
                } else {
                    eprintln!("--provider requires a value");
                    std::process::exit(2);
                }
            }
            other => {
                eprintln!("unknown argument '{other}' (try --help)");
                std::process::exit(2);
            }
        }
    }
    if let Some(port) = port_override {
        config.port = port;
    }
    let bind_address = format!("{}:{}", config.host, config.port);
    let engine = match AgentEngine::open(config) {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            eprintln!("failed to open Personal Agent data: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = api::serve(engine, &bind_address) {
        eprintln!("server error: {error}");
        std::process::exit(1);
    }
}

fn print_help() {
    println!(
        "agentd — local HTTP API for the Personal Agent System\n\n\
USAGE:\n  agentd [OPTIONS]\n\n\
OPTIONS:\n  --home <DIR>       Data directory (default: .personal-agent or PERSONAL_AGENT_HOME)\n  --workspace <DIR>  Directory for file, shell and git tools (default: cwd or PERSONAL_AGENT_WORKSPACE)\n  --host <HOST>      Bind address (default: 127.0.0.1)\n  --port <PORT>      Port (default: 8787 or PERSONAL_AGENT_PORT)\n  --provider <NAME>  local | deepseek | openai | openai-compatible | ollama\n  -h, --help         Show this help\n  -V, --version      Show version\n\n\
Remote providers read PERSONAL_AGENT_BASE_URL, PERSONAL_AGENT_MODEL,\n\
PERSONAL_AGENT_API_KEY (or DEEPSEEK_API_KEY / OPENAI_API_KEY) and require curl.\n\
The API binds to localhost by default. Set PERSONAL_AGENT_API_TOKEN to require\n\
a bearer token, and do not expose it to untrusted networks without protection.\n\
Set PERSONAL_AGENT_CORS_ORIGIN to allow a browser origin."
    );
}
