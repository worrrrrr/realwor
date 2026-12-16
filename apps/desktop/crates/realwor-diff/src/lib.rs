//! Diff parsing, apply/revert and review comments for Realwor Desktop.
//!
//! The crate works on unified diff text and in-memory file contents. It does
//! not touch the filesystem: a caller (for example the UI or a tool) reads and
//! writes files under its own workspace confinement. `FilePatch` validates
//! context before changing anything and can check optional SHA-256 base/result
//! hashes.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A line inside a unified-diff hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffLine {
    Context(String),
    Added(String),
    Removed(String),
}

/// A single `@@ ... @@` hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    pub lines: Vec<DiffLine>,
}

/// One file patch, including optional SHA-256 base/result hashes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePatch {
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub hunks: Vec<Hunk>,
    #[serde(default)]
    pub old_no_newline: bool,
    #[serde(default)]
    pub new_no_newline: bool,
    #[serde(default)]
    pub old_hash: Option<String>,
    #[serde(default)]
    pub new_hash: Option<String>,
}

impl FilePatch {
    /// Attach optional SHA-256 expectations for the old/new file contents.
    pub fn with_hashes(mut self, old_hash: impl Into<String>, new_hash: impl Into<String>) -> Self {
        self.old_hash = Some(old_hash.into());
        self.new_hash = Some(new_hash.into());
        self
    }

    /// Apply this patch to the old file content.
    pub fn apply(&self, old_content: &str) -> Result<String, DiffError> {
        self.apply_internal(old_content, false)
    }

    /// Reverse-apply this patch to the new file content.
    pub fn revert(&self, new_content: &str) -> Result<String, DiffError> {
        self.apply_internal(new_content, true)
    }

