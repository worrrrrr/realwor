use crate::entry::{
    default_domain_for_category, default_entry_type_for_category, Confidence, Entry, Epistemic,
    KnowledgeError,
};
use crate::json::{self, Json};
use crate::time::validate_iso_date;

/// Serialize one entry as a JSON object with a fixed key order.
pub(crate) fn entry_to_json(entry: &Entry) -> Json {
    let string = |value: &str| Json::String(value.to_string());
    let string_list = |values: &[String]| {
        Json::Array(
            values
                .iter()
                .map(|value| Json::String(value.clone()))
                .collect(),
        )
    };
    Json::Object(vec![
        ("id".to_string(), string(&entry.id)),
        ("category".to_string(), string(&entry.category)),
        ("domain".to_string(), string(&entry.domain)),
        ("entry_type".to_string(), string(&entry.entry_type)),
        ("title_th".to_string(), string(&entry.title_th)),
        ("title_en".to_string(), string(&entry.title_en)),
        ("aliases".to_string(), string_list(&entry.aliases)),
        ("tags".to_string(), string_list(&entry.tags)),
        ("summary_th".to_string(), string(&entry.summary_th)),
        ("summary_en".to_string(), string(&entry.summary_en)),
        ("body_th".to_string(), string(&entry.body_th)),
        ("body_en".to_string(), string(&entry.body_en)),
        ("source".to_string(), string(&entry.source)),
        ("epistemic".to_string(), string(entry.epistemic.as_str())),
        ("confidence".to_string(), string(entry.confidence.as_str())),
        ("last_reviewed".to_string(), string(&entry.last_reviewed)),
        ("related_ids".to_string(), string_list(&entry.related_ids)),
        ("contradicts".to_string(), string_list(&entry.contradicts)),
        ("version".to_string(), Json::Number(entry.version as f64)),
    ])
}

/// Serialize entries as a compact JSON array followed by a newline.
pub fn entries_to_json(entries: &[Entry]) -> String {
    let array = Json::Array(entries.iter().map(entry_to_json).collect());
    format!("{array}\n")
}

fn required_string(
    object: &Json,
    key: &str,
    line: usize,
    entry_id: &str,
) -> Result<String, KnowledgeError> {
    object
        .get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or_else(|| KnowledgeError::Json {
            line,
            message: format!("entry '{entry_id}': missing or non-string field '{key}'"),
        })
}

fn string_list(
    object: &Json,
    key: &str,
    line: usize,
    entry_id: &str,
) -> Result<Vec<String>, KnowledgeError> {
    match object.get(key) {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(values)) => {
            let mut out = Vec::with_capacity(values.len());
            for value in values {
                let text = value.as_str().ok_or_else(|| KnowledgeError::Json {
                    line,
                    message: format!(
                        "entry '{entry_id}': field '{key}' must be an array of strings"
                    ),
                })?;
                out.push(text.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(KnowledgeError::Json {
            line,
            message: format!("entry '{entry_id}': field '{key}' must be an array"),
        }),
    }
}

/// Parse one entry from a JSON object.
pub(crate) fn entry_from_json(value: &Json, line: usize) -> Result<Entry, KnowledgeError> {
    if value.as_object().is_none() {
        return Err(KnowledgeError::Json {
            line,
            message: "entry must be a JSON object".to_string(),
        });
    }
    let id = required_string(value, "id", line, "<unknown>")?
        .trim()
        .to_lowercase();
    if id.is_empty() {
        return Err(KnowledgeError::EmptyField {
            line,
            entry_id: id,
            field: "id",
        });
    }
    let category = required_string(value, "category", line, &id)?
        .trim()
        .to_lowercase();
    let domain = match value.get("domain").and_then(Json::as_str) {
        Some(domain) if !domain.trim().is_empty() => domain.trim().to_lowercase(),
        _ => default_domain_for_category(&category).to_string(),
    };
    let entry_type = match value.get("entry_type").and_then(Json::as_str) {
        Some(entry_type) if !entry_type.trim().is_empty() => entry_type.trim().to_lowercase(),
        _ => default_entry_type_for_category(&category).to_string(),
    };
    let text_fields = [
        "title_th",
        "title_en",
        "summary_th",
        "summary_en",
        "body_th",
        "body_en",
        "source",
    ];
    let mut texts = Vec::with_capacity(text_fields.len());
    for field in text_fields {
        let text = required_string(value, field, line, &id)?;
        if text.is_empty() {
            return Err(KnowledgeError::EmptyField {
                line,
                entry_id: id,
                field: field_static(field),
            });
        }
        texts.push(text);
    }
    if category.is_empty() {
        return Err(KnowledgeError::EmptyField {
            line,
            entry_id: id,
            field: "category",
        });
    }
    let aliases = string_list(value, "aliases", line, &id)?;
    let tags = string_list(value, "tags", line, &id)?
        .into_iter()
        .map(|tag| tag.to_lowercase())
        .collect();
    let epistemic_raw = required_string(value, "epistemic", line, &id)?;
    let epistemic =
        Epistemic::parse(&epistemic_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
            line,
            entry_id: id.clone(),
            field: "epistemic",
            value: epistemic_raw,
            allowed: Epistemic::allowed(),
        })?;
    let confidence_raw = required_string(value, "confidence", line, &id)?;
    let confidence =
        Confidence::parse(&confidence_raw).ok_or_else(|| KnowledgeError::InvalidEnum {
            line,
            entry_id: id.clone(),
            field: "confidence",
            value: confidence_raw,
            allowed: Confidence::allowed(),
        })?;
    let last_reviewed = required_string(value, "last_reviewed", line, &id)?;
    if !validate_iso_date(&last_reviewed) {
        return Err(KnowledgeError::InvalidDate {
            line,
            entry_id: id,
            field: "last_reviewed",
            value: last_reviewed,
        });
    }
    let related_ids = string_list(value, "related_ids", line, &id)?;
    let contradicts = string_list(value, "contradicts", line, &id)?;
    let version_value = value.get("version").and_then(Json::as_f64).unwrap_or(1.0);
    if version_value.fract() != 0.0 || version_value < 1.0 || version_value > u32::MAX as f64 {
        return Err(KnowledgeError::InvalidVersion {
            line,
            entry_id: id,
            value: version_value.to_string(),
        });
    }
    Ok(Entry {
        id,
        category,
        domain,
        entry_type,
        title_th: texts[0].clone(),
        title_en: texts[1].clone(),
        aliases,
        tags,
        summary_th: texts[2].clone(),
        summary_en: texts[3].clone(),
        body_th: texts[4].clone(),
        body_en: texts[5].clone(),
        source: texts[6].clone(),
        epistemic,
        confidence,
        last_reviewed,
        related_ids,
        contradicts,
        version: version_value as u32,
        embedding: None,
    })
}

fn field_static(field: &str) -> &'static str {
    match field {
        "title_th" => "title_th",
        "title_en" => "title_en",
        "summary_th" => "summary_th",
        "summary_en" => "summary_en",
        "body_th" => "body_th",
        "body_en" => "body_en",
        "source" => "source",
        _ => "field",
    }
}

