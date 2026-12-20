//! Web tools: fetch a page as readable text and search the web.

use std::collections::BTreeSet;

use agent_core::json::Json;
use agent_core::text::truncate_chars;
use agent_core::{AppError, Result};

use crate::net;
use crate::{optional_str, required_str, Outcome, ToolContext};

const MAX_FETCH_BYTES: usize = 5 * 1024 * 1024;
const MAX_FETCH_CHARS: usize = 100_000;

pub(crate) fn webfetch(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let url = required_str(input, "url")?;
    validate_url(url)?;
    let max_chars = input
        .get_i64("max_chars")
        .map(|value| value.clamp(500, MAX_FETCH_CHARS as i64) as usize)
        .unwrap_or(12_000);
    let raw_html = matches!(
        optional_str(input, "format").as_deref(),
        Some(value) if value.eq_ignore_ascii_case("html") || value.eq_ignore_ascii_case("raw")
    );
    let response = net::fetch(url, context.data_dir, 30, MAX_FETCH_BYTES)?;
    let final_url = response
        .effective_url
        .clone()
        .unwrap_or_else(|| url.to_string());
    let content_type = response.content_type.clone().unwrap_or_default();
    let status = response.status;
    if !(200..300).contains(&status) {
        return Err(AppError::tool(format!(
            "HTTP {status} while fetching {final_url}"
        )));
    }
    let body = String::from_utf8_lossy(&response.body).to_string();
    let looks_html = content_type.to_ascii_lowercase().contains("html")
        || body
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("<!doctype")
        || body.trim_start().to_ascii_lowercase().starts_with("<html");
    let title = if looks_html {
        extract_title(&body)
    } else {
        None
    };
    let text = if raw_html {
        body.clone()
    } else if looks_html {
        strip_html(&body)
    } else {
        body.clone()
    };
    let total_chars = text.chars().count();
    let truncated = total_chars > max_chars;
    let shown = truncate_chars(&text, max_chars);
    let mut content = String::new();
    content.push_str(&format!("URL: {final_url}\n"));
    if let Some(title) = &title {
        content.push_str(&format!("Title: {title}\n"));
    }
    content.push_str(&format!(
        "HTTP {status} · {}\n\n",
        if content_type.is_empty() {
            "unknown content type"
        } else {
            &content_type
        }
    ));
    if shown.trim().is_empty() {
        content.push_str("(the response contained no readable text)");
    } else {
        content.push_str(&shown);
    }
    if truncated {
        content.push_str(&format!(
            "\n\n… truncated from {total_chars} to {max_chars} characters"
        ));
    }
    Ok(Outcome::new(
        content,
        Json::object_from([
            ("url", Json::from(url)),
            ("effective_url", Json::from(final_url)),
            ("title", Json::from(&title)),
            ("status", Json::from(status as u64)),
            ("content_type", Json::from(&content_type)),
            ("format", Json::from(if raw_html { "html" } else { "text" })),
            ("total_chars", Json::from(total_chars)),
            ("truncated", Json::from(truncated)),
        ]),
    ))
}

pub(crate) fn websearch(context: &ToolContext<'_>, input: &Json) -> Result<Outcome> {
    let mut queries = Vec::new();
    if let Some(value) = input.get("queries") {
        let items = value
            .as_array()
            .ok_or_else(|| AppError::invalid("'queries' must be an array of strings"))?;
        for item in items {
            let query = item
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| AppError::invalid("each query must be a non-empty string"))?;
            queries.push(query.to_string());
        }
    } else if let Some(query) = input.get_str("query").map(str::trim) {
        if !query.is_empty() {
            queries.push(query.to_string());
        }
    }
    if queries.is_empty() {
        return Err(AppError::invalid("provide 'queries' (or 'query')"));
    }
    if queries.len() > 10 {
        return Err(AppError::invalid("at most 10 queries are allowed"));
    }
    let count = input
        .get_i64("count")
        .map(|value| value.clamp(1, 10) as usize)
        .unwrap_or(5);
    let timeout = 25u64;
    let mut results = Vec::new();
    let mut errors = Vec::new();
    for query in &queries {
        match search_once(query, count, context, timeout) {
            Ok(found) => results.extend(found),
            Err(error) => errors.push(format!("{query}: {}", error.message)),
        }
    }
    if results.is_empty() {
        let detail = if errors.is_empty() {
            "no results were returned".to_string()
        } else {
            errors.join("; ")
        };
        return Err(AppError::tool(format!("web search failed: {detail}")));
    }
    let mut content = format!("Web search results ({}):\n", results.len());
    for (index, result) in results.iter().enumerate() {
        content.push_str(&format!(
            "\n{}. {}\n   {}\n   {}\n",
            index + 1,
            result.title,
            result.url,
            result.snippet
        ));
    }
    if !errors.is_empty() {
        content.push_str("\nSome queries failed:\n");
        for error in &errors {
            content.push_str(&format!("- {error}\n"));
        }
    }
    let data_results: Vec<Json> = results
        .iter()
        .map(|result| {
            Json::object_from([
                ("query", Json::from(&result.query)),
                ("title", Json::from(&result.title)),
                ("url", Json::from(&result.url)),
                ("snippet", Json::from(&result.snippet)),
            ])
        })
        .collect();
    Ok(Outcome::new(
        content.trim_end().to_string(),
        Json::object_from([
            ("results", Json::Array(data_results)),
            ("errors", Json::from(errors)),
        ]),
    ))
}

