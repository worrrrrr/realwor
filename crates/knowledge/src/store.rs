use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{KnowledgeError, Result};
use crate::frontmatter;
use crate::markdown::validate_slug;
use crate::model::{Category, Note, NoteId, NoteSummary, Severity, Status, ValidationIssue};
use crate::util::today_utc;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Options for writing a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    /// Overwrite an existing note with the same id. Defaults to `true`.
    pub overwrite: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions { overwrite: true }
    }
}

/// Result of importing a directory of Markdown files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportReport {
    pub imported: Vec<NoteId>,
    pub skipped: Vec<(PathBuf, String)>,
}

impl ImportReport {
    pub fn imported_count(&self) -> usize {
        self.imported.len()
    }

    pub fn skipped_count(&self) -> usize {
        self.skipped.len()
    }
}

/// Aggregate statistics for a knowledge base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeStats {
    pub total_notes: usize,
    pub total_chars: usize,
    pub total_words: usize,
    pub per_category: BTreeMap<Category, usize>,
    pub statuses: BTreeMap<Status, usize>,
    pub tags: BTreeMap<String, usize>,
}

/// A local-first directory of Markdown notes organised by category.
#[derive(Debug, Clone)]
pub struct KnowledgeBase {
    root: PathBuf,
}

impl KnowledgeBase {
    /// Open (or create) a knowledge base at `root`, creating the four category
    /// directories if needed.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(|e| KnowledgeError::io(&root, &e))?;
        let kb = KnowledgeBase { root };
        for category in Category::all() {
            let dir = kb.category_dir(*category);
            fs::create_dir_all(&dir).map_err(|e| KnowledgeError::io(&dir, &e))?;
        }
        Ok(kb)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn category_dir(&self, category: Category) -> PathBuf {
        self.root.join(category.dir_name())
    }

    /// Compute and validate the path of a note without touching the disk.
    pub fn note_path(&self, category: Category, slug: &str) -> Result<PathBuf> {
        validate_slug(slug)?;
        Ok(self.category_dir(category).join(format!("{slug}.md")))
    }

    pub fn exists(&self, category: Category, slug: &str) -> Result<bool> {
        Ok(self.note_path(category, slug)?.is_file())
    }

    /// Write a note as Markdown, replacing any existing note with the same id.
    pub fn put(&self, note: &Note) -> Result<PathBuf> {
        self.put_with_options(note, WriteOptions::default())
    }

    /// Write a note with explicit options. Notes with error-level validation
    /// issues are rejected.
    pub fn put_with_options(&self, note: &Note, options: WriteOptions) -> Result<PathBuf> {
        if let Some(error) = note.first_error() {
            return Err(KnowledgeError::InvalidNote(error.to_string()));
        }
        let path = self.note_path(note.category, &note.slug)?;
        if !options.overwrite && path.exists() {
            return Err(KnowledgeError::AlreadyExists(note.id().to_string()));
        }
        let dir = self.category_dir(note.category);
        fs::create_dir_all(&dir).map_err(|e| KnowledgeError::io(&dir, &e))?;
        let rendered = note.render();
        atomic_write(&path, rendered.as_bytes())?;
        Ok(path)
    }

    /// Create a new note, failing if a note with the same id already exists.
    pub fn create(&self, note: &Note) -> Result<PathBuf> {
        self.put_with_options(note, WriteOptions { overwrite: false })
    }

    /// Load a note by category and slug.
    pub fn get(&self, category: Category, slug: &str) -> Result<Note> {
        let path = self.note_path(category, slug)?;
        if !path.is_file() {
            return Err(KnowledgeError::NotFound(format!(
                "{}/{}",
                category.dir_name(),
                slug
            )));
        }
        self.read_note_at(category, slug, &path)
    }

    /// Load a note by its [`NoteId`].
    pub fn get_by_id(&self, id: &NoteId) -> Result<Note> {
        self.get(id.category, &id.slug)
    }

