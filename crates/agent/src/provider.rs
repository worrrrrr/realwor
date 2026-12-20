//! Optional OpenAI-compatible chat-completions provider.
//!
//! HTTPS calls are delegated to the `curl` executable so the crate remains
//! dependency-free and works with OpenAI, DeepSeek and local LLM servers.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::time::{new_id, now_unix_millis};
use agent_core::{AppError, Result};
use tools::ToolSpec;

/// Resolved remote provider settings.
#[derive(Debug, Clone)]
pub(crate) struct RemoteConfig {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_secs: u64,
    pub home: PathBuf,
}

#[derive(Debug, Clone)]
pub(crate) struct ProviderToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone)]
pub(crate) struct AssistantTurn {
    /// Clean assistant message suitable for appending to the transcript.
    pub message: Json,
    pub content: String,
    pub tool_calls: Vec<ProviderToolCall>,
}

/// Send a chat-completions request. When `allow_tools` is false the request
/// omits the tool definitions, which is used for the final summarisation call.
pub(crate) fn complete(
    config: &RemoteConfig,
    messages: &[Json],
    tools: &[ToolSpec],
    allow_tools: bool,
) -> Result<AssistantTurn> {
    let mut body = Json::object_from([
        ("model", Json::from(&config.model)),
        ("messages", Json::Array(messages.to_vec())),
        ("temperature", Json::from(0.2)),
        ("stream", Json::from(false)),
    ]);
    if allow_tools && !tools.is_empty() {
        let tool_values: Vec<Json> = tools
            .iter()
            .map(|spec| {
                Json::object_from([
                    ("type", Json::from("function")),
                    (
                        "function",
                        Json::object_from([
                            ("name", Json::from(spec.name)),
                            ("description", Json::from(spec.description)),
                            ("parameters", spec.parameters.clone()),
                        ]),
                    ),
                ])
            })
            .collect();
        body.set("tools", Json::Array(tool_values));
        body.set("tool_choice", Json::from("auto"));
    }

    let url = chat_completions_url(&config.base_url);
    let response = post_json(config, &url, &body.stringify())?;
    parse_turn(&response)
}

fn chat_completions_url(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

fn post_json(config: &RemoteConfig, url: &str, body: &str) -> Result<Json> {
    let directory = config.home.join(".provider");
    fs::create_dir_all(&directory).map_err(|error| {
        AppError::provider(format!(
            "cannot create provider temp directory {}: {error}",
            directory.display()
        ))
    })?;
    let request_id = format!("{}-{}", std::process::id(), now_unix_millis());
    let request_path = directory.join(format!("request-{request_id}.json"));
    let response_path = directory.join(format!("response-{request_id}.json"));
    fs::write(&request_path, body).map_err(|error| {
        AppError::provider(format!(
            "cannot write provider request {}: {error}",
            request_path.display()
        ))
    })?;

    let result = run_curl(config, url, &request_path, &response_path);

    let _ = fs::remove_file(&request_path);
    let response_text = fs::read_to_string(&response_path).ok();
    let _ = fs::remove_file(&response_path);

    let (status, stderr) = result?;
    let response_text = response_text.unwrap_or_default();
    if !(200..300).contains(&status) {
        let detail = Json::parse(&response_text)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(|error| error.get_str("message").map(ToOwned::to_owned))
                    .or_else(|| value.get_str("message").map(ToOwned::to_owned))
            })
            .unwrap_or_else(|| {
                if response_text.trim().is_empty() {
                    truncate_chars(stderr.trim(), 400)
                } else {
                    truncate_chars(response_text.trim(), 400)
                }
            });
        return Err(AppError::provider(format!(
            "provider HTTP {status}: {detail}"
        )));
    }
    Json::parse(&response_text).map_err(|error| {
        AppError::provider(format!(
            "provider returned invalid JSON: {error}; body: {}",
            truncate_chars(response_text.trim(), 300)
        ))
    })
}