#[derive(Debug, Clone)]
struct SearchResult {
    query: String,
    title: String,
    url: String,
    snippet: String,
}

fn search_once(
    query: &str,
    count: usize,
    context: &ToolContext<'_>,
    timeout: u64,
) -> Result<Vec<SearchResult>> {
    let url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        percent_encode(query)
    );
    let response = net::fetch(&url, context.data_dir, timeout, 2_000_000)?;
    if !(200..300).contains(&response.status) {
        return Err(AppError::tool(format!(
            "search endpoint returned HTTP {}",
            response.status
        )));
    }
    let html = String::from_utf8_lossy(&response.body).to_string();
    let mut found = parse_duckduckgo_results(&html, query, count);
    if found.is_empty() {
        if let Ok(instant) = instant_answer(query, count, context, timeout) {
            found = instant;
        }
    }
    Ok(found)
}

fn instant_answer(
    query: &str,
    count: usize,
    context: &ToolContext<'_>,
    timeout: u64,
) -> Result<Vec<SearchResult>> {
    let url = format!(
        "https://api.duckduckgo.com/?q={}&format=json&no_html=1&skip_disambig=1",
        percent_encode(query)
    );
    let response = net::fetch(&url, context.data_dir, timeout, 1_000_000)?;
    if !(200..300).contains(&response.status) {
        return Err(AppError::tool(format!(
            "instant answer endpoint returned HTTP {}",
            response.status
        )));
    }
    let value = Json::parse(&String::from_utf8_lossy(&response.body))
        .map_err(|error| AppError::tool(format!("invalid instant answer JSON: {error}")))?;
    let mut results = Vec::new();
    let abstract_text = value.get_str("AbstractText").unwrap_or("").trim();
    let abstract_url = value.get_str("AbstractURL").unwrap_or("").trim();
    let heading = value.get_str("Heading").unwrap_or(query).trim();
    if !abstract_text.is_empty() && is_http_url(abstract_url) {
        results.push(SearchResult {
            query: query.to_string(),
            title: if heading.is_empty() {
                "Abstract".to_string()
            } else {
                heading.to_string()
            },
            url: abstract_url.to_string(),
            snippet: collapse_whitespace(abstract_text),
        });
    }
    if let Some(topics) = value.get_array("RelatedTopics") {
        for topic in topics {
            if results.len() >= count {
                break;
            }
            if let (Some(text), Some(first_url)) =
                (topic.get_str("Text"), topic.get_str("FirstURL"))
            {
                if !first_url.starts_with("http") {
                    continue;
                }
                let text = collapse_whitespace(text);
                results.push(SearchResult {
                    query: query.to_string(),
                    title: truncate_chars(&text, 82),
                    url: first_url.to_string(),
                    snippet: text,
                });
            } else if let Some(nested) = topic.get_array("Topics") {
                for item in nested {
                    if results.len() >= count {
                        break;
                    }
                    if let (Some(text), Some(first_url)) =
                        (item.get_str("Text"), item.get_str("FirstURL"))
                    {
                        if !first_url.starts_with("http") {
                            continue;
                        }
                        let text = collapse_whitespace(text);
                        results.push(SearchResult {
                            query: query.to_string(),
                            title: truncate_chars(&text, 82),
                            url: first_url.to_string(),
                            snippet: text,
                        });
                    }
                }
            }
        }
    }
    Ok(results)
}

fn parse_duckduckgo_results(html: &str, query: &str, count: usize) -> Vec<SearchResult> {
    let anchors = anchors(html);
    let titles: Vec<&Anchor> = anchors
        .iter()
        .filter(|anchor| has_class(&anchor.class, "result__a"))
        .collect();
    let snippets: Vec<&Anchor> = anchors
        .iter()
        .filter(|anchor| has_class(&anchor.class, "result__snippet"))
        .collect();
    let mut results = Vec::new();
    for (index, anchor) in titles.into_iter().enumerate() {
        if results.len() >= count {
            break;
        }
        let title = anchor.text.trim();
        let url = decode_search_url(&anchor.href);
        if title.is_empty() || !is_http_url(&url) {
            continue;
        }
        let snippet = snippets
            .get(index)
            .map(|snippet| snippet.text.trim().to_string())
            .unwrap_or_default();
        results.push(SearchResult {
            query: query.to_string(),
            title: title.to_string(),
            url,
            snippet,
        });
    }
    results
}

