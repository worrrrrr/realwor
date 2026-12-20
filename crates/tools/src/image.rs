//! Image generation.
//!
//! When an OpenAI-compatible image endpoint is configured (see the environment
//! variables below), the tool calls it. Otherwise it creates a local SVG poster
//! that works fully offline.

use std::fs;
use std::path::{Path, PathBuf};

use agent_core::json::Json;
use agent_core::time::new_id;
use agent_core::{AppError, Result};

use crate::net;
use crate::{optional_str, required_str, Outcome, ToolContext};

#[derive(Debug, Clone)]
struct ImageProvider {
    url: String,
    model: String,
    api_key: Option<String>,
}

pub(crate) fn image_generate(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let prompt = required_str(input, "prompt")?;
    if prompt.chars().count() > 4000 {
        return Err(AppError::invalid(
            "image prompt is too long (maximum 4000 characters)",
        ));
    }
    let size = optional_str(input, "size").unwrap_or_else(|| "1024x1024".to_string());
    let (width, height) = parse_size(&size)?;
    let label = optional_str(input, "name").unwrap_or_else(|| "image".to_string());
    let filename = format!("{}-{}", sanitize_name(&label), new_id("img"));
    let directory = context.data_dir.join("artifacts").join("images");
    fs::create_dir_all(&directory).map_err(|error| {
        AppError::tool(format!(
            "cannot create image directory {}: {error}",
            directory.display()
        ))
    })?;

    if let Some(provider) = resolve_provider() {
        let response = call_provider(&provider, &prompt, &size, context)?;
        let path = write_remote_result(&response, &directory, &filename, context)?;
        let bytes = fs::metadata(&path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        let display = path.to_string_lossy().to_string();
        return Ok(Outcome::new(
            format!(
                "Generated image with {} ({}) and saved it to {} ({} bytes).",
                provider.model, provider.url, display, bytes
            ),
            Json::object_from([
                ("provider", Json::from("openai-compatible")),
                ("model", Json::from(&provider.model)),
                ("path", Json::from(&display)),
                ("format", Json::from(extension_for_path(&path))),
                ("size", Json::from(&size)),
                ("width", Json::from(width)),
                ("height", Json::from(height)),
                ("prompt", Json::from(prompt)),
                (
                    "revised_prompt",
                    Json::from(response.get_str("revised_prompt")),
                ),
            ]),
        ));
    }

    let path = directory.join(format!("{filename}.svg"));
    let svg = local_svg(prompt, width, height);
    fs::write(&path, svg.as_bytes()).map_err(|error| {
        AppError::tool(format!("cannot write image {}: {error}", path.display()))
    })?;
    let display = path.to_string_lossy().to_string();
    Ok(Outcome::new(
        format!(
            "Created a local SVG poster at {display} ({} bytes). No image-generation API is configured; set PERSONAL_AGENT_IMAGE_API_URL and PERSONAL_AGENT_IMAGE_API_KEY for a model-generated image.",
            svg.len()
        ),
        Json::object_from([
            ("provider", Json::from("local-svg")),
            ("path", Json::from(&display)),
            ("format", Json::from("svg")),
            ("size", Json::from(&size)),
            ("width", Json::from(width)),
            ("height", Json::from(height)),
            ("prompt", Json::from(prompt)),
            ("note", Json::from("Local SVG fallback; configure an image API for a neural image model.")),
        ]),
    ))
}

fn resolve_provider() -> Option<ImageProvider> {
    let image_url = env_nonempty("PERSONAL_AGENT_IMAGE_API_URL");
    let image_provider = env_nonempty("PERSONAL_AGENT_IMAGE_PROVIDER");
    let remote_requested = image_url.is_some()
        || image_provider
            .as_deref()
            .map(|value| {
                !matches!(
                    value.to_ascii_lowercase().as_str(),
                    "local" | "svg" | "offline" | "none"
                )
            })
            .unwrap_or(false);
    if !remote_requested {
        return None;
    }
    let provider = image_provider
        .as_deref()
        .unwrap_or("openai")
        .to_ascii_lowercase();
    let base = env_nonempty("PERSONAL_AGENT_IMAGE_BASE_URL")
        .or_else(|| env_nonempty("PERSONAL_AGENT_BASE_URL"))
        .or_else(|| (provider == "openai").then(|| "https://api.openai.com/v1".to_string()));
    let url = match image_url {
        Some(url) => url,
        None => {
            let base = base?;
            let trimmed = base.trim_end_matches('/');
            if trimmed.ends_with("/images/generations") {
                trimmed.to_string()
            } else {
                format!("{trimmed}/images/generations")
            }
        }
    };
    let model =
        env_nonempty("PERSONAL_AGENT_IMAGE_MODEL").unwrap_or_else(|| "gpt-image-1".to_string());
    let api_key = env_nonempty("PERSONAL_AGENT_IMAGE_API_KEY")
        .or_else(|| env_nonempty("PERSONAL_AGENT_API_KEY"))
        .or_else(|| env_nonempty("OPENAI_API_KEY"));
    Some(ImageProvider {
        url,
        model,
        api_key,
    })
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn call_provider(
    provider: &ImageProvider,
    prompt: &str,
    size: &str,
    context: &ToolContext<'_>,
) -> Result<Json> {
    let body = Json::object_from([
        ("model", Json::from(&provider.model)),
        ("prompt", Json::from(prompt)),
        ("n", Json::from(1u64)),
        ("size", Json::from(size)),
    ]);
    let mut headers = Vec::new();
    if let Some(key) = &provider.api_key {
        headers.push(("Authorization".to_string(), format!("Bearer {key}")));
    }
    let response = net::post_json(
        &provider.url,
        &headers,
        &body.stringify(),
        context.data_dir,
        120,
        25 * 1024 * 1024,
    )?;
    if !(200..300).contains(&response.status) {
        let detail = Json::parse(&String::from_utf8_lossy(&response.body))
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(|error| error.get_str("message").map(ToOwned::to_owned))
                    .or_else(|| value.get_str("message").map(ToOwned::to_owned))
            })
            .unwrap_or_else(|| {
                String::from_utf8_lossy(&response.body)
                    .chars()
                    .take(300)
                    .collect()
            });
        return Err(AppError::tool(format!(
            "image endpoint HTTP {}: {detail}",
            response.status
        )));
    }
    let value = Json::parse(&String::from_utf8_lossy(&response.body))
        .map_err(|error| AppError::tool(format!("invalid image endpoint JSON: {error}")))?;
    let data = value
        .get_array("data")
        .and_then(|items| items.first())
        .ok_or_else(|| AppError::tool("image endpoint returned no data[0]"))?
        .clone();
    if data.get_str("b64_json").is_none() && data.get_str("url").is_none() {
        return Err(AppError::tool(
            "image endpoint returned neither b64_json nor url",
        ));
    }
    Ok(data)
}

