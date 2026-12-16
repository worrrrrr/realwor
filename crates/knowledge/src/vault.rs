use crate::entry::{Confidence, Entry, Epistemic, KnowledgeError};
use crate::json::{self, Json};
use crate::time::validate_iso_date;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// A loaded Markdown vault. `vault/` is the source of truth; the SQLite index
/// and `entries.tsv` are generated artifacts.
#[derive(Debug, Clone)]
pub struct Vault {
    pub vault_dir: PathBuf,
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}

impl Vault {
    pub fn get(&self, id: &str) -> Option<&Entry> {
        let wanted = id.trim().to_lowercase();
        self.entries.iter().find(|entry| entry.id == wanted)
    }

    pub fn entry_path(&self, entry: &Entry) -> PathBuf {
        vault_entry_path(&self.vault_dir, entry)
    }
}

pub fn vault_entry_path(vault_dir: &Path, entry: &Entry) -> PathBuf {
    vault_dir
        .join(&entry.category)
        .join(format!("{}.md", entry.id))
}

pub fn vault_relative_path(entry: &Entry) -> String {
    format!("vault/{}/{}.md", entry.category, entry.id)
}

fn vault_error(path: &Path, message: impl Into<String>) -> KnowledgeError {
    KnowledgeError::Vault {
        path: path.display().to_string(),
        message: message.into(),
    }
}

fn quote(value: &str) -> String {
    json::quote(value)
}

fn render_list(key: &str, values: &[String], out: &mut String) {
    if values.is_empty() {
        out.push_str(&format!("{key}: []\n"));
        return;
    }
    out.push_str(&format!("{key}:\n"));
    for value in values {
        out.push_str(&format!("  - {}\n", quote(value)));
    }
}

/// Render one entry in the canonical Markdown vault format.
pub fn render_markdown(entry: &Entry) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: {}\n", quote(&entry.id)));
    out.push_str(&format!("category: {}\n", quote(&entry.category)));
    out.push_str(&format!("domain: {}\n", quote(&entry.domain)));
    out.push_str(&format!("entry_type: {}\n", quote(&entry.entry_type)));
    out.push_str(&format!("title_th: {}\n", quote(&entry.title_th)));
    out.push_str(&format!("title_en: {}\n", quote(&entry.title_en)));
    render_list("aliases", &entry.aliases, &mut out);
    render_list("tags", &entry.tags, &mut out);
    out.push_str(&format!("epistemic: {}\n", entry.epistemic.as_str()));
    out.push_str(&format!("confidence: {}\n", entry.confidence.as_str()));
    out.push_str(&format!("source: {}\n", quote(&entry.source)));
    out.push_str(&format!("last_reviewed: {}\n", quote(&entry.last_reviewed)));
    render_list("related_ids", &entry.related_ids, &mut out);
    render_list("contradicts", &entry.contradicts, &mut out);
    out.push_str(&format!("version: {}\n", entry.version));
    out.push_str("---\n\n");
    out.push_str("## Summary (TH)\n\n");
    out.push_str(&entry.summary_th);
    out.push_str("\n\n## Summary (EN)\n\n");
    out.push_str(&entry.summary_en);
    out.push_str("\n\n## Body (TH)\n\n");
    out.push_str(&entry.body_th);
    out.push_str("\n\n## Body (EN)\n\n");
    out.push_str(&entry.body_en);
    out.push('\n');
    out
}

fn parse_quoted_or_raw(raw: &str, path: &str, field: &str) -> Result<String, KnowledgeError> {
    let raw = raw.trim();
    if raw.starts_with('"') {
        let value = json::parse(raw).map_err(|(_, message)| KnowledgeError::Vault {
            path: path.to_string(),
            message: format!("invalid quoted scalar for {field}: {message}"),
        })?;
        value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| vault_error(Path::new(path), format!("{field} must be a string")))
    } else {
        Ok(raw.to_string())
    }
}

fn parse_inline_list(raw: &str, path: &str, field: &str) -> Result<Vec<String>, KnowledgeError> {
    let value = json::parse(raw).map_err(|(_, message)| KnowledgeError::Vault {
        path: path.to_string(),
        message: format!("invalid JSON list for {field}: {message}"),
    })?;
    let Json::Array(values) = value else {
        return Err(vault_error(
            Path::new(path),
            format!("{field} must be an array"),
        ));
    };
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        out.push(value.as_str().map(str::to_string).ok_or_else(|| {
            vault_error(
                Path::new(path),
                format!("{field} must contain only strings"),
            )
        })?);
    }
    Ok(out)
}

fn body_section(lines: &[&str], heading: &str, path: &str) -> Result<String, KnowledgeError> {
    let Some(index) = lines.iter().position(|line| line.trim_end() == heading) else {
        return Err(vault_error(
            Path::new(path),
            format!("missing section '{heading}'"),
        ));
    };
    let mut content: Vec<&str> = Vec::new();
    for line in &lines[index + 1..] {
        if line.starts_with("## ") {
            break;
        }
        content.push(line);
    }
    while content.first().is_some_and(|line| line.trim().is_empty()) {
        content.remove(0);
    }
    while content.last().is_some_and(|line| line.trim().is_empty()) {
        content.pop();
    }
    Ok(content.join("\n"))
}

