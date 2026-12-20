//! Headless browser helper backed by a locally installed Chrome/Edge/Chromium.
//!
//! This is intentionally a read/screenshot browser rather than a driveable
//! session: it can open a URL, return rendered text/DOM/links and take screen
//! shots, but it does not keep a long-lived page or perform click/type steps.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::time::new_id;
use agent_core::{AppError, Result};

use crate::files::strip_verbatim;
use crate::image::sanitize_name;
use crate::process::{find_in_path, run_process};
use crate::web;
use crate::{optional_str, required_str, Outcome, ToolContext};

pub(crate) fn browser(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let action = input
        .get_str("action")
        .unwrap_or("open")
        .trim()
        .to_ascii_lowercase();
    let url = required_str(input, "url")?;
    web::validate_url(url)?;
    let browser_path = find_browser().ok_or_else(|| {
        AppError::tool(
            "no Chrome/Edge/Chromium browser was found; install one or set PERSONAL_AGENT_BROWSER to its executable",
        )
    })?;
    let initial_no_sandbox = env_flag("PERSONAL_AGENT_BROWSER_NO_SANDBOX");
    match browser_attempt(
        context,
        input,
        url,
        &action,
        &browser_path,
        initial_no_sandbox,
    ) {
        Ok(outcome) => Ok(outcome),
        Err(first) if !initial_no_sandbox && first.message.contains("failed (exit code") => {
            match browser_attempt(context, input, url, &action, &browser_path, true) {
                Ok(mut outcome) => {
                    outcome.content.push_str(
                        "\n(Note: the browser failed to start with its sandbox and succeeded using the --no-sandbox fallback.)",
                    );
                    if outcome.data.as_object().is_some() {
                        outcome.data.set("sandbox_fallback", Json::from(true));
                    }
                    Ok(outcome)
                }
                Err(second) => Err(AppError::tool(format!(
                    "{first}; retry with --no-sandbox also failed: {second}"
                ))),
            }
        }
        Err(error) => Err(error),
    }
}

fn browser_attempt(
    context: &ToolContext<'_>,
    input: &Json,
    url: &str,
    action: &str,
    browser_path: &Path,
    no_sandbox: bool,
) -> Result<Outcome> {
    let wait_ms = input
        .get_i64("wait_ms")
        .map(|value| value.clamp(0, 30_000) as u64)
        .unwrap_or(3_000);
    let profile = context
        .data_dir
        .join("browser")
        .join("profiles")
        .join(new_id("profile"));
    fs::create_dir_all(&profile).map_err(|error| {
        AppError::tool(format!(
            "cannot create browser profile {}: {error}",
            profile.display()
        ))
    })?;
    let result = match action {
        "open" | "text" | "dom" | "links" => {
            let mut command = browser_command(browser_path, &profile, wait_ms, no_sandbox);
            command.arg("--dump-dom").arg(url);
            run_browser_command(&mut command, browser_path, wait_ms + 25_000)
                .and_then(|output| dom_outcome(context, input, url, action, &output.stdout))
        }
        "screenshot" => screenshot(
            context,
            browser_path,
            url,
            wait_ms,
            &profile,
            input,
            no_sandbox,
        ),
        other => Err(AppError::invalid(format!(
            "unknown browser action '{other}' (use open, text, dom, links or screenshot)"
        ))),
    };
    let _ = fs::remove_dir_all(&profile);
    result
}

fn browser_command(browser: &Path, profile: &Path, wait_ms: u64, no_sandbox: bool) -> Command {
    let mut command = Command::new(browser);
    command
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--hide-scrollbars")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--disable-background-networking")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--virtual-time-budget={wait_ms}"));
    if no_sandbox {
        command.arg("--no-sandbox");
    }
    command
}