fn write_remote_result(
    data: &Json,
    directory: &Path,
    filename: &str,
    context: &ToolContext<'_>,
) -> Result<PathBuf> {
    if let Some(encoded) = data.get_str("b64_json") {
        let encoded = encoded
            .split_once(',')
            .filter(|(prefix, _)| prefix.contains(";base64"))
            .map(|(_, value)| value)
            .unwrap_or(encoded);
        let bytes = decode_base64(encoded)
            .ok_or_else(|| AppError::tool("image endpoint returned invalid base64 data"))?;
        let path = directory.join(format!("{filename}.png"));
        fs::write(&path, bytes)
            .map_err(|error| AppError::tool(format!("cannot write image: {error}")))?;
        return Ok(path);
    }
    let url = data
        .get_str("url")
        .ok_or_else(|| AppError::tool("image response did not contain an image"))?;
    let response = net::fetch(url, context.data_dir, 60, 25 * 1024 * 1024)?;
    if !(200..300).contains(&response.status) {
        return Err(AppError::tool(format!(
            "could not download generated image (HTTP {})",
            response.status
        )));
    }
    let extension = match response.content_type.as_deref().unwrap_or("") {
        content_type if content_type.to_ascii_lowercase().contains("jpeg") => "jpg",
        content_type if content_type.to_ascii_lowercase().contains("webp") => "webp",
        _ => "png",
    };
    let path = directory.join(format!("{filename}.{extension}"));
    fs::write(&path, &response.body)
        .map_err(|error| AppError::tool(format!("cannot write image: {error}")))?;
    Ok(path)
}

fn extension_for_path(path: &Path) -> &str {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or("png")
}

pub(crate) fn sanitize_name(value: &str) -> String {
    let mut name = String::new();
    let mut last_dash = false;
    for character in value.trim().to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character);
            last_dash = false;
        } else if !last_dash && !name.is_empty() {
            name.push('-');
            last_dash = true;
        }
        if name.len() >= 40 {
            break;
        }
    }
    let trimmed = name.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "image".to_string()
    } else {
        trimmed
    }
}