    /// Load a note by an id string such as `prompts/my-prompt`.
    pub fn get_str(&self, id: &str) -> Result<Note> {
        let id: NoteId = id.parse()?;
        self.get_by_id(&id)
    }

    /// Read and parse a note from an explicit path (useful for files outside the
    /// knowledge base). The category is validated but does not need to match the
    /// directory.
    pub fn read_file(
        &self,
        category: Category,
        slug: &str,
        path: impl AsRef<Path>,
    ) -> Result<Note> {
        validate_slug(slug)?;
        let path = path.as_ref();
        self.read_note_at(category, slug, path)
    }

    fn read_note_at(&self, category: Category, slug: &str, path: &Path) -> Result<Note> {
        let raw = fs::read_to_string(path).map_err(|e| KnowledgeError::io(path, &e))?;
        let mut note = Note::parse(category, slug, &raw).map_err(|e| e.with_path(path))?;
        note.path = Some(path.to_path_buf());
        Ok(note)
    }

    /// Delete a note. Returns `NotFound` when it does not exist.
    pub fn delete(&self, category: Category, slug: &str) -> Result<()> {
        let path = self.note_path(category, slug)?;
        if !path.is_file() {
            return Err(KnowledgeError::NotFound(format!(
                "{}/{}",
                category.dir_name(),
                slug
            )));
        }
        fs::remove_file(&path).map_err(|e| KnowledgeError::io(&path, &e))
    }

    /// Load a note, apply a mutation closure, and write it back with an updated
    /// `updated` date.
    pub fn update<F>(&self, category: Category, slug: &str, mutate: F) -> Result<Note>
    where
        F: FnOnce(&mut Note),
    {
        let mut note = self.get(category, slug)?;
        mutate(&mut note);
        note.frontmatter.updated = Some(today_utc());
        let path = self.put(&note)?;
        note.path = Some(path);
        Ok(note)
    }

    /// List summaries of all notes in one category, sorted by title.
    pub fn list(&self, category: Category) -> Result<Vec<NoteSummary>> {
        let mut summaries = Vec::new();
        for note in self.load_category(category)? {
            summaries.push(NoteSummary::from(&note));
        }
        sort_summaries(&mut summaries);
        Ok(summaries)
    }

    /// List summaries across every category.
    pub fn list_all(&self) -> Result<Vec<NoteSummary>> {
        let mut summaries = Vec::new();
        for note in self.load_all()? {
            summaries.push(NoteSummary::from(&note));
        }
        sort_summaries(&mut summaries);
        Ok(summaries)
    }

