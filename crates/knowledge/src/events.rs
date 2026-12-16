use crate::codec::{entry_from_json, entry_to_json};
use crate::entry::{Entry, KnowledgeError};
use crate::json::{self, Json};

pub const EVENT_OPS: [&str; 5] = ["add", "update", "remove", "import", "reconcile"];
pub const EVENT_ACTORS: [&str; 3] = ["cli", "api", "runtime"];

/// One append-only audit event.
///
/// `before_hash` is empty on `add` and `after_hash` is empty on `remove`.
/// The optional entry snapshots are not part of the required JSON schema; they
/// are stored so `history` and `snapshot_at` remain useful across reloads.
/// `entries.tsv` remains the authoritative source of current content.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub ts: String,
    pub op: String,
    pub id: String,
    pub actor: String,
    pub reason: String,
    pub before_hash: String,
    pub after_hash: String,
    pub source: String,
    pub before_entry: Option<Entry>,
    pub after_entry: Option<Entry>,
    pub snapshot: Option<Vec<Entry>>,
}

impl Event {
    pub(crate) fn to_json(&self) -> Json {
        let mut fields = vec![
            ("ts".to_string(), Json::String(self.ts.clone())),
            ("op".to_string(), Json::String(self.op.clone())),
            ("id".to_string(), Json::String(self.id.clone())),
            ("actor".to_string(), Json::String(self.actor.clone())),
            ("reason".to_string(), Json::String(self.reason.clone())),
            (
                "before_hash".to_string(),
                Json::String(self.before_hash.clone()),
            ),
            (
                "after_hash".to_string(),
                Json::String(self.after_hash.clone()),
            ),
            ("source".to_string(), Json::String(self.source.clone())),
        ];
        if let Some(entry) = &self.before_entry {
            fields.push(("before_entry".to_string(), entry_to_json(entry)));
        }
        if let Some(entry) = &self.after_entry {
            fields.push(("after_entry".to_string(), entry_to_json(entry)));
        }
        if let Some(snapshot) = &self.snapshot {
            let array = Json::Array(snapshot.iter().map(entry_to_json).collect());
            fields.push(("snapshot".to_string(), array));
        }
        Json::Object(fields)
    }
}

pub(crate) fn event_to_json_line(event: &Event) -> String {
    format!("{}\n", event.to_json())
}

pub(crate) fn parse_event_line(line: &str, line_no: usize) -> Result<Event, KnowledgeError> {
    let value = json::parse(line).map_err(|(error_line, message)| KnowledgeError::Json {
        line: line_no.max(error_line),
        message,
    })?;
    if value.as_object().is_none() {
        return Err(KnowledgeError::Json {
            line: line_no,
            message: "event must be a JSON object".to_string(),
        });
    }
    let required = |key: &str| -> Result<String, KnowledgeError> {
        value
            .get(key)
            .and_then(Json::as_str)
            .map(str::to_string)
            .ok_or_else(|| KnowledgeError::Json {
                line: line_no,
                message: format!("event is missing string field '{key}'"),
            })
    };
    let op = required("op")?;
    if !EVENT_OPS.contains(&op.as_str()) {
        return Err(KnowledgeError::Json {
            line: line_no,
            message: format!("unknown event op '{op}'"),
        });
    }
    let actor = required("actor")?;
    if !EVENT_ACTORS.contains(&actor.as_str()) {
        return Err(KnowledgeError::Json {
            line: line_no,
            message: format!("unknown event actor '{actor}'"),
        });
    }
    let optional_entry = |key: &str| -> Result<Option<Entry>, KnowledgeError> {
        match value.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(item) => entry_from_json(item, line_no).map(Some),
        }
    };
    let optional_snapshot = |key: &str| -> Result<Option<Vec<Entry>>, KnowledgeError> {
        match value.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::Array(items)) => {
                let mut entries = Vec::with_capacity(items.len());
                for item in items {
                    entries.push(entry_from_json(item, line_no)?);
                }
                Ok(Some(entries))
            }
            Some(_) => Err(KnowledgeError::Json {
                line: line_no,
                message: format!("event field '{key}' must be an array"),
            }),
        }
    };
    Ok(Event {
        ts: required("ts")?,
        op,
        id: required("id")?,
        actor,
        reason: required("reason")?,
        before_hash: required("before_hash")?,
        after_hash: required("after_hash")?,
        source: required("source")?,
        before_entry: optional_entry("before_entry")?,
        after_entry: optional_entry("after_entry")?,
        snapshot: optional_snapshot("snapshot")?,
    })
}

/// Stable content hash (FNV-1a 64-bit, hex). Used only for audit comparisons.
pub(crate) fn stable_hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Hash of one entry's canonical JSON (excludes `embedding`).
pub(crate) fn entry_hash(entry: &Entry) -> String {
    stable_hash(&entry_to_json(entry).to_string())
}

/// Hash of the full dataset in its current order.
pub(crate) fn dataset_hash(entries: &[Entry]) -> String {
    stable_hash(&crate::codec::entries_to_json(entries))
}

/// Parse every non-blank line of an events.jsonl file.
pub(crate) fn parse_events_jsonl(input: &str) -> (Vec<Event>, Vec<String>) {
    let mut events = Vec::new();
    let mut warnings = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match parse_event_line(line, index + 1) {
            Ok(event) => events.push(event),
            Err(error) => warnings.push(format!("events.jsonl line {}: {error}", index + 1)),
        }
    }
    (events, warnings)
}

/// Serialize the whole event list as JSONL.
pub(crate) fn events_to_jsonl(events: &[Event]) -> String {
    let mut out = String::new();
    for event in events {
        out.push_str(&event_to_json_line(event));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::{Confidence, Epistemic};

    fn sample_entry() -> Entry {
        Entry {
            id: "x".to_string(),
            category: "general".to_string(),
            domain: "applied-tools".to_string(),
            entry_type: "reference".to_string(),
            title_th: "ชื่อ".to_string(),
            title_en: "Title".to_string(),
            aliases: vec!["alias".to_string()],
            tags: vec!["tag".to_string()],
            summary_th: "สรุป".to_string(),
            summary_en: "Summary".to_string(),
            body_th: "เนื้อหา".to_string(),
            body_en: "Body".to_string(),
            source: "source".to_string(),
            epistemic: Epistemic::Empirical,
            confidence: Confidence::Medium,
            last_reviewed: "2026-12-16".to_string(),
            related_ids: vec![],
            contradicts: vec![],
            version: 1,
            embedding: None,
        }
    }

    #[test]
    fn event_roundtrips_through_jsonl() {
        let event = Event {
            ts: "2026-12-16T10:00:00.000Z".to_string(),
            op: "add".to_string(),
            id: "x".to_string(),
            actor: "api".to_string(),
            reason: "test".to_string(),
            before_hash: String::new(),
            after_hash: "abc".to_string(),
            source: "source".to_string(),
            before_entry: None,
            after_entry: Some(sample_entry()),
            snapshot: None,
        };
        let line = event_to_json_line(&event);
        let parsed = parse_event_line(line.trim(), 1).unwrap();
        assert_eq!(parsed, event);
    }

    #[test]
    fn malformed_event_line_is_reported() {
        assert!(parse_event_line("not json", 3).is_err());
        assert!(parse_event_line(r#"{"op":"add"}"#, 4).is_err());
    }
}
