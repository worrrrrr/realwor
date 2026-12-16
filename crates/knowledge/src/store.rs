use crate::base::{parse_tsv_with_warnings, KnowledgeBase, Paths};
use crate::codec::{entries_to_json, entries_to_tsv, parse_entries_json};
use crate::entry::{Entry, KnowledgeError};
use crate::events::{
    dataset_hash, entry_hash, event_to_json_line, events_to_jsonl, parse_events_jsonl, Event,
};
use crate::lint::duplicate_against;
use crate::time::{next_timestamp, parse_timestamp_ms, validate_iso_date};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Import behavior for JSON/TSV imports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Merge,
    Replace,
}

impl ImportMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "merge" => Some(ImportMode::Merge),
            "replace" => Some(ImportMode::Replace),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    pub removed: usize,
}

fn io_error(path: &Path, error: std::io::Error) -> KnowledgeError {
    KnowledgeError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

fn read_text(path: &Path) -> Result<String, KnowledgeError> {
    fs::read_to_string(path).map_err(|error| io_error(path, error))
}

/// Replay events up to an optional timestamp. Earlier content comes from the
/// snapshots stored on events; when a snapshot is absent, current entries are
/// used as a best-effort fallback.
pub(crate) fn replay_events(
    events: &[Event],
    cutoff: Option<&str>,
    current: &[Entry],
) -> Vec<Entry> {
    let mut state: Vec<Entry> = Vec::new();
    let upsert = |state: &mut Vec<Entry>, entry: Entry| {
        if let Some(index) = state.iter().position(|item| item.id == entry.id) {
            state[index] = entry;
        } else {
            state.push(entry);
        }
    };
    for event in events {
        if let Some(cutoff) = cutoff {
            if event.ts.as_str() > cutoff {
                continue;
            }
        }
        match event.op.as_str() {
            "import" | "reconcile" => {
                if let Some(snapshot) = &event.snapshot {
                    state = snapshot.clone();
                } else {
                    state = current.to_vec();
                }
            }
            "add" | "update" => {
                if let Some(entry) = &event.after_entry {
                    upsert(&mut state, entry.clone());
                } else if let Some(entry) = current.iter().find(|entry| entry.id == event.id) {
                    upsert(&mut state, entry.clone());
                }
            }
            "remove" => {
                state.retain(|entry| entry.id != event.id);
            }
            _ => {}
        }
    }
    state
}

impl KnowledgeBase {
    /// Open a directory-backed store. Missing `entries.tsv` starts empty;
    /// missing events are reported as a warning and current content still comes
    /// from the TSV.
    pub fn open_dir(dir: impl AsRef<Path>) -> Result<Self, KnowledgeError> {
        let paths = Paths::for_dir(dir);
        let mut base = Self::new();
        base.paths = Some(paths.clone());

        if paths.entries.exists() {
            let text = read_text(&paths.entries)?;
            let (entries, warnings) = parse_tsv_with_warnings(&text)?;
            base.entries = entries;
            base.warnings.extend(warnings);
        } else {
            base.warnings.push(format!(
                "entries.tsv not found at {}; starting with an empty knowledge base",
                paths.entries.display()
            ));
        }

        if paths.events.exists() {
            let text = read_text(&paths.events)?;
            let (events, warnings) = parse_events_jsonl(&text);
            base.warnings.extend(warnings);
            base.last_ts_ms = events
                .iter()
                .filter_map(|event| parse_timestamp_ms(&event.ts))
                .max()
                .unwrap_or(0);
            if !events.is_empty() {
                let state = replay_events(&events, None, &base.entries);
                if state != base.entries {
                    base.warnings.push(
                        "events.jsonl disagrees with entries.tsv; continuing with entries.tsv as the source of truth"
                            .to_string(),
                    );
                }
            }
            base.events = events;
        } else {
            base.warnings.push(format!(
                "events.jsonl not found at {}; event history is empty until reconcile",
                paths.events.display()
            ));
        }

        base.load_embeddings_sidecar();
        Ok(base)
    }

    /// Like [`Self::open_dir`], but `entries.tsv` must exist.
    pub fn load_dir(dir: impl AsRef<Path>) -> Result<Self, KnowledgeError> {
        let paths = Paths::for_dir(&dir);
        if !paths.entries.exists() {
            return Err(KnowledgeError::Io {
                path: paths.entries.display().to_string(),
                message: "entries.tsv not found".to_string(),
            });
        }
        Self::open_dir(dir)
    }

    fn next_ts(&mut self) -> String {
        next_timestamp(&mut self.last_ts_ms)
    }

    fn append_event_file(&self, event: &Event) -> Result<(), KnowledgeError> {
        let Some(paths) = &self.paths else {
            return Ok(());
        };
        fs::create_dir_all(&paths.dir).map_err(|error| io_error(&paths.dir, error))?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&paths.events)
            .map_err(|error| io_error(&paths.events, error))?;
        file.write_all(event_to_json_line(event).as_bytes())
            .map_err(|error| io_error(&paths.events, error))?;
        file.flush().map_err(|error| io_error(&paths.events, error))
    }

    fn record_event(&mut self, event: Event) -> Result<(), KnowledgeError> {
        // Append the event before the TSV is rewritten.
        self.append_event_file(&event)?;
        self.events.push(event);
        Ok(())
    }

    /// Rewrite `entries.tsv` from the in-memory entries (file-backed stores).
    pub fn save_tsv(&self) -> Result<(), KnowledgeError> {
        let Some(paths) = &self.paths else {
            return Ok(());
        };
        fs::create_dir_all(&paths.dir).map_err(|error| io_error(&paths.dir, error))?;
        fs::write(&paths.entries, entries_to_tsv(&self.entries))
            .map_err(|error| io_error(&paths.entries, error))?;
        if self.entries.iter().any(|entry| entry.embedding.is_some()) {
            self.save_embeddings_sidecar()?;
        }
        Ok(())
    }

    /// Validate an entry before a mutation. Returns a clear error naming the
    /// entry id and the offending field.
    fn validate_entry(entry: &Entry) -> Result<(), KnowledgeError> {
        let empty = |field: &'static str| KnowledgeError::EmptyField {
            line: 0,
            entry_id: entry.id.clone(),
            field,
        };
        for (field, value) in [
            ("id", entry.id.as_str()),
            ("category", entry.category.as_str()),
            ("title_th", entry.title_th.as_str()),
            ("title_en", entry.title_en.as_str()),
            ("summary_th", entry.summary_th.as_str()),
            ("summary_en", entry.summary_en.as_str()),
            ("body_th", entry.body_th.as_str()),
            ("body_en", entry.body_en.as_str()),
            ("source", entry.source.as_str()),
            ("last_reviewed", entry.last_reviewed.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(empty(field));
            }
        }
        if !validate_iso_date(&entry.last_reviewed) {
            return Err(KnowledgeError::InvalidDate {
                line: 0,
                entry_id: entry.id.clone(),
                field: "last_reviewed",
                value: entry.last_reviewed.clone(),
            });
        }
        if entry.version == 0 {
            return Err(KnowledgeError::InvalidVersion {
                line: 0,
                entry_id: entry.id.clone(),
                value: "0".to_string(),
            });
        }
        Ok(())
    }

    fn normalize_new_entry(mut entry: Entry) -> Entry {
        entry.id = entry.id.trim().to_lowercase();
        entry.category = entry.category.trim().to_lowercase();
        entry.tags = entry
            .tags
            .into_iter()
            .map(|tag| tag.to_lowercase())
            .collect();
        if entry.version == 0 {
            entry.version = 1;
        }
        entry
    }

    /// Add an entry (duplicate title/alias is rejected). See
    /// [`Self::add_with_options`] for the `force` escape hatch.
    pub fn add(&mut self, entry: Entry) -> Result<(), KnowledgeError> {
        self.add_with_options(entry, false)
    }

    /// Add an entry, optionally forcing past duplicate title/alias detection.
    /// A duplicate id is always rejected. When the new entry declares
    /// `contradicts` targets, back-references are added with `update` events.
    pub fn add_with_options(&mut self, entry: Entry, force: bool) -> Result<(), KnowledgeError> {
        let entry = Self::normalize_new_entry(entry);
        Self::validate_entry(&entry)?;
        if self.entries.iter().any(|existing| existing.id == entry.id) {
            return Err(KnowledgeError::AlreadyExists {
                id: entry.id.clone(),
            });
        }
        if !force {
            if let Some(duplicate) = duplicate_against(&self.entries, &entry) {
                return Err(KnowledgeError::DuplicateOf(duplicate.second_id));
            }
        }
        let ts = self.next_ts();
        let event = Event {
            ts,
            op: "add".to_string(),
            id: entry.id.clone(),
            actor: self.actor.clone(),
            reason: "add entry".to_string(),
            before_hash: String::new(),
            after_hash: entry_hash(&entry),
            source: entry.source.clone(),
            before_entry: None,
            after_entry: Some(entry.clone()),
            snapshot: None,
        };
        // Event is appended before the new entry is written to the TSV.
        self.record_event(event)?;
        let new_id = entry.id.clone();
        let contradict_targets = entry.contradicts.clone();
        self.entries.push(entry);
        self.save_tsv()?;

        // Auto back-reference contradictions on existing entries.
        for target in contradict_targets {
            let Some(index) = self.entries.iter().position(|item| item.id == target) else {
                continue;
            };
            if self.entries[index]
                .contradicts
                .iter()
                .any(|id| id == &new_id)
            {
                continue;
            }
            let mut updated = self.entries[index].clone();
            updated.contradicts.push(new_id.clone());
            self.update_index(
                index,
                updated,
                format!("auto-add contradicts back-reference to '{new_id}'"),
            )?;
        }
        Ok(())
    }

    /// Update an existing entry by id. Version is bumped automatically when
    /// either title or body changes.
    pub fn update(&mut self, entry: Entry) -> Result<(), KnowledgeError> {
        let entry = Self::normalize_new_entry(entry);
        Self::validate_entry(&entry)?;
        let index = self
            .entries
            .iter()
            .position(|existing| existing.id == entry.id)
            .ok_or_else(|| KnowledgeError::UnknownEntry {
                id: entry.id.clone(),
            })?;
        self.update_index(index, entry, "update entry".to_string())
    }

    fn update_index(
        &mut self,
        index: usize,
        mut entry: Entry,
        reason: String,
    ) -> Result<(), KnowledgeError> {
        let old = self.entries[index].clone();
        let content_changed = old.title_th != entry.title_th
            || old.title_en != entry.title_en
            || old.body_th != entry.body_th
            || old.body_en != entry.body_en;
        entry.version = if content_changed {
            old.version.saturating_add(1)
        } else {
            old.version
        };
        let ts = self.next_ts();
        let event = Event {
            ts,
            op: "update".to_string(),
            id: entry.id.clone(),
            actor: self.actor.clone(),
            reason,
            before_hash: entry_hash(&old),
            after_hash: entry_hash(&entry),
            source: entry.source.clone(),
            before_entry: Some(old),
            after_entry: Some(entry.clone()),
            snapshot: None,
        };
        self.record_event(event)?;
        self.entries[index] = entry;
        self.save_tsv()
    }

    /// Remove an entry by id, returning the removed entry.
    pub fn remove(&mut self, id: &str) -> Result<Entry, KnowledgeError> {
        let wanted = id.trim().to_lowercase();
        let index = self
            .entries
            .iter()
            .position(|entry| entry.id == wanted)
            .ok_or_else(|| KnowledgeError::UnknownEntry { id: wanted.clone() })?;
        let old = self.entries[index].clone();
        let ts = self.next_ts();
        let event = Event {
            ts,
            op: "remove".to_string(),
            id: old.id.clone(),
            actor: self.actor.clone(),
            reason: "remove entry".to_string(),
            before_hash: entry_hash(&old),
            after_hash: String::new(),
            source: old.source.clone(),
            before_entry: Some(old.clone()),
            after_entry: None,
            snapshot: None,
        };
        self.record_event(event)?;
        self.entries.remove(index);
        self.save_tsv()?;
        Ok(old)
    }

    /// Rebuild `events.jsonl` from the current TSV state as one `reconcile`
    /// event. The TSV is never derived from events.
    pub fn reconcile(&mut self) -> Result<Event, KnowledgeError> {
        let before = if let Some(paths) = &self.paths {
            if paths.events.exists() {
                let bytes =
                    fs::read(&paths.events).map_err(|error| io_error(&paths.events, error))?;
                crate::events::stable_hash(&String::from_utf8_lossy(&bytes))
            } else {
                String::new()
            }
        } else {
            crate::events::stable_hash(&events_to_jsonl(&self.events))
        };
        let ts = self.next_ts();
        let event = Event {
            ts,
            op: "reconcile".to_string(),
            id: "*".to_string(),
            actor: self.actor.clone(),
            reason: "rebuild events.jsonl from current entries.tsv state".to_string(),
            before_hash: before,
            after_hash: dataset_hash(&self.entries),
            source: "entries.tsv".to_string(),
            before_entry: None,
            after_entry: None,
            snapshot: Some(self.entries.clone()),
        };
        if let Some(paths) = &self.paths {
            fs::create_dir_all(&paths.dir).map_err(|error| io_error(&paths.dir, error))?;
            fs::write(&paths.events, event_to_json_line(&event))
                .map_err(|error| io_error(&paths.events, error))?;
        }
        self.events = vec![event.clone()];
        Ok(event)
    }

    /// Events for one entry id plus dataset-level events (`id == "*"`).
    pub fn history(&self, id: &str) -> Vec<Event> {
        let wanted = id.trim().to_lowercase();
        self.events
            .iter()
            .filter(|event| event.id == wanted || event.id == "*")
            .cloned()
            .collect()
    }

    /// Reconstruct entries as of `ts` from the event log.
    pub fn snapshot_at(&self, ts: &str) -> Vec<Entry> {
        if self.events.is_empty() {
            return self.entries.clone();
        }
        replay_events(&self.events, Some(ts), &self.entries)
    }

    /// Parse a JSON array/object of entries (does not mutate this base).
    pub fn parse_import_json(input: &str) -> Result<Vec<Entry>, KnowledgeError> {
        parse_entries_json(input)
    }

    /// Export the current entries as canonical JSON (trailing newline).
    pub fn export_json(&self) -> String {
        entries_to_json(&self.entries)
    }

    /// Export the current entries as 17-column TSV.
    pub fn export_tsv(&self) -> String {
        entries_to_tsv(&self.entries)
    }

    /// Import entries through normal add/update/remove operations so every
    /// change is recorded in the event log.
    pub fn import_entries(
        &mut self,
        entries: Vec<Entry>,
        mode: ImportMode,
        force: bool,
    ) -> Result<ImportSummary, KnowledgeError> {
        let mut summary = ImportSummary::default();
        if mode == ImportMode::Replace {
            let ids: Vec<String> = self.entries.iter().map(|entry| entry.id.clone()).collect();
            for id in ids {
                self.remove(&id)?;
                summary.removed += 1;
            }
            for entry in entries {
                self.add_with_options(entry, force)?;
                summary.added += 1;
            }
            return Ok(summary);
        }
        for mut entry in entries {
            entry = Self::normalize_new_entry(entry);
            if let Some(existing) = self.get(&entry.id).cloned() {
                if existing == entry {
                    summary.skipped += 1;
                } else {
                    self.update(entry)?;
                    summary.updated += 1;
                }
            } else {
                self.add_with_options(entry, force)?;
                summary.added += 1;
            }
        }
        Ok(summary)
    }

    fn load_embeddings_sidecar(&mut self) {
        let Some(paths) = &self.paths else {
            return;
        };
        let path = paths.embeddings.clone();
        if !path.exists() {
            return;
        }
        match read_embeddings_file(&path) {
            Ok(embeddings) => {
                for (id, vector) in embeddings {
                    if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                        entry.embedding = Some(vector);
                    }
                }
            }
            Err(error) => self
                .warnings
                .push(format!("embedding sidecar could not be read: {error}")),
        }
    }

    fn save_embeddings_sidecar(&self) -> Result<(), KnowledgeError> {
        let Some(paths) = &self.paths else {
            return Ok(());
        };
        let to_save: Vec<(&str, &[f32])> = self
            .entries
            .iter()
            .filter_map(|entry| {
                entry
                    .embedding
                    .as_deref()
                    .map(|vector| (entry.id.as_str(), vector))
            })
            .collect();
        let bytes = encode_embeddings_file(&to_save);
        fs::write(&paths.embeddings, bytes).map_err(|error| io_error(&paths.embeddings, error))
    }
}