    fn apply_internal(&self, content: &str, reverse: bool) -> Result<String, DiffError> {
        let expected_input_hash = if reverse {
            &self.new_hash
        } else {
            &self.old_hash
        };
        if let Some(expected) = expected_input_hash {
            let actual = content_hash(content);
            if actual != *expected {
                return Err(DiffError::HashMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        if self.hunks.is_empty() {
            return Ok(content.to_string());
        }

        let newline = if content.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut lines: Vec<String> = content.lines().map(ToOwned::to_owned).collect();
        let mut offset: isize = 0;
        for (hunk_index, hunk) in self.hunks.iter().enumerate() {
            let (old_start, old_len, mut old_side, mut new_side) = if reverse {
                (hunk.new_start, hunk.new_len, Vec::new(), Vec::new())
            } else {
                (hunk.old_start, hunk.old_len, Vec::new(), Vec::new())
            };
            if reverse {
                for line in &hunk.lines {
                    match line {
                        DiffLine::Context(text) => {
                            old_side.push(text.clone());
                            new_side.push(text.clone());
                        }
                        DiffLine::Added(text) => old_side.push(text.clone()),
                        DiffLine::Removed(text) => new_side.push(text.clone()),
                    }
                }
            } else {
                for line in &hunk.lines {
                    match line {
                        DiffLine::Context(text) => {
                            old_side.push(text.clone());
                            new_side.push(text.clone());
                        }
                        DiffLine::Removed(text) => old_side.push(text.clone()),
                        DiffLine::Added(text) => new_side.push(text.clone()),
                    }
                }
            }
            if old_side.len() != old_len {
                return Err(DiffError::Hunk(format!(
                    "hunk {hunk_index} declares {old_len} old lines but has {}",
                    old_side.len()
                )));
            }
            let base_start = if old_side.is_empty() {
                old_start
            } else {
                old_start.saturating_sub(1)
            };
            let start_signed = base_start as isize + offset;
            if start_signed < 0 {
                return Err(DiffError::OutOfRange {
                    hunk: hunk_index,
                    start: base_start,
                });
            }
            let start = start_signed as usize;
            let end = start + old_side.len();
            if end > lines.len() {
                return Err(DiffError::OutOfRange {
                    hunk: hunk_index,
                    start: base_start,
                });
            }
            if lines[start..end] != old_side[..] {
                let mismatch = lines[start..end]
                    .iter()
                    .zip(old_side.iter())
                    .position(|(actual, expected)| actual != expected)
                    .unwrap_or(0);
                return Err(DiffError::ContextMismatch {
                    hunk: hunk_index,
                    line: start + mismatch + 1,
                });
            }
            let removed = old_side.len();
            let added = new_side.len();
            lines.splice(start..end, new_side);
            offset += added as isize - removed as isize;
        }

        let no_newline = if reverse {
            self.old_no_newline
        } else {
            self.new_no_newline
        };
        let mut output = lines.join(newline);
        if !lines.is_empty() && !no_newline {
            output.push_str(newline);
        }

        let expected_output_hash = if reverse {
            &self.old_hash
        } else {
            &self.new_hash
        };
        if let Some(expected) = expected_output_hash {
            let actual = content_hash(&output);
            if actual != *expected {
                return Err(DiffError::HashMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        Ok(output)
    }
}

/// Diff parsing/application failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    Parse(String),
    Hunk(String),
    OutOfRange { hunk: usize, start: usize },
    ContextMismatch { hunk: usize, line: usize },
    HashMismatch { expected: String, actual: String },
}

impl fmt::Display for DiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => write!(f, "diff parse error: {message}"),
            Self::Hunk(message) => write!(f, "hunk error: {message}"),
            Self::OutOfRange { hunk, start } => {
                write!(f, "hunk {hunk} starts at line {start} outside the file")
            }
            Self::ContextMismatch { hunk, line } => {
                write!(f, "hunk {hunk} context does not match at line {line}")
            }
            Self::HashMismatch { expected, actual } => {
                write!(
                    f,
                    "content hash mismatch: expected {expected}, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for DiffError {}

/// SHA-256 of the UTF-8 content as lowercase hex.
pub fn content_hash(content: &str) -> String {
    let digest = Sha256::digest(content.as_bytes());
    let mut output = String::with_capacity(digest.len() * 2);
    use std::fmt::Write as _;
    for byte in digest {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Parse a unified diff containing any number of file patches.
pub fn parse_patches(text: &str) -> Result<Vec<FilePatch>, DiffError> {
    let lines: Vec<&str> = text.lines().collect();
    let mut patches = Vec::new();
    let mut index = 0usize;
    let mut pending_old: Option<Option<String>> = None;
    while index < lines.len() {
        let line = lines[index];
        if let Some(rest) = line.strip_prefix("--- ") {
            pending_old = Some(parse_header_path(rest));
            index += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            let new_path = parse_header_path(rest);
            let old_path = pending_old.take().flatten();
            let mut patch = FilePatch {
                old_path,
                new_path,
                hunks: Vec::new(),
                old_no_newline: false,
                new_no_newline: false,
                old_hash: None,
                new_hash: None,
            };
            index += 1;
            while index < lines.len() && lines[index].starts_with("@@") {
                let (hunk, next) = parse_hunk(&lines, index, &mut patch)?;
                patch.hunks.push(hunk);
                index = next;
            }
            if !patch.hunks.is_empty() {
                patches.push(patch);
            }
            continue;
        }
        if line.starts_with("diff --git ") {
            pending_old = None;
        }
        index += 1;
    }
    Ok(patches)
}

/// Parse a unified diff expected to contain exactly one file patch.
pub fn parse_patch(text: &str) -> Result<FilePatch, DiffError> {
    let patches = parse_patches(text)?;
    match patches.len() {
        1 => Ok(patches.into_iter().next().expect("one patch")),
        0 => Err(DiffError::Parse("no file patch found".to_string())),
        count => Err(DiffError::Parse(format!(
            "expected one file patch, found {count}"
        ))),
    }
}

fn parse_hunk(
    lines: &[&str],
    start: usize,
    patch: &mut FilePatch,
) -> Result<(Hunk, usize), DiffError> {
    let (old_start, old_len, new_start, new_len) = parse_hunk_header(lines[start])?;
    let mut index = start + 1;
    let mut old_remaining = old_len;
    let mut new_remaining = new_len;
    let mut parsed = Vec::new();
    let mut last_old_side = false;
    let mut last_new_side = false;
    while old_remaining > 0 || new_remaining > 0 {
        let Some(line) = lines.get(index) else {
            return Err(DiffError::Parse(format!(
                "unexpected end of diff inside hunk at line {}",
                start + 1
            )));
        };
        if line.starts_with('\\') {
            if last_old_side {
                patch.old_no_newline = true;
            }
            if last_new_side {
                patch.new_no_newline = true;
            }
            index += 1;
            continue;
        }
        let (prefix, text) = match line.chars().next() {
            Some(prefix) => (Some(prefix), &line[prefix.len_utf8()..]),
            None => (None, ""),
        };
        match prefix {
            Some(' ') if old_remaining > 0 && new_remaining > 0 => {
                parsed.push(DiffLine::Context(text.to_string()));
                old_remaining -= 1;
                new_remaining -= 1;
                last_old_side = true;
                last_new_side = true;
            }
            None if old_remaining > 0 && new_remaining > 0 => {
                parsed.push(DiffLine::Context(String::new()));
                old_remaining -= 1;
                new_remaining -= 1;
                last_old_side = true;
                last_new_side = true;
            }
            Some('+') if new_remaining > 0 => {
                parsed.push(DiffLine::Added(text.to_string()));
                new_remaining -= 1;
                last_old_side = false;
                last_new_side = true;
            }
            Some('-') if old_remaining > 0 => {
                parsed.push(DiffLine::Removed(text.to_string()));
                old_remaining -= 1;
                last_old_side = true;
                last_new_side = false;
            }
            _ => {
                return Err(DiffError::Parse(format!(
                    "unexpected line {} inside hunk at line {}",
                    index + 1,
                    start + 1
                )));
            }
        }
        index += 1;
    }
    while let Some(line) = lines.get(index) {
        if line.starts_with('\\') {
            if last_old_side {
                patch.old_no_newline = true;
            }
            if last_new_side {
                patch.new_no_newline = true;
            }
            index += 1;
        } else {
            break;
        }
    }
    if parsed.is_empty() {
        return Err(DiffError::Hunk(format!(
            "hunk at line {} is empty",
            start + 1
        )));
    }
    Ok((
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
            lines: parsed,
        },
        index,
    ))
}

fn parse_hunk_header(line: &str) -> Result<(usize, usize, usize, usize), DiffError> {
    let rest = line
        .strip_prefix("@@")
        .ok_or_else(|| DiffError::Parse(format!("invalid hunk header: {line}")))?;
    let end = rest
        .find("@@")
        .ok_or_else(|| DiffError::Parse(format!("invalid hunk header: {line}")))?;
    let header = rest[..end].trim();
    let mut parts = header.split_ascii_whitespace();
    let old = parts
        .next()
        .and_then(|part| part.strip_prefix('-'))
        .ok_or_else(|| DiffError::Parse(format!("invalid old range in hunk header: {line}")))?;
    let new = parts
        .next()
        .and_then(|part| part.strip_prefix('+'))
        .ok_or_else(|| DiffError::Parse(format!("invalid new range in hunk header: {line}")))?;
    let (old_start, old_len) = parse_range(old)?;
    let (new_start, new_len) = parse_range(new)?;
    Ok((old_start, old_len, new_start, new_len))
}

fn parse_range(text: &str) -> Result<(usize, usize), DiffError> {
    let mut parts = text.splitn(2, ',');
    let start = parts
        .next()
        .ok_or_else(|| DiffError::Parse(format!("invalid range: {text}")))?
        .parse::<usize>()
        .map_err(|_| DiffError::Parse(format!("invalid range start: {text}")))?;
    let len = match parts.next() {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| DiffError::Parse(format!("invalid range length: {text}")))?,
        None => 1,
    };
    Ok((start, len))
}

fn parse_header_path(rest: &str) -> Option<String> {
    let token = rest.split('\t').next().unwrap_or(rest).trim();
    if token == "/dev/null" {
        return None;
    }
    let path = token
        .strip_prefix("a/")
        .or_else(|| token.strip_prefix("b/"))
        .unwrap_or(token);
    Some(path.to_string())
}

/// Which side of a diff a review comment is anchored to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffSide {
    Old,
    New,
}

/// A review comment anchored to a file and diff side/line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: u64,
    pub path: String,
    pub side: DiffSide,
    pub line: u32,
    pub text: String,
    #[serde(default)]
    pub resolved: bool,
}

/// In-memory review comment collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSet {
    pub comments: Vec<ReviewComment>,
    #[serde(default)]
    next_id: u64,
}

impl ReviewSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_comment(
        &mut self,
        path: impl Into<String>,
        side: DiffSide,
        line: u32,
        text: impl Into<String>,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.comments.push(ReviewComment {
            id,
            path: path.into(),
            side,
            line,
            text: text.into(),
            resolved: false,
        });
        id
    }

    pub fn comments_for(&self, path: &str) -> Vec<&ReviewComment> {
        self.comments
            .iter()
            .filter(|comment| comment.path == path)
            .collect()
    }

    pub fn unresolved(&self) -> Vec<&ReviewComment> {
        self.comments
            .iter()
            .filter(|comment| !comment.resolved)
            .collect()
    }

    pub fn resolve(&mut self, id: u64) -> bool {
        if let Some(comment) = self.comments.iter_mut().find(|comment| comment.id == id) {
            comment.resolved = true;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.comments.len();
        self.comments.retain(|comment| comment.id != id);
        self.comments.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "\
diff --git a/notes.txt b/notes.txt
--- a/notes.txt
+++ b/notes.txt
@@ -1,5 +1,6 @@
 one
 two
-three
+THREE
 four
 five
+inserted
@@ -10,2 +11,2 @@
 ten
-eleven
+ELEVEN
";

    #[test]
    fn applies_and_reverts_multiple_hunks() {
        let patch = parse_patch(PATCH).unwrap();
        assert_eq!(patch.old_path.as_deref(), Some("notes.txt"));
        assert_eq!(patch.new_path.as_deref(), Some("notes.txt"));
        let old = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve\n";
        let new =
            "one\ntwo\nTHREE\nfour\nfive\ninserted\nsix\nseven\neight\nnine\nten\nELEVEN\ntwelve\n";
        let applied = patch.apply(old).unwrap();
        assert_eq!(applied, new);
        let reverted = patch.revert(&applied).unwrap();
        assert_eq!(reverted, old);
    }

    #[test]
    fn rejects_invalid_base_and_context() {
        let patch = parse_patch(PATCH).unwrap();
        let wrong = "one\ntwo\nnot-three\nfour\nfive\n";
        assert!(matches!(
            patch.apply(wrong),
            Err(DiffError::ContextMismatch { .. })
        ));
        let mut hashed = patch.clone();
        hashed.old_hash = Some("deadbeef".to_string());
        assert!(matches!(
            hashed.apply("one\ntwo\nthree\nfour\nfive\n"),
            Err(DiffError::HashMismatch { .. })
        ));
    }

    #[test]
    fn checks_base_and_result_hashes() {
        let patch = parse_patch(PATCH).unwrap();
        let old = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve\n";
        let new =
            "one\ntwo\nTHREE\nfour\nfive\ninserted\nsix\nseven\neight\nnine\nten\nELEVEN\ntwelve\n";
        let hashed = patch.with_hashes(content_hash(old), content_hash(new));
        assert_eq!(hashed.apply(old).unwrap(), new);
        assert_eq!(hashed.revert(&new).unwrap(), old);
        assert!(hashed.apply(new).is_err());
    }

    #[test]
    fn creates_and_deletes_files() {
        let create = "\
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+hello
+world
";
        let patch = parse_patch(create).unwrap();
        assert_eq!(patch.old_path, None);
        assert_eq!(patch.new_path.as_deref(), Some("new.txt"));
        let new = patch.apply("").unwrap();
        assert_eq!(new, "hello\nworld\n");
        assert_eq!(patch.revert(&new).unwrap(), "");

        let delete = "\
--- a/old.txt
+++ /dev/null
@@ -1,2 +0,0 @@
-hello
-world
";
        let patch = parse_patch(delete).unwrap();
        assert_eq!(patch.apply("hello\nworld\n").unwrap(), "");
        assert_eq!(patch.revert("").unwrap(), "hello\nworld\n");
    }

    #[test]
    fn handles_missing_trailing_newlines() {
        let text = "\
--- a/f.txt
+++ b/f.txt
@@ -1 +1 @@
-old
\\ No newline at end of file
+new
\\ No newline at end of file
";
        let patch = parse_patch(text).unwrap();
        assert!(patch.old_no_newline);
        assert!(patch.new_no_newline);
        assert_eq!(patch.apply("old").unwrap(), "new");
        assert_eq!(patch.revert("new").unwrap(), "old");
        assert_eq!(patch.apply("old\n").unwrap(), "new");
    }

    #[test]
    fn preserves_crlf() {
        let patch = parse_patch(
            "\
--- a/f.txt
+++ b/f.txt
@@ -1,2 +1,2 @@
 one
-two
+TWO
",
        )
        .unwrap();
        assert_eq!(patch.apply("one\r\ntwo\r\n").unwrap(), "one\r\nTWO\r\n");
    }

    #[test]
    fn parses_multiple_files() {
        let text = "\
--- a/a.txt
+++ b/a.txt
@@ -1 +1 @@
-a
+A
--- a/b.txt
+++ b/b.txt
@@ -1 +1 @@
-b
+B
";
        let patches = parse_patches(text).unwrap();
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].apply("a\n").unwrap(), "A\n");
        assert_eq!(patches[1].apply("b\n").unwrap(), "B\n");
    }

    #[test]
    fn review_comments_are_anchored_and_resolvable() {
        let mut set = ReviewSet::new();
        let first = set.add_comment("src/lib.rs", DiffSide::New, 12, "check this");
        set.add_comment("src/lib.rs", DiffSide::Old, 4, "old note");
        set.add_comment("README.md", DiffSide::New, 1, "docs");
        assert_eq!(set.comments_for("src/lib.rs").len(), 2);
        assert_eq!(set.comments_for("README.md").len(), 1);
        assert_eq!(set.unresolved().len(), 3);
        assert!(set.resolve(first));
        assert_eq!(set.unresolved().len(), 2);
        assert!(set.remove(first));
        assert!(!set.resolve(999));
        let round_trip: ReviewSet =
            serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(round_trip.comments.len(), 2);
    }
}