fn parse_size(value: &str) -> Result<(u32, u32)> {
    let normalized = value.trim().to_ascii_lowercase();
    let (width, height) = normalized
        .split_once('x')
        .ok_or_else(|| AppError::invalid("size must look like '1024x1024'"))?;
    let width: u32 = width
        .parse()
        .map_err(|_| AppError::invalid("size width must be a number"))?;
    let height: u32 = height
        .parse()
        .map_err(|_| AppError::invalid("size height must be a number"))?;
    if !(64..=4096).contains(&width) || !(64..=4096).contains(&height) {
        return Err(AppError::invalid(
            "image dimensions must be between 64 and 4096 pixels",
        ));
    }
    Ok((width, height))
}

fn local_svg(prompt: &str, width: u32, height: u32) -> String {
    let width_f = f64::from(width);
    let height_f = f64::from(height);
    let hash = prompt.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    let hue = 205 + (hash % 70);
    let circle_x = width_f * (0.24 + f64::from((hash >> 8) % 40) / 100.0);
    let circle_y = height_f * (0.28 + f64::from((hash >> 16) % 30) / 100.0);
    let radius = width_f.min(height_f) * 0.28;
    let text_x = width_f * 0.07;
    let title_size = width_f.min(height_f) * 0.055;
    let line_height = title_size * 1.35;
    let max_chars = ((width_f * 0.86) / (title_size * 0.56)).floor().max(12.0) as usize;
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in prompt.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
        while current.chars().count() > max_chars {
            let taken: String = current.chars().take(max_chars).collect();
            lines.push(taken);
            current = current
                .chars()
                .skip(max_chars)
                .collect::<String>()
                .trim_start()
                .to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push("Personal Agent image".to_string());
    }
    let lines: Vec<String> = lines.into_iter().take(6).collect();
    let text_y = height_f * 0.66;
    let mut text = String::new();
    for (index, line) in lines.iter().enumerate() {
        text.push_str(&format!(
            "<text x=\"{text_x:.1}\" y=\"{:.1}\" fill=\"#f4f7ff\" font-family=\"system-ui, 'Segoe UI', sans-serif\" font-size=\"{title_size:.1}\" font-weight=\"600\">{}</text>",
            text_y + index as f64 * line_height,
            xml_escape(line)
        ));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\
<defs><linearGradient id=\"bg\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"#0b1020\"/><stop offset=\"0.55\" stop-color=\"#15294f\"/><stop offset=\"1\" stop-color=\"hsl({hue}, 62%, 32%)\"/></linearGradient></defs>\
<rect width=\"100%\" height=\"100%\" fill=\"url(#bg)\"/>\
<circle cx=\"{circle_x:.1}\" cy=\"{circle_y:.1}\" r=\"{radius:.1}\" fill=\"#7c9cff\" fill-opacity=\"0.32\"/>\
<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{:.1}\" fill=\"#42d392\" fill-opacity=\"0.18\"/>\
<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{:.1}\" fill=\"#f0b85a\" fill-opacity=\"0.16\"/>\
{text}\
<text x=\"{text_x:.1}\" y=\"{:.1}\" fill=\"#b9c6e6\" font-family=\"system-ui, sans-serif\" font-size=\"{:.1}\">Personal Agent · local SVG fallback</text>\
</svg>",
        width_f * 0.78,
        height_f * 0.22,
        radius * 0.7,
        width_f * 0.68,
        height_f * 0.72,
        radius * 0.45,
        height_f * 0.94,
        title_size * 0.4
    )
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if cleaned.len() % 4 == 1 {
        return None;
    }
    let mut output = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in cleaned {
        if byte == b'=' {
            continue;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xFF) as u8);
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64() {
        assert_eq!(
            decode_base64("aGVsbG8gd29ybGQ=").as_deref(),
            Some(b"hello world".as_slice())
        );
        assert_eq!(decode_base64("AAECAw==").unwrap(), vec![0, 1, 2, 3]);
        assert!(decode_base64("not base64!").is_none());
    }

    #[test]
    fn validates_sizes_and_names() {
        assert_eq!(parse_size("1024x768").unwrap(), (1024, 768));
        assert!(parse_size("large").is_err());
        assert!(parse_size("10x10").is_err());
        assert_eq!(sanitize_name("Sunset over Yala!"), "sunset-over-yala");
        assert_eq!(sanitize_name(""), "image");
    }

    #[test]
    fn builds_a_local_svg_with_escaped_prompt() {
        let svg = local_svg("A <calm> & bright \"sea\"", 512, 384);
        assert!(svg.contains("<svg"));
        assert!(svg.contains("A &lt;calm&gt; &amp; bright &quot;sea&quot;"));
        assert!(!svg.contains("<calm>"));
    }
}