/// Parse one Markdown vault file (frontmatter + four body sections).
pub fn parse_markdown(input: &str, path: &str) -> Result<Entry, KnowledgeError> {
    let lines: Vec<&str> = input.lines().collect();
    if lines.first().map(|line| line.trim_end()) != Some("---") {
        return Err(vault_error(
            Path::new(path),
            "frontmatter must start with '---'",
        ));
    }
    let Some(frontmatter_end) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| line.trim_end() == "---")
        .map(|(index, _)| index)
    else {
        return Err(vault_error(
            Path::new(path),
            "frontmatter closing '---' not found",
        ));
    };
    let frontmatter = &lines[1..frontmatter_end];
    let body_lines = &lines[frontmatter_end + 1..];

    const LIST_KEYS: [&str; 4] = ["aliases", "tags", "related_ids", "contradicts"];
    let mut scalars: HashMap<String, String> = HashMap::new();
    let mut lists: HashMap<String, Vec<String>> = HashMap::new();
    let mut current_list: Option<String> = None;

    for (offset, line) in frontmatter.iter().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some(rest) = line.trim_start().strip_prefix("- ") {
            let Some(key) = current_list.as_deref() else {
                return Err(vault_error(
                    Path::new(path),
                    format!("line {}: list item without a list key", offset + 2),
                ));
            };
            let item = parse_quoted_or_raw(rest, path, key)?;
            lists.entry(key.to_string()).or_default().push(item);
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(vault_error(
                Path::new(path),
                format!("line {}: expected 'key: value'", offset + 2),
            ));
        };
        let key = key.trim().to_string();
        let value = value.trim();
        if LIST_KEYS.contains(&key.as_str()) {
            if value.is_empty() {
                current_list = Some(key.clone());
                lists.entry(key).or_default();
            } else {
                current_list = None;
                let parsed = if value.starts_with('[') {
                    parse_inline_list(value, path, &key)?
                } else {
                    vec![parse_quoted_or_raw(value, path, &key)?]
                };
                lists.insert(key, parsed);
            }
        } else {
            current_list = None;
            let parsed = parse_quoted_or_raw(value, path, &key)?;
            scalars.insert(key, parsed);
        }
    }

    let required = |key: &str| -> Result<String, KnowledgeError> {
        scalars
            .get(key)
            .cloned()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| KnowledgeError::EmptyField {
                line: 1,
                entry_id: scalars.get("id").cloned().unwrap_or_default(),
                field: leak_key(key),
            })
    };
    let id = required("id")?.trim().to_lowercase();
    let category = required("category")?.trim().to_lowercase();
    let domain = required("domain")?.trim().to_lowercase();
    let entry_type = required("entry_type")?.trim().to_lowercase();
    let title_th = required("title_th")?;
    let title_en = required("title_en")?;
    let epistemic_raw = required("epistemic")?;
    let epistemic =
        Epistemic::parse(&epistemic_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
            line: 1,
            entry_id: id.clone(),
            field: "epistemic",
            value: epistemic_raw.clone(),
            allowed: Epistemic::allowed(),
        })?;
    let confidence_raw = required("confidence")?;
    let confidence =
        Confidence::parse(&confidence_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
            line: 1,
            entry_id: id.clone(),
            field: "confidence",
            value: confidence_raw.clone(),
            allowed: Confidence::allowed(),
        })?;
    let source = required("source")?;
    let last_reviewed = required("last_reviewed")?;
    if !validate_iso_date(&last_reviewed) {
        return Err(KnowledgeError::InvalidDate {
            line: 1,
            entry_id: id.clone(),
            field: "last_reviewed",
            value: last_reviewed,
        });
    }
    let version_raw = scalars
        .get("version")
        .cloned()
        .unwrap_or_else(|| "1".to_string());
    let version: u32 = version_raw
        .parse()
        .ok()
        .filter(|value| *value >= 1)
        .ok_or_else(|| KnowledgeError::InvalidVersion {
            line: 1,
            entry_id: id.clone(),
            value: version_raw.clone(),
        })?;

    let summary_th = body_section(body_lines, "## Summary (TH)", path)?;
    let summary_en = body_section(body_lines, "## Summary (EN)", path)?;
    let body_th = body_section(body_lines, "## Body (TH)", path)?;
    let body_en = body_section(body_lines, "## Body (EN)", path)?;

    Ok(Entry {
        id,
        category,
        domain,
        entry_type,
        title_th,
        title_en,
        aliases: lists.remove("aliases").unwrap_or_default(),
        tags: lists
            .remove("tags")
            .unwrap_or_default()
            .into_iter()
            .map(|tag| tag.to_lowercase())
            .collect(),
        summary_th,
        summary_en,
        body_th,
        body_en,
        source,
        epistemic,
        confidence,
        last_reviewed,
        related_ids: lists.remove("related_ids").unwrap_or_default(),
        contradicts: lists.remove("contradicts").unwrap_or_default(),
        version,
        embedding: None,
    })
}