fn decode_search_url(href: &str) -> String {
    let trimmed = href.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    if trimmed.starts_with("//") {
        if let Some(value) = query_parameter(trimmed, "uddg") {
            return value;
        }
        return format!("https:{trimmed}");
    }
    if trimmed.starts_with('/') || trimmed.starts_with("l/?") {
        if let Some(value) = query_parameter(trimmed, "uddg") {
            return value;
        }
    }
    trimmed.to_string()
}

fn query_parameter(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key.eq_ignore_ascii_case(name) {
            return Some(percent_decode(value));
        }
    }
    None
}

pub(crate) fn validate_url(url: &str) -> Result<()> {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Ok(())
    } else {
        Err(AppError::invalid("URL must start with http:// or https://"))
    }
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[derive(Debug, Clone)]
struct Anchor {
    class: String,
    href: String,
    text: String,
}

fn anchors(html: &str) -> Vec<Anchor> {
    let mut anchors = Vec::new();
    let mut cursor = 0usize;
    while let Some(start) = find_ci(html, "<a", cursor) {
        let after = start + 2;
        match html[after..].chars().next() {
            Some(character) if character.is_whitespace() || character == '>' => {}
            _ => {
                cursor = after;
                continue;
            }
        }
        let Some(end) = find_tag_end(html, after) else {
            break;
        };
        let tag = &html[start..=end];
        let class = extract_attribute(tag, "class").unwrap_or_default();
        let href = extract_attribute(tag, "href").unwrap_or_default();
        let inner_start = end + 1;
        let close = find_ci(html, "</a>", inner_start);
        let inner_end = close.unwrap_or(inner_start);
        let text = clean_inline(&html[inner_start..inner_end]);
        anchors.push(Anchor { class, href, text });
        cursor = close.map(|index| index + 4).unwrap_or(inner_start);
    }
    anchors
}

fn has_class(class_attr: &str, wanted: &str) -> bool {
    class_attr
        .split_whitespace()
        .any(|token| token.eq_ignore_ascii_case(wanted))
}

fn clean_inline(input: &str) -> String {
    let without_tags = remove_tags(input);
    collapse_whitespace(&decode_entities(&without_tags))
}

fn remove_tags(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut quote: Option<char> = None;
    for character in html.chars() {
        if in_tag {
            if let Some(active_quote) = quote {
                if character == active_quote {
                    quote = None;
                }
            } else if character == '"' || character == '\'' {
                quote = Some(character);
            } else if character == '>' {
                in_tag = false;
                output.push(' ');
            }
        } else if character == '<' {
            in_tag = true;
            quote = None;
        } else {
            output.push(character);
        }
    }
    output
}

/// Convert an HTML document into readable inline text.
pub(crate) fn strip_html(html: &str) -> String {
    let mut text = html.to_string();
    for tag in ["script", "style", "noscript", "svg"] {
        text = remove_element(&text, tag);
    }
    text = remove_comments(&text);
    let text = remove_tags(&text);
    collapse_whitespace(&decode_entities(&text))
}

pub(crate) fn extract_title(html: &str) -> Option<String> {
    let start = find_ci(html, "<title", 0)?;
    let open_end = find_tag_end(html, start + 1)?;
    let close = find_ci(html, "</title>", open_end + 1)?;
    let title = clean_inline(&html[open_end + 1..close]);
    (!title.is_empty()).then_some(title)
}

pub(crate) fn extract_links(html: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    for anchor in anchors(html) {
        let href = anchor.href.trim().to_string();
        if href.is_empty()
            || href.starts_with('#')
            || href.to_ascii_lowercase().starts_with("javascript:")
        {
            continue;
        }
        let title = if anchor.text.trim().is_empty() {
            href.clone()
        } else {
            anchor.text.trim().to_string()
        };
        if seen.insert((href.clone(), title.clone())) {
            links.push((href, title));
        }
    }
    links
}

fn remove_element(input: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(start) = find_ci(input, &open, cursor) {
        let Some(open_end) = find_tag_end(input, start + open.len()) else {
            break;
        };
        output.push_str(&input[cursor..start]);
        if let Some(close_start) = find_ci(input, &close, open_end + 1) {
            cursor = close_start + close.len();
        } else {
            cursor = open_end + 1;
        }
    }
    output.push_str(&input[cursor..]);
    output
}