/// Parse a JSON array of entries, or an object with an `entries` array.
pub fn parse_entries_json(input: &str) -> Result<Vec<Entry>, KnowledgeError> {
    let value =
        json::parse(input).map_err(|(line, message)| KnowledgeError::Json { line, message })?;
    let array = match &value {
        Json::Array(values) => values,
        Json::Object(_) => value
            .get("entries")
            .and_then(Json::as_array)
            .ok_or_else(|| KnowledgeError::Json {
                line: 1,
                message: "top-level JSON must be an array or an object with an 'entries' array"
                    .to_string(),
            })?,
        _ => {
            return Err(KnowledgeError::Json {
                line: 1,
                message: "top-level JSON must be an array of entries".to_string(),
            })
        }
    };
    let mut entries = Vec::with_capacity(array.len());
    for (index, item) in array.iter().enumerate() {
        entries.push(entry_from_json(item, index + 1)?);
    }
    Ok(entries)
}

/// Serialize entries as 17-column TSV rows (no header comments).
pub fn entries_to_tsv(entries: &[Entry]) -> String {
    let mut out = String::new();
    for entry in entries {
        out.push_str(&entry_to_tsv_row(entry));
        out.push('\n');
    }
    out
}

pub(crate) fn entry_to_tsv_row(entry: &Entry) -> String {
    let aliases = entry.aliases.join("|");
    let tags = entry.tags.join("|");
    let related = entry.related_ids.join(";");
    let contradicts = entry.contradicts.join(";");
    let version = entry.version.to_string();
    let domain = entry.domain.as_str();
    let entry_type = entry.entry_type.as_str();
    [
        entry.id.as_str(),
        entry.category.as_str(),
        entry.title_th.as_str(),
        entry.title_en.as_str(),
        aliases.as_str(),
        tags.as_str(),
        entry.summary_th.as_str(),
        entry.summary_en.as_str(),
        entry.body_th.as_str(),
        entry.body_en.as_str(),
        entry.source.as_str(),
        entry.epistemic.as_str(),
        entry.confidence.as_str(),
        entry.last_reviewed.as_str(),
        related.as_str(),
        contradicts.as_str(),
        version.as_str(),
        domain,
        entry_type,
    ]
    .into_iter()
    .map(escape_tsv_field)
    .collect::<Vec<_>>()
    .join("\t")
}

/// TSV fields are single-line: escape characters that would break the row.
pub(crate) fn escape_tsv_field(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    for ch in field.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

/// Reverse [`escape_tsv_field`] for reading generated/legacy TSV rows.
pub(crate) fn unescape_tsv_field(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