    /// Load every note in a category, including full bodies.
    pub fn load_category(&self, category: Category) -> Result<Vec<Note>> {
        let dir = self.category_dir(category);
        let mut notes = Vec::new();
        if !dir.exists() {
            return Ok(notes);
        }
        let entries = fs::read_dir(&dir).map_err(|e| KnowledgeError::io(&dir, &e))?;
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| KnowledgeError::io(&dir, &e))?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".md") || !path.is_file() {
                continue;
            }
            files.push(path);
        }
        files.sort();
        for path in files {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            validate_slug(stem)?;
            notes.push(self.read_note_at(category, stem, &path)?);
        }
        Ok(notes)
    }

    /// Load every note across all categories, ordered by category then filename.
    pub fn load_all(&self) -> Result<Vec<Note>> {
        let mut notes = Vec::new();
        for category in Category::all() {
            notes.extend(self.load_category(*category)?);
        }
        Ok(notes)
    }

    /// Return all notes that contain a link pointing to the given target note.
    pub fn backlinks(&self, id: &NoteId) -> Result<Vec<NoteSummary>> {
        let target = self.get_by_id(id).ok();
        let target_title = target
            .as_ref()
            .map(|note| note.frontmatter.title.to_lowercase());
        let target_path = id.to_string().to_lowercase();
        let target_slug = id.slug.to_lowercase();
        let notes = self.load_all()?;
        let mut out = Vec::new();
        for note in &notes {
            if note.id() == *id {
                continue;
            }
            let mut linked = false;
            for link in note.links() {
                let raw = link.target.trim();
                let without_anchor = raw.split('#').next().unwrap_or(raw);
                let cleaned = without_anchor
                    .trim_start_matches("./")
                    .trim_end_matches(".md")
                    .replace('\\', "/")
                    .to_lowercase();
                let file_stem = cleaned.rsplit('/').next().unwrap_or(&cleaned);
                if cleaned == target_path
                    || file_stem == target_slug
                    || cleaned == target_slug
                    || target_title
                        .as_ref()
                        .map(|title| cleaned == *title || file_stem == title)
                        .unwrap_or(false)
                {
                    linked = true;
                    break;
                }
            }
            if linked {
                out.push(NoteSummary::from(note));
            }
        }
        sort_summaries(&mut out);
        Ok(out)
    }

    /// Find notes containing an unresolved wiki link target.
    pub fn unresolved_links(&self) -> Result<Vec<(NoteId, String)>> {
        let notes = self.load_all()?;
        let mut known = BTreeSet::new();
        for note in &notes {
            known.insert(note.id().to_string().to_lowercase());
            known.insert(note.slug.to_lowercase());
            known.insert(note.frontmatter.title.to_lowercase());
        }
        let mut unresolved = Vec::new();
        for note in &notes {
            for link in note.links() {
                let raw = link.target.trim();
                let cleaned = raw
                    .split('#')
                    .next()
                    .unwrap_or(raw)
                    .trim_start_matches("./")
                    .trim_end_matches(".md")
                    .trim_end_matches('/')
                    .replace('\\', "/")
                    .to_lowercase();
                let stem = cleaned.rsplit('/').next().unwrap_or(&cleaned).to_string();
                if !known.contains(&cleaned) && !known.contains(&stem) {
                    unresolved.push((note.id(), link.target));
                }
            }
        }
        Ok(unresolved)
    }

    /// Validate every Markdown file in the knowledge base, collecting both
    /// frontmatter parse errors and note validation issues.
    pub fn validate_all(&self) -> Result<Vec<ValidationIssue>> {
        let mut issues = Vec::new();
        for category in Category::all() {
            let dir = self.category_dir(*category);
            if !dir.exists() {
                continue;
            }
            let entries = fs::read_dir(&dir).map_err(|e| KnowledgeError::io(&dir, &e))?;
            let mut files: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_file()
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(|name| !name.starts_with('.') && name.ends_with(".md"))
                            .unwrap_or(false)
                })
                .collect();
            files.sort();
            for path in files {
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                match self.read_note_at(*category, stem, &path) {
                    Ok(note) => {
                        for mut issue in note.validate() {
                            issue.path = Some(path.clone());
                            issues.push(issue);
                        }
                    }
                    Err(error) => issues.push(ValidationIssue {
                        path: Some(path.clone()),
                        field: "frontmatter".to_string(),
                        message: error.to_string(),
                        severity: Severity::Error,
                    }),
                }
            }
        }
        Ok(issues)
    }

    /// Compute aggregate statistics for the knowledge base.
    pub fn stats(&self) -> Result<KnowledgeStats> {
        let notes = self.load_all()?;
        let mut per_category: BTreeMap<Category, usize> =
            Category::all().iter().map(|c| (*c, 0)).collect();
        let mut statuses: BTreeMap<Status, usize> = BTreeMap::new();
        let mut tags: BTreeMap<String, usize> = BTreeMap::new();
        let mut total_chars = 0usize;
        let mut total_words = 0usize;
        for note in &notes {
            *per_category.entry(note.category).or_insert(0) += 1;
            *statuses.entry(note.frontmatter.status).or_insert(0) += 1;
            for tag in note.tags() {
                *tags.entry(tag).or_insert(0) += 1;
            }
            let stats = note.stats();
            total_chars += stats.chars;
            total_words += stats.words;
        }
        Ok(KnowledgeStats {
            total_notes: notes.len(),
            total_chars,
            total_words,
            per_category,
            statuses,
            tags,
        })
    }

    /// Recursively import `.md` files from `source`.
    ///
    /// The target category is chosen from, in order: the explicit `category`
    /// argument, a path component matching a category folder name, or the
    /// `category:` frontmatter field. Name collisions get a `-2`, `-3` suffix.
    pub fn import_dir(
        &self,
        source: impl AsRef<Path>,
        category: Option<Category>,
    ) -> Result<ImportReport> {
        let source = source.as_ref();
        if !source.is_dir() {
            return Err(KnowledgeError::NotFound(format!(
                "import directory {}",
                source.display()
            )));
        }
        let mut files = Vec::new();
        collect_markdown_files(source, &mut files)?;
        files.sort();
        let mut report = ImportReport::default();
        for file in files {
            let raw = match fs::read_to_string(&file) {
                Ok(raw) => raw,
                Err(error) => {
                    report.skipped.push((file, format!("unreadable: {error}")));
                    continue;
                }
            };
            let inferred = category.or_else(|| category_from_path(&file)).or_else(|| {
                frontmatter::peek_scalar(&raw, "category").and_then(|value| Category::parse(&value))
            });
            let Some(target_category) = inferred else {
                report.skipped.push((
                    file,
                    "unknown category: pass a category or place the file under prompts/, agents/, skills/ or tools/".to_string(),
                ));
                continue;
            };
            let stem = file
                .file_stem()
                .and_then(|s| s.to_str())
                .map(crate::markdown::slugify)
                .unwrap_or_else(|| "untitled".to_string());
            let mut slug = stem.clone();
            let mut suffix = 2usize;
            while self.note_path(target_category, &slug)?.exists() {
                slug = format!("{stem}-{suffix}");
                suffix += 1;
            }
            let mut note = match Note::parse(target_category, slug.clone(), &raw) {
                Ok(note) => note,
                Err(error) => {
                    report.skipped.push((file, error.to_string()));
                    continue;
                }
            };
            note.path = None;
            match self.put(&note) {
                Ok(path) => {
                    let mut saved = note;
                    saved.path = Some(path);
                    report.imported.push(saved.id());
                }
                Err(error) => report.skipped.push((file, error.to_string())),
            }
        }
        Ok(report)
    }
}