fn remove_comments(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(start) = find_ci(input, "<!--", cursor) {
        output.push_str(&input[cursor..start]);
        if let Some(end) = find_ci(input, "-->", start + 4) {
            cursor = end + 3;
        } else {
            cursor = input.len();
            break;
        }
    }
    output.push_str(&input[cursor..]);
    output
}

fn find_tag_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut index = start.min(bytes.len());
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn extract_attribute(tag: &str, wanted: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() && !bytes[index].is_ascii_whitespace() && bytes[index] != b'>' {
        index += 1;
    }
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' || bytes[index] == b'/' {
            index += 1;
            continue;
        }
        let name_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'>'
        {
            index += 1;
        }
        let attr_name = &tag[name_start..index];
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            let (value_start, value_end);
            if index < bytes.len() && (bytes[index] == b'"' || bytes[index] == b'\'') {
                let quote = bytes[index];
                index += 1;
                value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value_end = index;
                if index < bytes.len() {
                    index += 1;
                }
            } else {
                value_start = index;
                while index < bytes.len()
                    && !bytes[index].is_ascii_whitespace()
                    && bytes[index] != b'>'
                {
                    index += 1;
                }
                value_end = index;
            }
            if attr_name.eq_ignore_ascii_case(wanted) {
                return Some(decode_entities(&tag[value_start..value_end]));
            }
        }
    }
    None
}

fn find_ci(haystack: &str, needle: &str, start: usize) -> Option<usize> {
    let haystack = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return (start <= haystack.len()).then_some(start);
    }
    if start > haystack.len() || haystack.len() < needle.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    for index in start..=last {
        if haystack[index..index + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(index);
        }
    }
    None
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut characters = input.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if character != '&' {
            output.push(character);
            continue;
        }
        let rest = &input[index + 1..];
        let Some(semicolon) = rest.find(';') else {
            output.push(character);
            continue;
        };
        if semicolon > 12 {
            output.push(character);
            continue;
        }
        let entity = &rest[..semicolon];
        let decoded = match entity.to_ascii_lowercase().as_str() {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" | "#39" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            other if other.starts_with('#') => {
                let code = if let Some(hex) = other.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    other.parse::<u32>().ok()
                };
                code.and_then(char::from_u32).map(|value| value.to_string())
            }
            _ => None,
        };
        if let Some(decoded) = decoded {
            output.push_str(&decoded);
            for _ in 0..=semicolon {
                characters.next();
            }
        } else {
            output.push(character);
        }
    }
    output
}

fn percent_encode(input: &str) -> String {
    let mut output = String::new();
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                output.push(byte as char)
            }
            other => output.push_str(&format!("%{other:02X}")),
        }
    }
    output
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let high = hex(bytes[index + 1]);
                let low = hex(bytes[index + 2]);
                match (high, low) {
                    (Some(high), Some(low)) => {
                        output.push(high * 16 + low);
                        index += 3;
                    }
                    _ => {
                        output.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).to_string()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_scripts_and_decodes_entities() {
        let html = r#"<html><head><title>Hello &amp; welcome</title><style>.x{color:red}</style></head>
            <body><!-- comment --><h1>Read &lt;this&gt; &amp; that</h1><script>alert('x')</script>
            <p>Second&nbsp;paragraph</p></body></html>"#;
        assert_eq!(extract_title(html).as_deref(), Some("Hello & welcome"));
        let text = strip_html(html);
        assert!(text.contains("Read <this> & that"));
        assert!(text.contains("Second paragraph"));
        assert!(!text.contains("alert"));
        assert!(!text.contains("comment"));
        assert!(!text.contains("color:red"));
    }

    #[test]
    fn extracts_links_and_attributes() {
        let html = r#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&amp;rut=x">Rust <b>Language</b></a>
            <a class="result__snippet" href="x">A <b>language</b> empowering everyone</a>"#;
        let anchors = anchors(html);
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].text, "Rust Language");
        assert_eq!(
            decode_search_url(&anchors[0].href),
            "https://rust-lang.org/"
        );
        let parsed = parse_duckduckgo_results(html, "rust", 5);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://rust-lang.org/");
        assert!(parsed[0].snippet.contains("language"));
        let links = extract_links(html);
        assert_eq!(links.len(), 2);
    }

    #[test]
    fn encodes_and_decodes_query_parameters() {
        assert_eq!(percent_encode("rust language"), "rust%20language");
        assert_eq!(percent_decode("rust%20language+ok"), "rust language ok");
        assert!(validate_url("https://example.com").is_ok());
        assert!(validate_url("file:///etc/passwd").is_err());
    }
}