fn run_curl(
    config: &RemoteConfig,
    url: &str,
    request_path: &Path,
    response_path: &Path,
) -> Result<(u16, String)> {
    let mut command = Command::new("curl");
    command
        .arg("--silent")
        .arg("--show-error")
        .arg("--max-time")
        .arg(config.timeout_secs.to_string())
        .arg("--output")
        .arg(response_path)
        .arg("--write-out")
        .arg("%{http_code}")
        .arg("--request")
        .arg("POST")
        .arg("--header")
        .arg("Content-Type: application/json")
        .arg("--data-binary")
        .arg(format!("@{}", request_path.display()));
    if let Some(api_key) = config.api_key.as_ref().filter(|key| !key.trim().is_empty()) {
        command
            .arg("--header")
            .arg(format!("Authorization: Bearer {api_key}"));
    }
    // Agent metadata is not required by providers, but some gateways reject
    // the default curl user-agent, so identify the client instead.
    command
        .arg("--header")
        .arg("User-Agent: personal-agent/0.4");
    // Keep the URL last so every preceding option (including headers) applies
    // to this transfer.
    command.arg(url);

    let output = command.output().map_err(|error| {
        AppError::provider(format!(
            "cannot run curl for provider '{}': {error}. Install curl or use PERSONAL_AGENT_PROVIDER=local.",
            config.provider
        ))
    })?;
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if !output.status.success() {
        return Err(AppError::provider(format!(
            "provider request failed ({}): {}",
            output.status,
            truncate_chars(stderr.trim(), 400)
        )));
    }
    let status_text = String::from_utf8_lossy(&output.stdout);
    let status = status_text
        .trim()
        .parse::<u16>()
        .map_err(|_| AppError::provider("could not read HTTP status from curl"))?;
    Ok((status, stderr))
}

fn parse_turn(value: &Json) -> Result<AssistantTurn> {
    let message = value
        .get_array("choices")
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .ok_or_else(|| {
            AppError::provider(format!(
                "provider response has no choices[0].message: {}",
                truncate_chars(&value.stringify(), 300)
            ))
        })?
        .clone();
    let content = message.get_str("content").unwrap_or("").to_string();
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get_array("tool_calls") {
        for call in calls {
            let function = call.get("function");
            let name = function
                .and_then(|function| function.get_str("name"))
                .unwrap_or("")
                .to_string();
            let arguments = match function.and_then(|function| function.get("arguments")) {
                Some(Json::String(text)) => text.clone(),
                Some(other) => other.stringify(),
                None => "{}".to_string(),
            };
            tool_calls.push(ProviderToolCall {
                id: call
                    .get_str("id")
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| new_id("call")),
                name,
                arguments,
            });
        }
    }
    let clean_message = if tool_calls.is_empty() {
        Json::object_from([
            ("role", Json::from("assistant")),
            ("content", Json::from(&content)),
        ])
    } else {
        let calls: Vec<Json> = message
            .get_array("tool_calls")
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(index, _call)| {
                let parsed = &tool_calls[index];
                Json::object_from([
                    ("id", Json::from(&parsed.id)),
                    ("type", Json::from("function")),
                    (
                        "function",
                        Json::object_from([
                            ("name", Json::from(&parsed.name)),
                            ("arguments", Json::from(&parsed.arguments)),
                        ]),
                    ),
                ])
            })
            .collect();
        Json::object_from([
            ("role", Json::from("assistant")),
            ("content", Json::from(&content)),
            ("tool_calls", Json::Array(calls)),
        ])
    };
    Ok(AssistantTurn {
        message: clean_message,
        content,
        tool_calls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_chat_completion_urls() {
        assert_eq!(
            chat_completions_url("https://api.deepseek.com"),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(
            chat_completions_url("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            chat_completions_url("http://localhost:11434/v1/chat/completions"),
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn parses_text_and_tool_call_turns() {
        let text =
            Json::parse(r#"{"choices":[{"message":{"role":"assistant","content":"Hello"}}]}"#)
                .unwrap();
        let turn = parse_turn(&text).unwrap();
        assert_eq!(turn.content, "Hello");
        assert!(turn.tool_calls.is_empty());

        let tool = Json::parse(
            r#"{"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"call_1","type":"function","function":{"name":"calculator","arguments":"{\"query\":\"2+2\"}"}}]}}]}"#,
        )
        .unwrap();
        let turn = parse_turn(&tool).unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "calculator");
        assert_eq!(turn.tool_calls[0].arguments, "{\"query\":\"2+2\"}");
        assert!(turn.message.get_array("tool_calls").is_some());
    }

    #[test]
    fn reports_missing_choices() {
        let error =
            parse_turn(&Json::parse(r#"{"error":{"message":"bad"}}"#).unwrap()).unwrap_err();
        assert!(error.message.contains("choices[0].message"));
    }
}
