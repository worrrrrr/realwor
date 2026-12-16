//! Safe, explicit Git operations for the Realwor desktop agent.
//!
//! Reads (`status`, `diff`, `log`, branch listing) and a small closed set of
//! writes (`stage`, `unstage`, `commit`, branch creation/checkout) are exposed
//! through typed methods. No arbitrary git command or shell string is accepted.
//! The implementation invokes the `git` CLI, so it is not usable without git
//! installed; callers should surface [`GitError::MissingGit`] clearly.

use std::fmt;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// Git failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    MissingGit,
    InvalidRepository(String),
    InvalidArgument(String),
    Io(String),
    CommandFailed {
        args: Vec<String>,
        code: Option<i32>,
        stderr: String,
    },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingGit => write!(f, "git executable was not found on PATH"),
            Self::InvalidRepository(message) => write!(f, "not a git repository: {message}"),
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::Io(message) => write!(f, "git I/O error: {message}"),
            Self::CommandFailed { args, code, stderr } => write!(
                f,
                "git {} failed (exit {}): {}",
                args.join(" "),
                code.map(|code| code.to_string())
                    .unwrap_or_else(|| "none".to_string()),
                stderr.trim()
            ),
        }
    }
}

impl std::error::Error for GitError {}

/// One porcelain status entry (`XY path`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub index: char,
    pub worktree: char,
    pub path: String,
}

/// Parsed `git status --porcelain=v1 --branch` result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatus {
    /// Branch name, or `None` when detached/unborn in an unexpected format.
    pub branch: Option<String>,
    pub entries: Vec<StatusEntry>,
}

