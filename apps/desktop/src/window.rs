//! Dedicated Chromium app-window launcher for the embedded workspace.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub fn resolve_browser(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        let has_parent = path.components().count() > 1 || path.is_absolute();
        if has_parent && !path.is_file() {
            return Err(format!(
                "the browser executable '{}' does not exist",
                path.display()
            ));
        }
        return Ok(path.to_path_buf());
    }
    tools::find_browser_executable().ok_or_else(|| {
        "no Chrome, Edge or Chromium browser was found; install one or set PERSONAL_AGENT_BROWSER (or --browser)"
            .to_string()
    })
}

pub fn arg_list(url: &str, profile: &Path) -> Vec<String> {
    vec![
        format!("--app={url}"),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-background-mode".to_string(),
        "--disable-features=Translate".to_string(),
        "--disable-session-crashed-bubble".to_string(),
        "--window-size=1440,960".to_string(),
    ]
}

pub fn launch_app_window(browser: &Path, url: &str, profile: &Path) -> Result<Child, String> {
    fs::create_dir_all(profile).map_err(|error| {
        format!(
            "cannot create browser profile directory {}: {error}",
            profile.display()
        )
    })?;
    let mut command = Command::new(browser);
    command.args(arg_list(url, profile));
    if env_flag("PERSONAL_AGENT_BROWSER_NO_SANDBOX") {
        command.arg("--no-sandbox");
    }
    #[cfg(not(windows))]
    command.arg("--class=PersonalAgent");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map_err(|error| {
        format!(
            "cannot start browser '{}' for the app window: {error}",
            browser.display()
        )
    })
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_window_uses_chromium_app_mode_and_a_private_profile() {
        let profile = Path::new("C:/Users/test/AppData/Local/PersonalAgent/browser-profile");
        let args = arg_list("http://127.0.0.1:8790/", profile);
        assert!(args.iter().any(|arg| arg == "--app=http://127.0.0.1:8790/"));
        assert!(args.iter().any(|arg| arg
            == "--user-data-dir=C:/Users/test/AppData/Local/PersonalAgent/browser-profile"));
        assert!(args.iter().any(|arg| arg == "--disable-background-mode"));
    }
}