fn sort_summaries(summaries: &mut [NoteSummary]) {
    summaries.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn collect_markdown_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| KnowledgeError::io(dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| KnowledgeError::io(dir, &e))?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_markdown_files(&path, out)?;
        } else if path.is_file() && name.to_ascii_lowercase().ends_with(".md") {
            out.push(path);
        }
    }
    Ok(())
}

fn category_from_path(path: &Path) -> Option<Category> {
    for component in path.components() {
        if let Some(name) = component.as_os_str().to_str() {
            if let Some(category) = Category::parse(name) {
                return Some(category);
            }
        }
    }
    None
}

/// Write bytes atomically via a temporary file in the same directory.
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| KnowledgeError::io(parent, &e))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("note.md");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(
        ".{file_name}.tmp-{}-{stamp}-{counter}",
        std::process::id()
    ));
    fs::write(&temp_path, bytes).map_err(|e| KnowledgeError::io(&temp_path, &e))?;
    match fs::rename(&temp_path, path) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            // Windows can refuse to replace an existing destination; retry once.
            if path.exists() {
                let _ = fs::remove_file(&temp_path);
                fs::write(path, bytes).map_err(|e| KnowledgeError::io(path, &e))?;
                Ok(())
            } else {
                let _ = fs::remove_file(&temp_path);
                Err(KnowledgeError::io(path, &first_error))
            }
        }
    }
}

/// Convenience helper: render a raw markdown document for a category/slug.
pub fn render_note(category: Category, slug: &str, raw: &str) -> Result<String> {
    validate_slug(slug)?;
    let note = Note::parse(category, slug, raw)?;
    Ok(note.render())
}
