//! Language identification by file path or extension.
//!
//! Detection is a pure, case-insensitive mapping from the path's extension to a
//! [`Language`]. No file is read.

use std::fmt;
use std::path::Path;

/// A language understood by the editor core.
///
/// [`Language::PlainText`] is the fallback for unknown or missing extensions and is
/// highlighted as a single plain-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// No highlighting: the whole document is one plain-text span.
    PlainText,
    /// Rust (`.rs`).
    Rust,
    /// JavaScript (`.js`, `.jsx`, `.mjs`, `.cjs`).
    JavaScript,
    /// TypeScript (`.ts`, `.tsx`, `.mts`, `.cts`).
    TypeScript,
    /// JSON (`.json`, `.jsonl`). JSON with comments (JSONC) is not supported.
    Json,
    /// TOML (`.toml`).
    Toml,
    /// Markdown (`.md`, `.markdown`, `.mdx`). A simplified Markdown subset is highlighted.
    Markdown,
}

impl Language {
    /// Every language, in display order.
    pub const ALL: [Language; 7] = [
        Language::PlainText,
        Language::Rust,
        Language::JavaScript,
        Language::TypeScript,
        Language::Json,
        Language::Toml,
        Language::Markdown,
    ];

    /// Maps a file extension (with or without a leading dot) to a language.
    ///
    /// The comparison is ASCII case-insensitive. Unknown extensions map to
    /// [`Language::PlainText`].
    ///
    /// ```
    /// use realwor_editor::Language;
    /// assert_eq!(Language::from_extension("RS"), Language::Rust);
    /// assert_eq!(Language::from_extension(".tsx"), Language::TypeScript);
    /// assert_eq!(Language::from_extension("wat"), Language::PlainText);
    /// ```
    pub fn from_extension(extension: &str) -> Language {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        let extension = extension.to_ascii_lowercase();
        match extension.as_str() {
            "rs" => Language::Rust,
            "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
            "ts" | "tsx" | "mts" | "cts" => Language::TypeScript,
            "json" | "jsonl" => Language::Json,
            "toml" => Language::Toml,
            "md" | "markdown" | "mdx" => Language::Markdown,
            _ => Language::PlainText,
        }
    }

    /// Detects a language from a path's extension.
    ///
    /// Paths without an extension map to [`Language::PlainText`]. Only the final path
    /// component is inspected, so directories never influence the result.
    ///
    /// ```
    /// use realwor_editor::Language;
    /// assert_eq!(Language::from_path("src/lib.rs"), Language::Rust);
    /// assert_eq!(Language::from_path("config.toml"), Language::Toml);
    /// assert_eq!(Language::from_path("Makefile"), Language::PlainText);
    /// ```
    pub fn from_path(path: impl AsRef<Path>) -> Language {
        let path = path.as_ref();
        match path.extension().and_then(|extension| extension.to_str()) {
            Some(extension) => Language::from_extension(extension),
            None => Language::PlainText,
        }
    }

    /// A human-readable name, suitable for a status bar or language picker.
    pub const fn name(self) -> &'static str {
        match self {
            Language::PlainText => "Plain Text",
            Language::Rust => "Rust",
            Language::JavaScript => "JavaScript",
            Language::TypeScript => "TypeScript",
            Language::Json => "JSON",
            Language::Toml => "TOML",
            Language::Markdown => "Markdown",
        }
    }

    /// The line-comment prefix for languages that have one.
    ///
    /// Used by [`crate::edit::toggle_line_comments`]. JSON, Markdown and plain text have
    /// no line-comment syntax and return `None` (block comments such as Markdown's
    /// `<!-- -->` or JSONC's `//` are intentionally not modelled).
    pub const fn line_comment(self) -> Option<&'static str> {
        match self {
            Language::Rust | Language::JavaScript | Language::TypeScript => Some("//"),
            Language::Toml => Some("#"),
            Language::PlainText | Language::Json | Language::Markdown => None,
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