fn run_browser_command(
    command: &mut Command,
    browser: &Path,
    timeout_ms: u64,
) -> Result<crate::process::ProcessOutput> {
    let output = run_process(command, Duration::from_millis(timeout_ms), 8 * 1024 * 1024)?;
    if !output.success {
        let detail = output
            .stderr
            .lines()
            .chain(output.stdout.lines())
            .filter(|line| !line.trim().is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(AppError::tool(format!(
            "browser '{}' failed{} (exit code {:?}): {}",
            browser.display(),
            if output.timed_out { " (timeout)" } else { "" },
            output.exit_code,
            if detail.trim().is_empty() {
                "no output".to_string()
            } else {
                detail
            }
        )));
    }
    Ok(output)
}

fn dom_outcome(
    context: &ToolContext<'_>,
    input: &Json,
    url: &str,
    action: &str,
    dom: &str,
) -> Result<Outcome> {
    let title = web::extract_title(dom);
    let text = web::strip_html(dom);
    let max_chars = input
        .get_i64("max_chars")
        .map(|value| value.clamp(500, 100_000) as usize)
        .unwrap_or(12_000);
    let data = Json::object_from([
        ("url", Json::from(url)),
        ("title", Json::from(&title)),
        ("dom_chars", Json::from(dom.chars().count())),
        ("text_chars", Json::from(text.chars().count())),
    ]);
    match action {
        "dom" => {
            let truncated = dom.chars().count() > max_chars;
            let mut content = truncate_chars(dom, max_chars);
            if truncated {
                content.push_str(&format!(
                    "\n\n… DOM truncated to {max_chars} characters ({} total)",
                    dom.chars().count()
                ));
            }
            Ok(Outcome::new(content, data))
        }
        "links" => {
            let links = web::extract_links(dom);
            let listed: Vec<Json> = links
                .iter()
                .take(100)
                .map(|(href, title)| {
                    Json::object_from([("href", Json::from(href)), ("title", Json::from(title))])
                })
                .collect();
            let mut content = if links.is_empty() {
                format!("No links found on {url}.")
            } else {
                format!("{} link(s) on {}:", links.len(), url)
            };
            for (index, (href, title)) in links.iter().take(100).enumerate() {
                content.push_str(&format!("\n{}. {} — {}", index + 1, title, href));
            }
            Ok(Outcome::new(
                content,
                Json::object_from([("url", Json::from(url)), ("links", Json::Array(listed))]),
            ))
        }
        _ => {
            let truncated = text.chars().count() > max_chars;
            let shown = truncate_chars(&text, max_chars);
            let mut content = String::new();
            if let Some(title) = &title {
                content.push_str(&format!("Title: {title}\n"));
            }
            content.push_str(&format!("URL: {url}\n\n"));
            if shown.trim().is_empty() {
                content.push_str("(the page rendered no readable text)");
            } else {
                content.push_str(&shown);
            }
            if truncated {
                content.push_str(&format!(
                    "\n\n… text truncated to {max_chars} characters ({} total)",
                    text.chars().count()
                ));
            }
            let mut data = data;
            if let Some(object) = data.as_object_mut() {
                object.insert("truncated".to_string(), Json::from(truncated));
            }
            let _ = context;
            Ok(Outcome::new(content, data))
        }
    }
}

fn screenshot(
    context: &ToolContext<'_>,
    browser: &Path,
    url: &str,
    wait_ms: u64,
    profile: &Path,
    input: &Json,
    no_sandbox: bool,
) -> Result<Outcome> {
    let directory = context.data_dir.join("artifacts").join("browser");
    fs::create_dir_all(&directory).map_err(|error| {
        AppError::tool(format!(
            "cannot create screenshot directory {}: {error}",
            directory.display()
        ))
    })?;
    let width = input
        .get_i64("width")
        .map(|value| value.clamp(320, 3840) as u32)
        .unwrap_or(1280);
    let height = input
        .get_i64("height")
        .map(|value| value.clamp(240, 2160) as u32)
        .unwrap_or(900);
    let label = optional_str(input, "name").unwrap_or_else(|| "screenshot".to_string());
    let path = directory.join(format!(
        "{}-{}.png",
        sanitize_name(&label),
        new_id("browser")
    ));
    let canonical_directory =
        strip_verbatim(&fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone()));
    let path = canonical_directory.join(
        path.file_name()
            .ok_or_else(|| AppError::internal("screenshot path has no filename"))?,
    );
    let mut command = browser_command(browser, profile, wait_ms, no_sandbox);
    command
        .arg(format!("--window-size={width},{height}"))
        .arg(format!("--screenshot={}", path.display()))
        .arg(url);
    let output = run_browser_command(&mut command, browser, wait_ms + 30_000)?;
    let metadata = fs::metadata(&path).map_err(|error| {
        AppError::tool(format!(
            "browser did not write screenshot {}: {error}{}",
            path.display(),
            if output.stderr.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "; {}",
                    output.stderr.lines().take(3).collect::<Vec<_>>().join("; ")
                )
            }
        ))
    })?;
    if metadata.len() == 0 {
        return Err(AppError::tool("browser wrote an empty screenshot"));
    }
    let display = path.to_string_lossy().to_string();
    Ok(Outcome::new(
        format!(
            "Captured a {}x{} screenshot of {url} to {display} ({} bytes).",
            width,
            height,
            metadata.len()
        ),
        Json::object_from([
            ("url", Json::from(url)),
            ("path", Json::from(&display)),
            ("width", Json::from(width)),
            ("height", Json::from(height)),
            ("bytes", Json::from(metadata.len())),
        ]),
    ))
}

fn env_flag(name: &str) -> bool {
    matches!(
        env::var(name)
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes"
    )
}

fn find_browser() -> Option<PathBuf> {
    for variable in ["PERSONAL_AGENT_BROWSER", "PERSONAL_AGENT_CHROME"] {
        if let Some(value) = env::var_os(variable) {
            let path = PathBuf::from(&value);
            if path.is_file() {
                return Some(path);
            }
            if let Some(found) = find_in_path(&value.to_string_lossy()) {
                return Some(found);
            }
        }
    }
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = env::var_os(variable) {
                let base = PathBuf::from(base);
                candidates.push(base.join("Google\\Chrome\\Application\\chrome.exe"));
                candidates.push(base.join("Microsoft\\Edge\\Application\\msedge.exe"));
            }
        }
        if let Some(base) = env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(base);
            candidates.push(base.join("Google\\Chrome\\Application\\chrome.exe"));
            candidates.push(base.join("Microsoft\\Edge\\Application\\msedge.exe"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ));
        candidates.push(PathBuf::from(
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ));
    }
    if let Some(found) = candidates.into_iter().find(|path| path.is_file()) {
        return Some(found);
    }
    for name in [
        "google-chrome",
        "chrome",
        "chromium",
        "chromium-browser",
        "msedge",
        "microsoft-edge",
    ] {
        if let Some(found) = find_in_path(name) {
            return Some(found);
        }
    }
    None
}

/// Locate a locally installed Chromium-based browser for desktop shells.
pub fn find_browser_executable() -> Option<PathBuf> {
    find_browser()
}