impl GitStatus {
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Commit identity returned by [`GitRepo::commit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommit {
    pub hash: String,
    pub message: String,
}

/// One log summary row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}

/// A repository root bound to the `git` CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRepo {
    root: PathBuf,
    program: String,
}

impl GitRepo {
    /// Open the git repository containing `path`. The repository root is
    /// resolved with `git rev-parse --show-toplevel`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, GitError> {
        let path = path.as_ref();
        if !path.is_dir() {
            return Err(GitError::InvalidRepository(format!(
                "{} is not a directory",
                path.display()
            )));
        }
        let canonical = std::fs::canonicalize(path)
            .map_err(|error| GitError::Io(format!("canonicalizing {}: {error}", path.display())))?;
        let output = run_git_command(&canonical, &["rev-parse", "--show-toplevel"], None, None)
            .map_err(|error| match error {
                GitError::MissingGit => GitError::MissingGit,
                GitError::Io(message) => GitError::Io(message),
                other => GitError::InvalidRepository(other.to_string()),
            })?;
        let root = PathBuf::from(strip_git_crlf(&output).to_string());
        if root.as_os_str().is_empty() {
            return Err(GitError::InvalidRepository(
                "empty repository root".to_string(),
            ));
        }
        Ok(Self {
            root,
            program: "git".to_string(),
        })
    }

    /// Use a specific git executable name/path instead of `git` (useful for
    /// tests and for installs where git is not on PATH).
    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        self.program = program.into();
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn status(&self) -> Result<GitStatus, GitError> {
        let output = self.run(&["status", "--porcelain=v1", "--branch"])?;
        let mut status = GitStatus::default();
        for line in output.lines() {
            if let Some(branch) = line.strip_prefix("## ") {
                let head = branch.split("...").next().unwrap_or(branch).trim();
                if head != "HEAD (no branch)" && !head.is_empty() {
                    status.branch = Some(head.to_string());
                }
                continue;
            }
            if line.len() < 3 {
                continue;
            }
            let index = line.chars().next().unwrap_or(' ');
            let worktree = line.chars().nth(1).unwrap_or(' ');
            let path = line[3..].to_string();
            let path = path
                .split_once(" -> ")
                .map(|(_, new)| new.to_string())
                .unwrap_or(path);
            status.entries.push(StatusEntry {
                index,
                worktree,
                path,
            });
        }
        Ok(status)
    }

    pub fn diff(&self, staged: bool) -> Result<String, GitError> {
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--color=never"];
        if staged {
            args.push("--staged");
        }
        self.run(&args)
    }

    pub fn diff_for_path(&self, path: &str, staged: bool) -> Result<String, GitError> {
        validate_repo_path(path)?;
        let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--color=never"];
        if staged {
            args.push("--staged");
        }
        args.push("--");
        args.push(path);
        self.run(&args)
    }

    pub fn stage(&self, paths: &[&str]) -> Result<(), GitError> {
        validate_paths(paths)?;
        let mut args = vec!["add", "--"];
        args.extend_from_slice(paths);
        self.run(&args).map(|_| ())
    }

    pub fn unstage(&self, paths: &[&str]) -> Result<(), GitError> {
        validate_paths(paths)?;
        let mut args = vec!["reset", "-q", "--"];
        args.extend_from_slice(paths);
        self.run(&args).map(|_| ())
    }

    pub fn commit(&self, message: &str) -> Result<GitCommit, GitError> {
        if message.trim().is_empty() {
            return Err(GitError::InvalidArgument(
                "commit message must not be empty".to_string(),
            ));
        }
        let commit_output = self.run_with_stdin(&["commit", "-F", "-"], message)?;
        let _ = commit_output;
        let hash = self.run(&["rev-parse", "HEAD"])?.trim().to_string();
        Ok(GitCommit {
            hash,
            message: message.to_string(),
        })
    }

    pub fn current_branch(&self) -> Result<String, GitError> {
        let branch = self.run(&["symbolic-ref", "--short", "HEAD"])?;
        let branch = strip_git_crlf(&branch).to_string();
        if branch.is_empty() {
            return Err(GitError::InvalidRepository(
                "repository has no current branch".to_string(),
            ));
        }
        Ok(branch)
    }

    pub fn branches(&self) -> Result<Vec<String>, GitError> {
        let output = self.run(&["branch", "--format=%(refname:short)"])?;
        Ok(output
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect())
    }

    pub fn create_branch(&self, name: &str, checkout: bool) -> Result<(), GitError> {
        validate_branch_name(name)?;
        self.run(&["branch", "--", name])?;
        if checkout {
            self.checkout(name)?;
        }
        Ok(())
    }

    pub fn checkout(&self, name: &str) -> Result<(), GitError> {
        validate_branch_name(name)?;
        self.run(&["checkout", name]).map(|_| ())
    }

    pub fn log(&self, limit: usize) -> Result<Vec<CommitSummary>, GitError> {
        let limit = limit.max(1).to_string();
        let output = self.run(&["log", "-n", &limit, "--format=%H%x00%s%x00%an%x00%aI"])?;
        let mut commits = Vec::new();
        for line in output.lines() {
            let mut parts = line.split('\0');
            let hash = parts.next().unwrap_or("").to_string();
            let subject = parts.next().unwrap_or("").to_string();
            let author = parts.next().unwrap_or("").to_string();
            let date = parts.next().unwrap_or("").to_string();
            if !hash.is_empty() {
                commits.push(CommitSummary {
                    hash,
                    subject,
                    author,
                    date,
                });
            }
        }
        Ok(commits)
    }

    fn run(&self, args: &[&str]) -> Result<String, GitError> {
        let output = run_git_command(&self.root, args, Some(&self.program), None)?;
        Ok(output)
    }

    fn run_with_stdin(&self, args: &[&str], stdin: &str) -> Result<String, GitError> {
        run_git_command(&self.root, args, Some(&self.program), Some(stdin))
    }
}

fn run_git_command(
    root: &Path,
    args: &[&str],
    program: Option<&str>,
    stdin: Option<&str>,
) -> Result<String, GitError> {
    let program = program.unwrap_or("git");
    let mut command = Command::new(program);
    command.arg("-C").arg(root);
    for arg in args {
        command.arg(arg);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
    command.env("GIT_PAGER", "cat");
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            GitError::MissingGit
        } else {
            GitError::Io(format!("spawning {program}: {error}"))
        }
    })?;
    if let Some(input) = stdin {
        if let Some(mut child_stdin) = child.stdin.take() {
            child_stdin
                .write_all(input.as_bytes())
                .map_err(|error| GitError::Io(format!("writing git stdin: {error}")))?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| GitError::Io(format!("waiting for {program}: {error}")))?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn strip_git_crlf(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

fn validate_paths(paths: &[&str]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Err(GitError::InvalidArgument(
            "at least one path is required".to_string(),
        ));
    }
    for path in paths {
        validate_repo_path(path)?;
    }
    Ok(())
}

fn validate_repo_path(path: &str) -> Result<(), GitError> {
    if path.is_empty() || path.contains('\0') {
        return Err(GitError::InvalidArgument(
            "path must be a non-empty string without NUL".to_string(),
        ));
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Err(GitError::InvalidArgument(format!(
            "path must be repository-relative: {path}"
        )));
    }
    for component in candidate.components() {
        if matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(GitError::InvalidArgument(format!(
                "path must stay inside the repository: {path}"
            )));
        }
    }
    Ok(())
}

fn validate_branch_name(name: &str) -> Result<(), GitError> {
    if name.is_empty()
        || name.starts_with('-')
        || name.contains("..")
        || name.contains('\0')
        || name.contains('\n')
        || name.contains('\r')
    {
        return Err(GitError::InvalidArgument(format!(
            "invalid branch name: {name}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn git_available() -> bool {
        Command::new("git")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn test_repo(label: &str) -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("realwor-git-tests")
            .join(format!("{label}-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        let init = Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(&path)
            .status()
            .unwrap();
        assert!(init.success());
        for (key, value) in [
            ("user.email", "test@example.invalid"),
            ("user.name", "Realwor Test"),
        ] {
            let status = Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(["config", key, value])
                .status()
                .unwrap();
            assert!(status.success());
        }
        path
    }

    #[test]
    fn stage_commit_status_diff_and_log() {
        if !git_available() {
            return;
        }
        let path = test_repo("commit");
        fs::write(path.join("a.txt"), "hello\n").unwrap();
        let repo = GitRepo::open(&path).unwrap();
        let status = repo.status().unwrap();
        assert!(status.entries.iter().any(|entry| entry.path == "a.txt"));
        repo.stage(&["a.txt"]).unwrap();
        let staged = repo.status().unwrap();
        assert!(staged
            .entries
            .iter()
            .any(|entry| entry.index == 'A' && entry.worktree == ' '));
        let commit = repo.commit("initial commit").unwrap();
        assert_eq!(commit.message, "initial commit");
        assert_eq!(commit.hash.len(), 40);
        assert!(repo.status().unwrap().is_clean());
        assert_eq!(repo.log(5).unwrap()[0].subject, "initial commit");
        fs::write(path.join("a.txt"), "hello\nworld\n").unwrap();
        let diff = repo.diff_for_path("a.txt", false).unwrap();
        assert!(diff.contains("+world"));
        repo.stage(&["a.txt"]).unwrap();
        let staged_diff = repo.diff_for_path("a.txt", true).unwrap();
        assert!(staged_diff.contains("+world"));
        repo.unstage(&["a.txt"]).unwrap();
        assert!(repo
            .diff_for_path("a.txt", false)
            .unwrap()
            .contains("+world"));
    }

    #[test]
    fn branches_can_be_created_and_checked_out() {
        if !git_available() {
            return;
        }
        let path = test_repo("branch");
        fs::write(path.join("a.txt"), "one\n").unwrap();
        let repo = GitRepo::open(&path).unwrap();
        repo.stage(&["a.txt"]).unwrap();
        repo.commit("first").unwrap();
        let main = repo.current_branch().unwrap();
        repo.create_branch("feature", true).unwrap();
        assert_eq!(repo.current_branch().unwrap(), "feature");
        let branches = repo.branches().unwrap();
        assert!(branches.contains(&"feature".to_string()));
        assert!(branches.contains(&main));
        repo.checkout(&main).unwrap();
        assert_eq!(repo.current_branch().unwrap(), main);
    }

    #[test]
    fn rejects_dangerous_arguments_and_non_repositories() {
        if !git_available() {
            return;
        }
        let path = test_repo("reject");
        let repo = GitRepo::open(&path).unwrap();
        assert!(matches!(repo.stage(&[]), Err(GitError::InvalidArgument(_))));
        assert!(matches!(
            repo.stage(&["../outside"]),
            Err(GitError::InvalidArgument(_))
        ));
        assert!(matches!(
            repo.stage(&["-f"]),
            Err(GitError::InvalidArgument(_)) | Err(GitError::CommandFailed { .. })
        ));
        assert!(matches!(
            repo.create_branch("--delete", true),
            Err(GitError::InvalidArgument(_))
        ));
        assert!(matches!(
            repo.commit("   "),
            Err(GitError::InvalidArgument(_))
        ));
        assert!(matches!(
            GitRepo::open(path.join("missing")),
            Err(GitError::InvalidRepository(_))
        ));
    }
}