fn encode_embeddings_file(embeddings: &[(&str, &[f32])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RWEMB1");
    out.extend_from_slice(&(embeddings.len() as u32).to_le_bytes());
    for (id, vector) in embeddings {
        let id_bytes = id.as_bytes();
        out.extend_from_slice(&(id_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(id_bytes);
        out.extend_from_slice(&(vector.len() as u32).to_le_bytes());
        for value in *vector {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

fn read_embeddings_file(path: &Path) -> Result<Vec<(String, Vec<f32>)>, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let mut cursor = 0usize;
    let take = |cursor: &mut usize, count: usize| -> Result<&[u8], String> {
        let end = cursor
            .checked_add(count)
            .ok_or_else(|| "offset overflow".to_string())?;
        if end > bytes.len() {
            return Err("truncated embeddings.bin".to_string());
        }
        let slice = &bytes[*cursor..end];
        *cursor = end;
        Ok(slice)
    };
    if take(&mut cursor, 6)? != b"RWEMB1" {
        return Err("bad magic in embeddings.bin".to_string());
    }
    let count = u32::from_le_bytes(
        take(&mut cursor, 4)?
            .try_into()
            .map_err(|_| "bad count".to_string())?,
    ) as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id_len = u32::from_le_bytes(
            take(&mut cursor, 4)?
                .try_into()
                .map_err(|_| "bad id length".to_string())?,
        ) as usize;
        let id = String::from_utf8(take(&mut cursor, id_len)?.to_vec())
            .map_err(|_| "bad utf-8 id".to_string())?;
        let dim = u32::from_le_bytes(
            take(&mut cursor, 4)?
                .try_into()
                .map_err(|_| "bad dimension".to_string())?,
        ) as usize;
        let raw = take(&mut cursor, dim * 4)?;
        let mut vector = Vec::with_capacity(dim);
        for chunk in raw.chunks_exact(4) {
            vector.push(f32::from_le_bytes(
                chunk.try_into().map_err(|_| "bad float".to_string())?,
            ));
        }
        out.push((id, vector));
    }
    Ok(out)
}
