use std::fmt;
use std::path::PathBuf;

/// Convenient result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, KnowledgeError>;

/// Errors returned by the knowledge crate.
#[derive(Debug)]
pub enum KnowledgeError {
    /// Filesystem failure with the path that caused it.
    Io { path: PathBuf, message: String },
    /// A note slug is empty, too long or contains unsafe characters.
    InvalidSlug(String),
    /// A category name could not be recognised.
    InvalidCategory(String),
    /// Frontmatter could not be parsed.
    InvalidFrontmatter {
        path: Option<PathBuf>,
        message: String,
    },
    /// A note failed validation before being written.
    InvalidNote(String),
    /// The requested note does not exist.
    NotFound(String),
    /// A note already exists and overwrite was disabled.
    AlreadyExists(String),
}

impl KnowledgeError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: &std::io::Error) -> Self {
        KnowledgeError::Io {
            path: path.into(),
            message: source.to_string(),
        }
    }

    pub(crate) fn frontmatter(message: impl Into<String>) -> Self {
        KnowledgeError::InvalidFrontmatter {
            path: None,
            message: message.into(),
        }
    }

    pub(crate) fn with_path(self, path: impl Into<PathBuf>) -> Self {
        match self {
            KnowledgeError::InvalidFrontmatter { message, .. } => {
                KnowledgeError::InvalidFrontmatter {
                    path: Some(path.into()),
                    message,
                }
            }
            other => other,
        }
    }
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KnowledgeError::Io { path, message } => {
                write!(f, "io error at {}: {message}", path.display())
            }
            KnowledgeError::InvalidSlug(slug) => write!(
                f,
                "invalid slug '{slug}': use letters, numbers, '-' or '_' (max 200 characters)"
            ),
            KnowledgeError::InvalidCategory(value) => write!(
                f,
                "invalid category '{value}': expected prompt, agent, skill or tool"
            ),
            KnowledgeError::InvalidFrontmatter {
                path: Some(path),
                message,
            } => write!(f, "invalid frontmatter in {}: {message}", path.display()),
            KnowledgeError::InvalidFrontmatter {
                path: None,
                message,
            } => {
                write!(f, "invalid frontmatter: {message}")
            }
            KnowledgeError::InvalidNote(message) => write!(f, "invalid note: {message}"),
            KnowledgeError::NotFound(id) => write!(f, "note not found: {id}"),
            KnowledgeError::AlreadyExists(id) => write!(f, "note already exists: {id}"),
        }
    }
}

impl std::error::Error for KnowledgeError {}
