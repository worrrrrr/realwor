//! Command-line options for the desktop shell.

use std::path::PathBuf;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Args {
    pub data_dir: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub port: Option<u16>,
    pub provider: Option<String>,
    pub browser: Option<PathBuf>,
    pub no_open: bool,
    pub check: bool,
    pub help: bool,
    pub version: bool,
}

pub fn parse<I>(args: I) -> Result<Args, String>
where
    I: IntoIterator<Item = String>,
{
    let mut parsed = Args::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => parsed.help = true,
            "-V" | "--version" => parsed.version = true,
            "--no-open" | "--serve" => parsed.no_open = true,
            "--check" => parsed.check = true,
            "--data-dir" | "--home" => {
                parsed.data_dir = Some(PathBuf::from(take_value(&mut args, &arg)?));
            }
            "--workspace" => {
                parsed.workspace = Some(PathBuf::from(take_value(&mut args, &arg)?));
            }
            "--provider" => {
                parsed.provider = Some(take_value(&mut args, &arg)?.to_ascii_lowercase());
            }
            "--browser" => {
                parsed.browser = Some(PathBuf::from(take_value(&mut args, &arg)?));
            }
            "--port" => {
                let value = take_value(&mut args, &arg)?;
                let port = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid port '{value}'; expected 0-65535"))?;
                parsed.port = Some(port);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown argument '{other}' (try --help)"));
            }
            other => {
                return Err(format!(
                    "unexpected argument '{other}'; the desktop app takes options only (try --help)"
                ));
            }
        }
    }
    Ok(parsed)
}

fn take_value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{option} requires a value"))
        .and_then(|value| {
            if value.is_empty() {
                Err(format!("{option} requires a non-empty value"))
            } else {
                Ok(value)
            }
        })
}

pub fn help() -> String {
    format!(
        "Personal Agent Desktop {}\n\n\
A native shell for the local Personal Agent runtime. It starts the agent engine\n\
and embedded workspace server, then opens the workspace in a dedicated\n\
Chrome/Edge/Chromium app window.\n\n\
USAGE:\n  personal-agent-desktop [OPTIONS]\n\n\
OPTIONS:\n  \
--data-dir <DIR>     App data directory (default: OS app-data folder or PERSONAL_AGENT_HOME)\n  \
--workspace <DIR>    Workspace for file, shell and git tools\n  \
--port <PORT>        Local API port (default: an available ephemeral port; 0 = ephemeral)\n  \
--provider <NAME>    local | deepseek | openai | openai-compatible | ollama\n  \
--browser <PATH>     Chromium-based browser executable (default: auto-detect)\n  \
--no-open            Start the server but do not open a window\n  \
--check              Start, verify the server health endpoint, then exit\n  \
-h, --help           Show this help\n  \
-V, --version        Show version\n\n\
Environment:\n  \
PERSONAL_AGENT_HOME, PERSONAL_AGENT_WORKSPACE, PERSONAL_AGENT_PROVIDER,\n  \
PERSONAL_AGENT_API_KEY and the other PERSONAL_AGENT_* provider variables are\n  \
honoured. A running desktop instance is reused: launching again opens another\n  \
window against the same local server.\n",
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_desktop_options() {
        let parsed = parse(strings(&[
            "--data-dir",
            "data",
            "--workspace",
            "project",
            "--port",
            "8790",
            "--provider",
            "Local",
            "--browser",
            "chrome.exe",
            "--no-open",
        ]))
        .unwrap();
        assert_eq!(parsed.data_dir, Some(PathBuf::from("data")));
        assert_eq!(parsed.workspace, Some(PathBuf::from("project")));
        assert_eq!(parsed.port, Some(8790));
        assert_eq!(parsed.provider.as_deref(), Some("local"));
        assert_eq!(parsed.browser, Some(PathBuf::from("chrome.exe")));
        assert!(parsed.no_open);
        assert!(!parsed.check);
    }

    #[test]
    fn rejects_invalid_and_missing_values() {
        assert!(parse(strings(&["--port", "not-a-port"])).is_err());
        assert!(parse(strings(&["--data-dir"])).is_err());
        assert!(parse(strings(&["surprise"])).is_err());
        assert!(parse(strings(&["--unknown"])).is_err());
    }
}