fn leak_key(key: &str) -> &'static str {
    match key {
        "id" => "id",
        "category" => "category",
        "domain" => "domain",
        "entry_type" => "entry_type",
        "title_th" => "title_th",
        "title_en" => "title_en",
        "epistemic" => "epistemic",
        "confidence" => "confidence",
        "source" => "source",
        "last_reviewed" => "last_reviewed",
        _ => "field",
    }
}

fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), KnowledgeError> {
    let read_dir = fs::read_dir(dir).map_err(|error| KnowledgeError::Io {
        path: dir.display().to_string(),
        message: error.to_string(),
    })?;
    for item in read_dir {
        let item = item.map_err(|error| KnowledgeError::Io {
            path: dir.display().to_string(),
            message: error.to_string(),
        })?;
        let path = item.path();
        if path.is_dir() {
            collect_markdown_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "md") {
            out.push(path);
        }
    }
    Ok(())
}

/// Load every `*.md` file in `vault_dir` into entries (deterministic path order).
pub fn load_vault(vault_dir: impl AsRef<Path>) -> Result<Vault, KnowledgeError> {
    let vault_dir = vault_dir.as_ref().to_path_buf();
    if !vault_dir.is_dir() {
        return Err(vault_error(&vault_dir, "vault directory not found"));
    }
    let mut files = Vec::new();
    collect_markdown_files(&vault_dir, &mut files)?;
    files.sort();
    let mut entries = Vec::with_capacity(files.len());
    let mut seen = HashSet::new();
    for file in files {
        let text = fs::read_to_string(&file).map_err(|error| KnowledgeError::Io {
            path: file.display().to_string(),
            message: error.to_string(),
        })?;
        let entry = parse_markdown(&text, &file.display().to_string())?;
        let relative = file
            .strip_prefix(&vault_dir)
            .map_err(|_| vault_error(&file, "file is outside vault directory"))?;
        let parent = relative
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let stem = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        if parent != entry.category {
            return Err(vault_error(
                &file,
                format!(
                    "category '{}' does not match parent directory '{parent}'",
                    entry.category
                ),
            ));
        }
        if stem != entry.id {
            return Err(vault_error(
                &file,
                format!("id '{}' does not match file stem '{stem}'", entry.id),
            ));
        }
        if !seen.insert(entry.id.clone()) {
            return Err(KnowledgeError::DuplicateId {
                line: 0,
                id: entry.id,
            });
        }
        entries.push(entry);
    }

    let ids: HashSet<String> = entries.iter().map(|entry| entry.id.clone()).collect();
    let mut warnings = Vec::new();
    for entry in &entries {
        for related in &entry.related_ids {
            if !ids.contains(related) {
                warnings.push(format!(
                    "entry '{}': related_ids references unknown entry '{}'",
                    entry.id, related
                ));
            }
        }
        for other in &entry.contradicts {
            if !ids.contains(other) {
                warnings.push(format!(
                    "entry '{}': contradicts references unknown entry '{}'",
                    entry.id, other
                ));
            }
        }
    }
    Ok(Vault {
        vault_dir,
        entries,
        warnings,
    })
}

/// Write one entry to `vault/<category>/<id>.md`.
pub fn write_entry(vault_dir: &Path, entry: &Entry) -> Result<PathBuf, KnowledgeError> {
    let path = vault_entry_path(vault_dir, entry);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| KnowledgeError::Io {
            path: parent.display().to_string(),
            message: error.to_string(),
        })?;
    }
    fs::write(&path, render_markdown(entry)).map_err(|error| KnowledgeError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    Ok(path)
}

/// Make the vault match `entries`: write all entries and remove stale `.md`
/// files. Used after imports/mutations when the vault is authoritative.
pub fn sync_vault(vault_dir: &Path, entries: &[Entry]) -> Result<(), KnowledgeError> {
    fs::create_dir_all(vault_dir).map_err(|error| KnowledgeError::Io {
        path: vault_dir.display().to_string(),
        message: error.to_string(),
    })?;
    let expected: HashSet<PathBuf> = entries
        .iter()
        .map(|entry| vault_entry_path(vault_dir, entry))
        .collect();
    for entry in entries {
        write_entry(vault_dir, entry)?;
    }
    let mut files = Vec::new();
    collect_markdown_files(vault_dir, &mut files)?;
    for file in files {
        if !expected.contains(&file) {
            fs::remove_file(&file).map_err(|error| KnowledgeError::Io {
                path: file.display().to_string(),
                message: error.to_string(),
            })?;
        }
        // Remove now-empty category directories.
        if let Some(parent) = file.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    Ok(())
}
