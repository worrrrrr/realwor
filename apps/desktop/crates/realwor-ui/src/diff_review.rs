//! Diff review model: fetch a git diff, parse it into file patches, classify
//! each patch against the workspace, apply or revert it with SHA-256
//! base/result validation, and host review comments.
//!
//! # Workflow
//!
//! * [`DiffState::refresh`] runs `git diff` (`git diff --staged` for the
//!   staged scope) through `realwor-git`, parses the unified diff with
//!   `realwor-diff::parse_patches` and classifies every file patch against the
//!   current workspace.
//! * A patch whose base still matches the workspace is [`PatchStatus::NotApplied`]
//!   and can be **applied**; a patch whose result already matches the
//!   workspace is [`PatchStatus::Applied`] and can be **reverted**. Patches
//!   that match neither side are [`PatchStatus::Conflict`] with a message.
//! * Base/result SHA-256 hashes are always attached to the patch before any
//!   write (`realwor-diff::content_hash`). When the diff text carries no
//!   hashes, they are computed from the reconstructed base and result.
//! * Writes go through `realwor-tools`' `WriteFileTool` (workspace-confined,
//!   sibling temp file + rename). File deletions and path containment for
//!   reads use a confined helper in this module because the tools crate has no
//!   delete tool.
//! * Timestamps: a file reverted from the fetched diff is kept in
//!   [`DiffState::retained`] so the user can apply it again even when the
//!   refreshed `git diff` no longer lists it (the normal working-tree case).
//!
//! Review comments are kept in `realwor-diff`'s [`ReviewSet`] for the lifetime
//! of the UI state (session only; they are not written to the store).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use realwor_agent_core::{Tool, ToolContext};
pub use realwor_diff::DiffSide;
use realwor_diff::{content_hash, parse_patches, DiffLine, FilePatch, ReviewComment, ReviewSet};
use realwor_git::GitRepo;
use realwor_tools::WriteFileTool;

use crate::workspace::{parent_chain_inside, safe_relative_path};

/// Largest file the diff review flow will read or rewrite.
pub const DIFF_MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Diffs with at most this many files start with all hunks expanded; larger
/// diffs start collapsed (per-file toggle) so drawing stays responsive.
pub const AUTO_EXPAND_FILES: usize = 8;

/// Which git diff the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffScope {
    /// `git diff`: index → working tree (unstaged changes).
    #[default]
    WorkingTree,
    /// `git diff --staged`: HEAD → index (staged changes).
    Staged,
}

impl DiffScope {
    /// Short label shown in badges.
    pub fn label(self) -> &'static str {
        match self {
            Self::WorkingTree => "working tree",
            Self::Staged => "staged",
        }
    }

    /// Whether `git diff --staged` should be used.
    pub fn staged(self) -> bool {
        matches!(self, Self::Staged)
    }
}

/// Kind of file change described by a patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchKind {
    /// `/dev/null` → `b/path` (a new file).
    Add,
    /// `a/path` → `b/path`.
    Modify,
    /// `a/path` → `/dev/null` (delete the file).
    Delete,
}

impl PatchKind {
    /// Short label shown in badges.
    pub fn label(self) -> &'static str {
        match self {
            Self::Add => "new file",
            Self::Modify => "modified",
            Self::Delete => "deleted",
        }
    }
}

/// Classification of a patch relative to the current workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchStatus {
    /// The workspace still contains the diff base; applying writes the result.
    NotApplied,
    /// The workspace already contains the diff result; reverting restores the base.
    Applied,
    /// Neither side matches (context/hash mismatch, missing file, rename, ...).
    Conflict(String),
}

/// One parsed file patch plus its review metadata.
#[derive(Clone, Debug)]
pub struct ReviewedFile {
    /// Workspace-relative target path.
    pub path: String,
    /// Add / modify / delete.
    pub kind: PatchKind,
    /// The patch, with base/result SHA-256 hashes attached after review.
    pub patch: FilePatch,
    /// How the patch relates to the current workspace.
    pub status: PatchStatus,
    /// Number of added lines.
    pub additions: usize,
    /// Number of removed lines.
    pub deletions: usize,
    /// The patch was reverted in this session and is no longer in the fetched
    /// diff; it is kept so it can be applied again.
    pub retained: bool,
}

/// Review-comment anchor: file + diff side + line (`line == 0` means the file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentTarget {
    /// Workspace-relative file path.
    pub path: String,
    /// Which side of the diff the comment is anchored to.
    pub side: DiffSide,
    /// 1-based line number, or 0 for a file-level comment.
    pub line: u32,
}

/// Human-readable label for a comment side.
pub fn side_label(side: DiffSide) -> &'static str {
    match side {
        DiffSide::Old => "old",
        DiffSide::New => "new",
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Diff panel state: fetched diff, parsed review files, retained (reverted)
/// patches, review comments and in-progress comment form fields.
#[derive(Clone, Debug, Default)]
pub struct DiffState {
    /// Optional workspace-relative path filter typed by the user.
    pub path_filter: String,
    /// Raw unified diff text from the last successful refresh.
    pub output: String,
    /// Status line shown above the diff.
    pub status: Option<String>,
    /// Whether `status` reports an error.
    pub is_error: bool,
    /// Whether a refresh has ever completed.
    pub loaded: bool,
    /// Which git diff is shown.
    pub scope: DiffScope,
    /// File patches from the last refresh.
    pub files: Vec<ReviewedFile>,
    /// Patches reverted in this session that the current diff no longer lists.
    pub retained: Vec<ReviewedFile>,
    /// Session review comments.
    pub reviews: ReviewSet,
    /// Text of the pending new comment.
    pub comment_draft: String,
    /// Anchor of the pending new comment.
    pub comment_target: Option<CommentTarget>,
    /// Id of the comment whose text is being edited.
    pub editing_comment: Option<u64>,
    /// Text of the comment being edited.
    pub editing_text: String,
    /// Whether files without an explicit user toggle start expanded (set by
    /// the last refresh from the file count).
    pub expand_all: bool,
    /// Files explicitly expanded by the user.
    pub expanded: BTreeSet<String>,
    /// Files explicitly collapsed by the user.
    pub collapsed: BTreeSet<String>,
}

impl DiffState {
    /// Number of review comments.
    pub fn comment_count(&self) -> usize {
        self.reviews.comments.len()
    }

    /// Number of unresolved review comments.
    pub fn unresolved_comment_count(&self) -> usize {
        self.reviews.unresolved().len()
    }

    /// Number of patches that can be applied right now.
    pub fn applicable_count(&self) -> usize {
        self.files
            .iter()
            .chain(self.retained.iter())
            .filter(|file| file.status == PatchStatus::NotApplied)
            .count()
    }

    /// Number of patches that can be reverted right now.
    pub fn applied_count(&self) -> usize {
        self.files
            .iter()
            .chain(self.retained.iter())
            .filter(|file| file.status == PatchStatus::Applied)
            .count()
    }

    /// Number of conflicting patches.
    pub fn conflict_count(&self) -> usize {
        self.files
            .iter()
            .chain(self.retained.iter())
            .filter(|file| matches!(file.status, PatchStatus::Conflict(_)))
            .count()
    }

    /// Comments anchored to one file.
    pub fn comments_for(&self, path: &str) -> Vec<&ReviewComment> {
        self.reviews.comments_for(path)
    }

    /// Whether the hunks of `path` are currently shown.
    pub fn is_expanded(&self, path: &str) -> bool {
        if self.collapsed.contains(path) {
            false
        } else if self.expanded.contains(path) {
            true
        } else {
            self.expand_all
        }
    }

    /// Show or hide the hunks of one file.
    pub fn toggle_expanded(&mut self, path: &str) {
        if self.is_expanded(path) {
            self.expanded.remove(path);
            self.collapsed.insert(path.to_owned());
        } else {
            self.collapsed.remove(path);
            self.expanded.insert(path.to_owned());
        }
    }

    /// Begin a new comment anchored to `path` / `side` / `line`. Changing the
    /// anchor discards an unsubmitted draft for a different anchor.
    pub fn begin_comment(&mut self, path: &str, side: DiffSide, line: u32) {
        let same = self
            .comment_target
            .as_ref()
            .map(|target| target.path == path && target.side == side && target.line == line)
            .unwrap_or(false);
        if !same {
            self.comment_draft.clear();
        }
        self.comment_target = Some(CommentTarget {
            path: path.to_owned(),
            side,
            line,
        });
    }

    /// Discard the pending comment draft.
    pub fn cancel_comment(&mut self) {
        self.comment_target = None;
        self.comment_draft.clear();
    }

    /// Add a comment anchored to a file / side / line. `line == 0` is a
    /// file-level comment.
    pub fn add_comment(
        &mut self,
        path: &str,
        side: DiffSide,
        line: u32,
        text: &str,
    ) -> Result<u64, String> {
        let path = path.trim();
        let text = text.trim();
        if path.is_empty() {
            return Err("A review comment needs a file path.".to_owned());
        }
        if text.is_empty() {
            return Err("A review comment needs some text.".to_owned());
        }
        let id = self.reviews.add_comment(path, side, line, text);
        self.comment_target = None;
        self.comment_draft.clear();
        Ok(id)
    }

    /// Replace the text of an existing comment.
    pub fn edit_comment(&mut self, id: u64, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("A review comment needs some text.".to_owned());
        }
        let Some(comment) = self
            .reviews
            .comments
            .iter_mut()
            .find(|comment| comment.id == id)
        else {
            return Err(format!("No review comment with id {id}."));
        };
        comment.text = text.to_owned();
        if self.editing_comment == Some(id) {
            self.editing_comment = None;
            self.editing_text.clear();
        }
        Ok(())
    }

    /// Delete a comment. Returns whether it existed.
    pub fn delete_comment(&mut self, id: u64) -> bool {
        let removed = self.reviews.remove(id);
        if removed && self.editing_comment == Some(id) {
            self.editing_comment = None;
            self.editing_text.clear();
        }
        removed
    }

    /// Mark a comment resolved. Returns whether it existed.
    pub fn resolve_comment(&mut self, id: u64) -> bool {
        self.reviews.resolve(id)
    }

    /// Forget a retained (previously reverted) patch without touching the
    /// workspace. Returns whether it existed.
    pub fn forget_retained(&mut self, path: &str) -> bool {
        let before = self.retained.len();
        self.retained.retain(|file| file.path != path);
        self.retained.len() != before
    }

    // -- refresh ----------------------------------------------------------

    /// Fetch the selected git diff, parse it and classify every file patch
    /// against the current workspace. Comments and retained patches survive a
    /// refresh.
    pub fn refresh(&mut self, workspace: &Path) {
        self.loaded = true;
        self.is_error = false;
        self.output.clear();
        self.files.clear();

        let filter = self.path_filter.trim().replace('\\', "/");
        if !filter.is_empty() {
            if let Err(message) = safe_relative_path(&filter) {
                self.fail(format!("invalid path filter: {message}"));
                return;
            }
        }
        let repo = match GitRepo::open(workspace) {
            Ok(repo) => repo,
            Err(error) => {
                self.fail(format!("git is unavailable for this workspace: {error}"));
                return;
            }
        };
        let prefix = match workspace_git_prefix(workspace, &repo) {
            Ok(prefix) => prefix,
            Err(message) => {
                self.fail(message);
                return;
            }
        };
        let diff_text = match run_git_diff(&repo, &filter, self.scope.staged(), &prefix) {
            Ok(text) => text,
            Err(error) => {
                self.fail(format!("git diff failed: {error}"));
                return;
            }
        };
        self.output = diff_text;
        let patches = match parse_patches(&self.output) {
            Ok(patches) => scope_patches_to_workspace(patches, &prefix),
            Err(error) => {
                let message = format!("diff parse failed: {error}");
                self.fail(message);
                return;
            }
        };

        // For the staged scope we also need the working-tree diff to know
        // whether the working tree equals the index (applied) or has been
        // reset to the base (not applied) — see `ReviewedFile::review_staged`.
        let working_patches: Option<Vec<FilePatch>> = if self.scope.staged() {
            run_git_diff(&repo, &filter, false, &prefix)
                .ok()
                .and_then(|text| parse_patches(&text).ok())
                .map(|patches| scope_patches_to_workspace(patches, &prefix))
        } else {
            None
        };

        for patch in patches {
            let reviewed = match self.scope {
                DiffScope::WorkingTree => ReviewedFile::review_working(patch, workspace),
                DiffScope::Staged => {
                    let working = working_patches.as_ref().and_then(|patches| {
                        let key = patch.new_path.as_deref().or(patch.old_path.as_deref())?;
                        patches.iter().find(|candidate| {
                            candidate.new_path.as_deref() == Some(key)
                                || candidate.old_path.as_deref() == Some(key)
                        })
                    });
                    ReviewedFile::review_staged(
                        patch,
                        workspace,
                        working,
                        working_patches.is_some(),
                    )
                }
            };
            self.files.push(reviewed);
        }
        self.merge_retained(workspace);
        self.expand_all = self.files.len() + self.retained.len() <= AUTO_EXPAND_FILES;
        self.expanded.clear();
        self.collapsed.clear();
        let conflicts = self.conflict_count();

        let scope = self.scope.label();
        self.status = Some(if self.files.is_empty() && self.retained.is_empty() {
            format!("No {scope} changes (or this workspace is not a git repository).")
        } else if conflicts > 0 {
            format!(
                "{scope}: {} file(s), {conflicts} conflict(s) — apply/revert is blocked for conflicting files.",
                self.files.len()
            )
        } else {
            let retained = if self.retained.is_empty() {
                String::new()
            } else {
                format!(
                    ", {} retained reverted patch(es) available to re-apply",
                    self.retained.len()
                )
            };
            format!(
                "{scope}: {} file(s) parsed from git diff{retained}; apply/revert validate SHA-256 base/result hashes.",
                self.files.len()
            )
        });
        self.is_error = false;
    }

    fn fail(&mut self, message: String) {
        self.is_error = true;
        self.output.clear();
        self.files.clear();
        self.status = Some(message);
    }

    /// Re-review retained patches against the workspace and drop any whose
    /// path is once again present in the freshly fetched diff.
    fn merge_retained(&mut self, workspace: &Path) {
        if self.retained.is_empty() {
            return;
        }
        let fresh: BTreeSet<String> = self.files.iter().map(|file| file.path.clone()).collect();
        let old = std::mem::take(&mut self.retained);
        self.retained = old
            .into_iter()
            .filter(|file| !fresh.contains(&file.path))
            .map(|file| ReviewedFile::review_retained(file.patch, workspace))
            .collect();
    }

    // -- apply / revert ---------------------------------------------------

    fn find_file(&self, path: &str) -> Option<&ReviewedFile> {
        self.files
            .iter()
            .chain(self.retained.iter())
            .find(|file| file.path == path)
    }

    /// Apply one reviewed patch (from the fetched diff or the retained list).
    /// The workspace is only written after the base and result hashes check
    /// out; the diff is refreshed afterwards.
    pub fn apply_path(&mut self, workspace: &Path, path: &str) -> Result<(), String> {
        let result = (|| -> Result<(), String> {
            let file = self
                .find_file(path)
                .ok_or_else(|| format!("No reviewed patch for `{path}`."))?;
            apply_file_patch(workspace, file)
        })();
        self.finish_operation(workspace, result, path, true)
    }

    /// Revert one applied patch. The patch is retained for re-apply when the
    /// refreshed git diff no longer lists it.
    pub fn revert_path(&mut self, workspace: &Path, path: &str) -> Result<(), String> {
        let result = (|| -> Result<(), String> {
            let file = self
                .find_file(path)
                .ok_or_else(|| format!("No reviewed patch for `{path}`."))?;
            revert_file_patch(workspace, file)
        })();
        if result.is_ok() {
            self.retain_reverted(std::slice::from_ref(&path.to_owned()));
        }
        self.finish_operation(workspace, result, path, false)
    }

    /// Apply every patch whose base matches the workspace. All targets are
    /// preflighted (read + hash + context checks) before the first write, so a
    /// mismatch in any file leaves the workspace untouched. A conflicting file
    /// anywhere in the review list blocks the whole-patch action; use the
    /// per-file buttons to apply the non-conflicting files individually.
    pub fn apply_all(&mut self, workspace: &Path) -> Result<usize, String> {
        let conflicts = self.conflict_count();
        if conflicts > 0 {
            let message = format!(
                "Cannot apply the whole diff: {conflicts} file(s) conflict with the workspace. No files were written; use the per-file Apply button or refresh after resolving the conflict."
            );
            self.status = Some(message.clone());
            self.is_error = true;
            return Err(message);
        }
        let paths: Vec<String> = self
            .files
            .iter()
            .chain(self.retained.iter())
            .filter(|file| file.status == PatchStatus::NotApplied)
            .map(|file| file.path.clone())
            .collect();
        if paths.is_empty() {
            let message =
                "No reviewed file is ready to apply (the workspace already has the diff result, or files conflict)."
                    .to_owned();
            self.status = Some(message.clone());
            self.is_error = true;
            return Err(message);
        }
        let mut prepared = Vec::with_capacity(paths.len());
        for path in &paths {
            let file = self
                .find_file(path)
                .ok_or_else(|| format!("No reviewed patch for `{path}`."))?;
            match prepare_apply(workspace, file) {
                Ok(change) => prepared.push(change),
                Err(error) => {
                    let message = format!(
                        "Apply preflight failed for `{path}`: {error}. No files were written."
                    );
                    self.status = Some(message.clone());
                    self.is_error = true;
                    return Err(message);
                }
            }
        }
        let total = prepared.len();
        let mut applied = 0usize;
        for change in &prepared {
            if let Err(error) = commit_change(workspace, change) {
                let message = format!(
                    "Applied {applied} of {total} file(s), then failed on `{}`: {error}",
                    change.path
                );
                self.refresh(workspace);
                self.status = Some(message.clone());
                self.is_error = true;
                return Err(message);
            }
            applied += 1;
        }
        self.refresh(workspace);
        let message = format!(
            "Applied {applied} file patch(es); SHA-256 base/result hashes validated and files written atomically."
        );
        self.status = Some(message);
        self.is_error = false;
        Ok(applied)
    }

    /// Revert every patch whose result matches the workspace. All targets are
    /// preflighted before the first write. As with [`Self::apply_all`], any
    /// conflicting file blocks the whole-patch action.
    pub fn revert_all(&mut self, workspace: &Path) -> Result<usize, String> {
        let conflicts = self.conflict_count();
        if conflicts > 0 {
            let message = format!(
                "Cannot revert the whole diff: {conflicts} file(s) conflict with the workspace. No files were written; use the per-file Revert button or refresh after resolving the conflict."
            );
            self.status = Some(message.clone());
            self.is_error = true;
            return Err(message);
        }
        let paths: Vec<String> = self
            .files
            .iter()
            .chain(self.retained.iter())
            .filter(|file| file.status == PatchStatus::Applied)
            .map(|file| file.path.clone())
            .collect();
        if paths.is_empty() {
            let message =
                "No applied file patch is available to revert (the workspace already has the base, or files conflict)."
                    .to_owned();
            self.status = Some(message.clone());
            self.is_error = true;
            return Err(message);
        }
        let mut prepared = Vec::with_capacity(paths.len());
        for path in &paths {
            let file = self
                .find_file(path)
                .ok_or_else(|| format!("No reviewed patch for `{path}`."))?;
            match prepare_revert(workspace, file) {
                Ok(change) => prepared.push(change),
                Err(error) => {
                    let message = format!(
                        "Revert preflight failed for `{path}`: {error}. No files were written."
                    );
                    self.status = Some(message.clone());
                    self.is_error = true;
                    return Err(message);
                }
            }
        }
        let total = prepared.len();
        let mut reverted: Vec<String> = Vec::new();
        for change in &prepared {
            if let Err(error) = commit_change(workspace, change) {
                let message = format!(
                    "Reverted {} of {total} file(s), then failed on `{}`: {error}",
                    reverted.len(),
                    change.path
                );
                self.retain_reverted(&reverted);
                self.refresh(workspace);
                self.status = Some(message.clone());
                self.is_error = true;
                return Err(message);
            }
            reverted.push(change.path.clone());
        }
        self.retain_reverted(&reverted);
        self.refresh(workspace);
        let message = format!(
            "Reverted {} file patch(es); SHA-256 result/base hashes validated and files written atomically.",
            reverted.len()
        );
        self.status = Some(message);
        self.is_error = false;
        Ok(reverted.len())
    }

    /// Move reverted patches that came from the fetched diff into `retained`
    /// so they can be applied again after the refresh drops them from git.
    fn retain_reverted(&mut self, paths: &[String]) {
        for path in paths {
            if let Some(index) = self.files.iter().position(|file| &file.path == path) {
                let mut retained = self.files[index].clone();
                retained.retained = true;
                self.retained.retain(|file| file.path != *path);
                self.retained.push(retained);
            }
        }
    }

    fn finish_operation(
        &mut self,
        workspace: &Path,
        result: Result<(), String>,
        path: &str,
        applying: bool,
    ) -> Result<(), String> {
        match result {
            Ok(()) => {
                self.refresh(workspace);
                let message = if applying {
                    format!(
                        "Applied patch for `{path}`; SHA-256 base/result hashes validated and the file written atomically."
                    )
                } else {
                    format!(
                        "Reverted patch for `{path}`; SHA-256 result/base hashes validated. The patch stays in the review list for re-apply."
                    )
                };
                self.status = Some(message);
                self.is_error = false;
                Ok(())
            }
            Err(error) => {
                let verb = if applying { "Apply" } else { "Revert" };
                self.status = Some(format!("{verb} failed for `{path}`: {error}"));
                self.is_error = true;
                Err(error)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Git diff fetching
// ---------------------------------------------------------------------------

/// Path of `workspace` relative to the git repository root, using `/`, or an
/// empty string when the workspace is the repository root. Git reports diff
/// paths relative to the repository root, so a workspace that is a subdirectory
/// of a larger repository must be scoped with a pathspec and have its prefix
/// stripped from patch paths.
fn workspace_git_prefix(workspace: &Path, repo: &GitRepo) -> Result<String, String> {
    let workspace_canon = fs::canonicalize(workspace)
        .map_err(|error| format!("cannot resolve workspace root: {error}"))?;
    let root_canon = fs::canonicalize(repo.root()).unwrap_or_else(|_| repo.root().to_path_buf());
    if workspace_canon == root_canon {
        return Ok(String::new());
    }
    match workspace_canon.strip_prefix(&root_canon) {
        Ok(relative) => Ok(relative.to_string_lossy().replace('\\', "/")),
        Err(_) => Err(format!(
            "workspace {} is not inside the git repository root {}",
            workspace_canon.display(),
            root_canon.display()
        )),
    }
}

/// Keep only patches whose paths are inside the workspace prefix and rewrite
/// those paths to be workspace-relative.
fn scope_patches_to_workspace(patches: Vec<FilePatch>, prefix: &str) -> Vec<FilePatch> {
    if prefix.is_empty() {
        return patches;
    }
    let prefix_slash = format!("{prefix}/");
    patches
        .into_iter()
        .filter_map(|mut patch| {
            let mut inside = true;
            for path in [&mut patch.old_path, &mut patch.new_path] {
                if let Some(value) = path {
                    match value.strip_prefix(&prefix_slash) {
                        Some(stripped) => *value = stripped.to_owned(),
                        None => inside = false,
                    }
                }
            }
            inside.then_some(patch)
        })
        .collect()
}

fn run_git_diff(
    repo: &GitRepo,
    filter: &str,
    staged: bool,
    prefix: &str,
) -> Result<String, String> {
    let pathspec = match (prefix.is_empty(), filter.is_empty()) {
        (true, true) => None,
        (true, false) => Some(filter.to_owned()),
        (false, true) => Some(prefix.to_owned()),
        (false, false) => Some(format!("{prefix}/{filter}")),
    };
    let result = match pathspec {
        Some(pathspec) => repo.diff_for_path(&pathspec, staged),
        None => repo.diff(staged),
    };
    result.map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// Reviewing patches against the workspace
// ---------------------------------------------------------------------------

fn count_changes(patch: &FilePatch) -> (usize, usize) {
    let mut additions = 0usize;
    let mut deletions = 0usize;
    for hunk in &patch.hunks {
        for line in &hunk.lines {
            match line {
                DiffLine::Added(_) => additions += 1,
                DiffLine::Removed(_) => deletions += 1,
                DiffLine::Context(_) => {}
            }
        }
    }
    (additions, deletions)
}

/// Determine the target path and kind of a parsed patch. Add/delete patches
/// are recognised from the missing `/dev/null` side. Renames are rejected
/// because the review flow only applies one path per patch.
fn patch_target(patch: &FilePatch) -> Result<(String, PatchKind), String> {
    match (&patch.old_path, &patch.new_path) {
        (None, Some(new)) => {
            safe_relative_path(new)?;
            Ok((new.clone(), PatchKind::Add))
        }
        (Some(old), None) => {
            safe_relative_path(old)?;
            Ok((old.clone(), PatchKind::Delete))
        }
        (Some(old), Some(new)) if old == new => {
            safe_relative_path(new)?;
            Ok((new.clone(), PatchKind::Modify))
        }
        (Some(old), Some(new)) => Err(format!(
            "renames are not supported by the review flow (`{old}` -> `{new}`); use git or apply such a change manually"
        )),
        (None, None) => Err("the patch has neither an old nor a new path".to_owned()),
    }
}

impl ReviewedFile {
    fn base(path: String, kind: PatchKind, patch: FilePatch, retained: bool) -> Self {
        let (additions, deletions) = count_changes(&patch);
        Self {
            path,
            kind,
            patch,
            status: PatchStatus::Conflict("not reviewed yet".to_owned()),
            additions,
            deletions,
            retained,
        }
    }

    fn unresolved(path: String, kind: PatchKind, patch: FilePatch, message: String) -> Self {
        let mut file = Self::base(path, kind, patch, false);
        file.status = PatchStatus::Conflict(message);
        file
    }

    fn parse_target(patch: &FilePatch) -> Result<(String, PatchKind), (String, String)> {
        patch_target(patch).map_err(|message| {
            let path = patch
                .new_path
                .clone()
                .or_else(|| patch.old_path.clone())
                .unwrap_or_default();
            (path, message)
        })
    }

    /// Review a patch from `git diff` (index → working tree). The working tree
    /// is, by definition of that diff, the result side.
    pub fn review_working(patch: FilePatch, workspace: &Path) -> Self {
        let (path, kind) = match Self::parse_target(&patch) {
            Ok(target) => target,
            Err((path, message)) => {
                return Self::unresolved(path, PatchKind::Modify, patch, message);
            }
        };
        let mut file = Self::base(path, kind, patch, false);
        let result = (|| -> Result<PatchStatus, String> {
            let current = read_workspace_file(workspace, &file.path)?;
            match file.kind {
                PatchKind::Add => {
                    let Some(new_content) = current else {
                        return Err(format!(
                            "added file `{}` is missing from the working tree",
                            file.path
                        ));
                    };
                    let old_content = file.patch.revert(&new_content).map_err(|error| {
                        format!("the diff does not describe `{}`: {error}", file.path)
                    })?;
                    if !old_content.is_empty() {
                        return Err(format!(
                            "the addition patch for `{}` reverses to non-empty base content",
                            file.path
                        ));
                    }
                    set_hashes(&mut file.patch, &old_content, &new_content, &file.path)?;
                }
                PatchKind::Delete => {
                    if current.is_some() {
                        return Err(format!(
                            "file `{}` still exists, so the deletion diff does not describe the working tree",
                            file.path
                        ));
                    }
                    let old_content = file.patch.revert("").map_err(|error| {
                        format!("the diff does not describe `{}`: {error}", file.path)
                    })?;
                    set_hashes(&mut file.patch, &old_content, "", &file.path)?;
                }
                PatchKind::Modify => {
                    let Some(new_content) = current else {
                        return Err(format!(
                            "file `{}` is missing from the working tree",
                            file.path
                        ));
                    };
                    let old_content = file.patch.revert(&new_content).map_err(|error| {
                        format!("the diff does not describe `{}`: {error}", file.path)
                    })?;
                    set_hashes(&mut file.patch, &old_content, &new_content, &file.path)?;
                }
            }
            Ok(PatchStatus::Applied)
        })();
        file.status = result.unwrap_or_else(PatchStatus::Conflict);
        file
    }

    /// Review a patch from `git diff --staged` (HEAD → index).
    ///
    /// The staged result lives in the index, not necessarily in the working
    /// tree. `working` is the working-tree patch for the same path (if the
    /// working tree differs from the index); reversing it against the current
    /// file reconstructs the index content. When `working_diff_available` is
    /// false the staged file cannot be classified safely and is reported as a
    /// conflict.
    pub fn review_staged(
        patch: FilePatch,
        workspace: &Path,
        working: Option<&FilePatch>,
        working_diff_available: bool,
    ) -> Self {
        let (path, kind) = match Self::parse_target(&patch) {
            Ok(target) => target,
            Err((path, message)) => {
                return Self::unresolved(path, PatchKind::Modify, patch, message);
            }
        };
        let mut file = Self::base(path, kind, patch, false);
        if !working_diff_available {
            file.status = PatchStatus::Conflict(
                "could not read the working-tree diff, so it is unclear whether this staged change is already in the working tree; fix `git diff` and refresh".to_owned(),
            );
            return file;
        }
        let result = (|| -> Result<PatchStatus, String> {
            let current = read_workspace_file(workspace, &file.path)?;
            let index_content = derive_index_content(&file.path, current.as_deref(), working)?;
            let (old_content, new_content) = match file.kind {
                PatchKind::Add => {
                    let Some(index) = index_content else {
                        return Err(format!(
                            "added file `{}` is not present in the index",
                            file.path
                        ));
                    };
                    let old = file.patch.revert(&index).map_err(|error| {
                        format!("staged diff for `{}` is inconsistent: {error}", file.path)
                    })?;
                    if !old.is_empty() {
                        return Err(format!(
                            "the staged addition of `{}` reverses to non-empty base content",
                            file.path
                        ));
                    }
                    (old, index)
                }
                PatchKind::Delete => {
                    if index_content.is_some() {
                        return Err(format!(
                            "file `{}` is still in the index, so the staged deletion cannot be verified",
                            file.path
                        ));
                    }
                    let old = file.patch.revert("").map_err(|error| {
                        format!(
                            "staged deletion of `{}` is inconsistent: {error}",
                            file.path
                        )
                    })?;
                    (old, String::new())
                }
                PatchKind::Modify => {
                    let Some(index) = index_content else {
                        return Err(format!("file `{}` is not present in the index", file.path));
                    };
                    let old = file.patch.revert(&index).map_err(|error| {
                        format!("staged diff for `{}` is inconsistent: {error}", file.path)
                    })?;
                    (old, index)
                }
            };
            set_hashes(&mut file.patch, &old_content, &new_content, &file.path)?;
            Ok(classify_contents(
                &file.path,
                file.kind,
                current.as_deref(),
                &old_content,
                &new_content,
            ))
        })();
        file.status = result.unwrap_or_else(PatchStatus::Conflict);
        file
    }

    /// Review a retained patch (previously reverted in this session) using its
    /// stored SHA-256 hashes. Hash mismatches are reported as conflicts.
    pub fn review_retained(patch: FilePatch, workspace: &Path) -> Self {
        let (path, kind) = match Self::parse_target(&patch) {
            Ok(target) => target,
            Err((path, message)) => {
                return Self::unresolved(path, PatchKind::Modify, patch, message);
            }
        };
        let mut file = Self::base(path, kind, patch, true);
        let result = (|| -> Result<PatchStatus, String> {
            let Some(old_hash) = file.patch.old_hash.clone() else {
                return Err("the reviewed patch has no base hash; refresh the diff".to_owned());
            };
            let Some(new_hash) = file.patch.new_hash.clone() else {
                return Err("the reviewed patch has no result hash; refresh the diff".to_owned());
            };
            let current = read_workspace_file(workspace, &file.path)?;
            match file.kind {
                PatchKind::Add => match &current {
                    None => {
                        let base = content_hash("");
                        if base != old_hash {
                            return Err(base_hash_error(&file.path, &old_hash, &base));
                        }
                        let new_content = file
                            .patch
                            .apply("")
                            .map_err(|error| format!("cannot apply `{}`: {error}", file.path))?;
                        verify_result_hash(&file.path, &new_hash, &new_content)?;
                        Ok(PatchStatus::NotApplied)
                    }
                    Some(content) => {
                        let actual = content_hash(content);
                        if actual == new_hash {
                            let old_content = file.patch.revert(content).map_err(|error| {
                                format!("cannot revert `{}`: {error}", file.path)
                            })?;
                            verify_base_hash(&file.path, &old_hash, &old_content)?;
                            Ok(PatchStatus::Applied)
                        } else {
                            Err(format!(
                                "file `{}` already exists and hashes to {actual}; expected base {old_hash} (absent) or result {new_hash}",
                                file.path
                            ))
                        }
                    }
                },
                PatchKind::Delete => match &current {
                    None => {
                        let result_hash = content_hash("");
                        if result_hash != new_hash {
                            return Err(format!(
                                "result hash mismatch for `{}`: the patch expects {new_hash}, but a deleted file hashes to {result_hash}",
                                file.path
                            ));
                        }
                        let old_content = file
                            .patch
                            .revert("")
                            .map_err(|error| format!("cannot revert `{}`: {error}", file.path))?;
                        verify_base_hash(&file.path, &old_hash, &old_content)?;
                        Ok(PatchStatus::Applied)
                    }
                    Some(content) => {
                        let actual = content_hash(content);
                        if actual == old_hash {
                            let new_content = file.patch.apply(content).map_err(|error| {
                                format!("cannot apply `{}`: {error}", file.path)
                            })?;
                            verify_result_hash(&file.path, &new_hash, &new_content)?;
                            Ok(PatchStatus::NotApplied)
                        } else {
                            Err(format!(
                                "file `{}` hashes to {actual}; expected base {old_hash} (present) or result {new_hash} (absent)",
                                file.path
                            ))
                        }
                    }
                },
                PatchKind::Modify => {
                    let Some(content) = &current else {
                        return Err(format!("file `{}` is missing", file.path));
                    };
                    let actual = content_hash(content);
                    if actual == old_hash {
                        let new_content = file
                            .patch
                            .apply(content)
                            .map_err(|error| format!("cannot apply `{}`: {error}", file.path))?;
                        verify_result_hash(&file.path, &new_hash, &new_content)?;
                        Ok(PatchStatus::NotApplied)
                    } else if actual == new_hash {
                        let old_content = file
                            .patch
                            .revert(content)
                            .map_err(|error| format!("cannot revert `{}`: {error}", file.path))?;
                        verify_base_hash(&file.path, &old_hash, &old_content)?;
                        Ok(PatchStatus::Applied)
                    } else {
                        Err(format!(
                            "base/result hash mismatch for `{}`: the current file hashes to {actual}, expected base {old_hash} or result {new_hash}",
                            file.path
                        ))
                    }
                }
            }
        })();
        file.status = result.unwrap_or_else(PatchStatus::Conflict);
        file
    }
}

/// Reconstruct the index content for `path` from the working-tree content and
/// the working-tree diff (index → working tree).
fn derive_index_content(
    path: &str,
    current: Option<&str>,
    working: Option<&FilePatch>,
) -> Result<Option<String>, String> {
    match (current, working) {
        (None, None) => Ok(None),
        (Some(content), None) => Ok(Some(content.to_owned())),
        (None, Some(patch)) => match (&patch.old_path, &patch.new_path) {
            (Some(_), None) => patch.revert("").map(Some).map_err(|error| {
                format!(
                    "cannot reconstruct the index version of `{path}` from the working-tree deletion: {error}"
                )
            }),
            (None, Some(_)) => Ok(None),
            _ => Err(format!(
                "the working-tree diff for `{path}` is inconsistent with the file being absent"
            )),
        },
        (Some(content), Some(patch)) => match (&patch.old_path, &patch.new_path) {
            (None, Some(_)) => Ok(None),
            (Some(_), Some(_)) => patch.revert(content).map(Some).map_err(|error| {
                format!(
                    "cannot reconstruct the index version of `{path}` from the working-tree diff: {error}"
                )
            }),
            _ => Err(format!(
                "the working-tree diff for `{path}` is inconsistent with the file being present"
            )),
        },
    }
}

fn classify_contents(
    path: &str,
    kind: PatchKind,
    current: Option<&str>,
    old_content: &str,
    new_content: &str,
) -> PatchStatus {
    match kind {
        PatchKind::Add => {
            if current == Some(new_content) {
                PatchStatus::Applied
            } else if current.is_none() {
                PatchStatus::NotApplied
            } else {
                PatchStatus::Conflict(format!(
                    "file `{path}` exists with content that differs from the diff result"
                ))
            }
        }
        PatchKind::Delete => {
            if current.is_none() {
                PatchStatus::Applied
            } else if current == Some(old_content) {
                PatchStatus::NotApplied
            } else {
                PatchStatus::Conflict(format!(
                    "file `{path}` matches neither the diff base nor the deletion result"
                ))
            }
        }
        PatchKind::Modify => {
            if current == Some(new_content) {
                PatchStatus::Applied
            } else if current == Some(old_content) {
                PatchStatus::NotApplied
            } else {
                PatchStatus::Conflict(format!(
                    "file `{path}` matches neither the diff base nor its result; it changed since the diff was loaded"
                ))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Hash helpers
// ---------------------------------------------------------------------------

fn base_hash_error(path: &str, expected: &str, actual: &str) -> String {
    format!(
        "base hash mismatch for `{path}`: expected {expected}, got {actual}; the file changed since the diff was loaded"
    )
}

fn result_hash_error(path: &str, expected: &str, actual: &str) -> String {
    format!(
        "result hash mismatch for `{path}`: expected {expected}, got {actual}; the file changed since the diff was loaded"
    )
}

fn verify_base_hash(path: &str, expected: &str, content: &str) -> Result<(), String> {
    let actual = content_hash(content);
    if actual == expected {
        Ok(())
    } else {
        Err(base_hash_error(path, expected, &actual))
    }
}

fn verify_result_hash(path: &str, expected: &str, content: &str) -> Result<(), String> {
    let actual = content_hash(content);
    if actual == expected {
        Ok(())
    } else {
        Err(result_hash_error(path, expected, &actual))
    }
}

/// Attach computed hashes to a patch, rejecting hashes already present in the
/// diff that do not match the reconstructed content.
fn set_hashes(
    patch: &mut FilePatch,
    old_content: &str,
    new_content: &str,
    path: &str,
) -> Result<(), String> {
    let old_hash = content_hash(old_content);
    let new_hash = content_hash(new_content);
    if let Some(expected) = &patch.old_hash {
        if *expected != old_hash {
            return Err(base_hash_error(path, expected, &old_hash));
        }
    }
    if let Some(expected) = &patch.new_hash {
        if *expected != new_hash {
            return Err(result_hash_error(path, expected, &new_hash));
        }
    }
    patch.old_hash = Some(old_hash);
    patch.new_hash = Some(new_hash);
    Ok(())
}

// ---------------------------------------------------------------------------
// Workspace I/O (confined reads, template writes, deletion)
// ---------------------------------------------------------------------------

/// Read a workspace file as UTF-8 text, or `None` when it does not exist.
/// Symlinks, junctions and `..` are resolved and must stay inside `workspace`.
fn read_workspace_file(workspace: &Path, relative: &str) -> Result<Option<String>, String> {
    let rel = safe_relative_path(relative)?;
    let workspace_canon = fs::canonicalize(workspace)
        .map_err(|error| format!("cannot resolve workspace root: {error}"))?;
    let candidate = workspace_canon.join(&rel);
    match fs::canonicalize(&candidate) {
        Ok(canon) => {
            if !canon.starts_with(&workspace_canon) {
                return Err(format!(
                    "`{relative}` resolves outside the workspace; refusing to read or write it"
                ));
            }
            let metadata = fs::metadata(&canon)
                .map_err(|error| format!("cannot inspect `{relative}`: {error}"))?;
            if metadata.is_dir() {
                return Err(format!("`{relative}` is a directory, not a file"));
            }
            if metadata.len() > DIFF_MAX_FILE_BYTES {
                return Err(format!(
                    "`{relative}` is {} bytes; the diff review flow handles files up to {DIFF_MAX_FILE_BYTES} bytes",
                    metadata.len()
                ));
            }
            let bytes =
                fs::read(&canon).map_err(|error| format!("cannot read `{relative}`: {error}"))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("`{relative}` is not valid UTF-8 text"))?;
            Ok(Some(text))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if !parent_chain_inside(&workspace_canon, &candidate) {
                return Err(format!(
                    "`{relative}` resolves outside the workspace; refusing to read or write it"
                ));
            }
            Ok(None)
        }
        Err(error) => Err(format!("cannot resolve `{relative}`: {error}")),
    }
}

/// Delete a regular file inside the workspace. The resolved path must be
/// inside the workspace (symlinks/junctions are followed and re-checked).
fn remove_workspace_file(workspace: &Path, relative: &str) -> Result<(), String> {
    let rel = safe_relative_path(relative)?;
    let workspace_canon = fs::canonicalize(workspace)
        .map_err(|error| format!("cannot resolve workspace root: {error}"))?;
    let candidate = workspace_canon.join(&rel);
    let canon = fs::canonicalize(&candidate).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("cannot delete `{relative}`: the file does not exist")
        } else {
            format!("cannot resolve `{relative}` for deletion: {error}")
        }
    })?;
    if !canon.starts_with(&workspace_canon) {
        return Err(format!(
            "`{relative}` resolves outside the workspace; refusing to delete it"
        ));
    }
    let metadata =
        fs::metadata(&canon).map_err(|error| format!("cannot inspect `{relative}`: {error}"))?;
    if !metadata.is_file() {
        return Err(format!(
            "`{relative}` is not a regular file; refusing to delete it"
        ));
    }
    fs::remove_file(&canon).map_err(|error| format!("cannot delete `{relative}`: {error}"))
}

/// A fully validated change ready to be written. `content == None` deletes the
/// file.
#[derive(Clone, Debug)]
pub struct PreparedChange {
    /// Workspace-relative target path.
    pub path: String,
    /// New content, or `None` to delete the file.
    pub content: Option<String>,
    /// Validated SHA-256 of the base.
    pub old_hash: String,
    /// Validated SHA-256 of the result.
    pub new_hash: String,
}

/// Validate a patch for apply (base → result) and return the change to write.
///
/// Reads the current file, verifies its SHA-256 against the patch base hash
/// (computing the base/result hashes when the diff did not carry them), and
/// checks the result hash before anything is written.
pub fn prepare_apply(workspace: &Path, file: &ReviewedFile) -> Result<PreparedChange, String> {
    let patch = &file.patch;
    let current = read_workspace_file(workspace, &file.path)?;
    let old_content = match file.kind {
        PatchKind::Add => {
            if current.is_some() {
                if let Some(new_hash) = &patch.new_hash {
                    if let Some(content) = &current {
                        if content_hash(content) == *new_hash {
                            return Err(format!(
                                "`{}` already contains the diff result; use revert to undo it",
                                file.path
                            ));
                        }
                    }
                }
                return Err(format!(
                    "cannot apply the addition of `{}`: the file already exists",
                    file.path
                ));
            }
            String::new()
        }
        PatchKind::Delete => current.ok_or_else(|| {
            format!(
                "cannot apply the deletion of `{}`: the file does not exist (it may already be deleted)",
                file.path
            )
        })?,
        PatchKind::Modify => current.ok_or_else(|| {
            format!(
                "cannot apply the patch for `{}`: the file does not exist",
                file.path
            )
        })?,
    };
    let actual_old = content_hash(&old_content);
    let old_hash = patch.old_hash.clone().unwrap_or_else(|| actual_old.clone());
    if actual_old != old_hash {
        if let Some(new_hash) = &patch.new_hash {
            if file.kind != PatchKind::Add && actual_old == *new_hash {
                return Err(format!(
                    "`{}` already contains the diff result; use revert to undo it",
                    file.path
                ));
            }
        }
        return Err(base_hash_error(&file.path, &old_hash, &actual_old));
    }
    let new_content = patch
        .apply(&old_content)
        .map_err(|error| format!("cannot apply the patch for `{}`: {error}", file.path))?;
    let new_hash = patch
        .new_hash
        .clone()
        .unwrap_or_else(|| content_hash(&new_content));
    verify_result_hash(&file.path, &new_hash, &new_content)?;
    let content = if file.kind == PatchKind::Delete {
        if !new_content.is_empty() {
            return Err(format!(
                "the deletion patch for `{}` produced non-empty content ({})",
                file.path,
                new_content.len()
            ));
        }
        None
    } else {
        Some(new_content)
    };
    Ok(PreparedChange {
        path: file.path.clone(),
        content,
        old_hash,
        new_hash,
    })
}

/// Validate a patch for revert (result → base) and return the change to write.
pub fn prepare_revert(workspace: &Path, file: &ReviewedFile) -> Result<PreparedChange, String> {
    let patch = &file.patch;
    let current = read_workspace_file(workspace, &file.path)?;
    let new_content = match file.kind {
        PatchKind::Add => current.ok_or_else(|| {
            format!(
                "cannot revert the addition of `{}`: the file is already missing",
                file.path
            )
        })?,
        PatchKind::Delete => {
            if current.is_some() {
                return Err(format!(
                    "cannot revert the deletion of `{}`: the file exists (it may already be reverted or modified)",
                    file.path
                ));
            }
            String::new()
        }
        PatchKind::Modify => current.ok_or_else(|| {
            format!(
                "cannot revert the patch for `{}`: the file does not exist",
                file.path
            )
        })?,
    };
    let actual_new = content_hash(&new_content);
    let new_hash = patch.new_hash.clone().unwrap_or_else(|| actual_new.clone());
    if actual_new != new_hash {
        if let Some(old_hash) = &patch.old_hash {
            if file.kind != PatchKind::Delete && actual_new == *old_hash {
                return Err(format!(
                    "`{}` already contains the diff base; there is nothing to revert",
                    file.path
                ));
            }
        }
        return Err(result_hash_error(&file.path, &new_hash, &actual_new));
    }
    let old_content = patch
        .revert(&new_content)
        .map_err(|error| format!("cannot revert the patch for `{}`: {error}", file.path))?;
    let old_hash = patch
        .old_hash
        .clone()
        .unwrap_or_else(|| content_hash(&old_content));
    verify_base_hash(&file.path, &old_hash, &old_content)?;
    let content = if file.kind == PatchKind::Add {
        None
    } else {
        Some(old_content)
    };
    Ok(PreparedChange {
        path: file.path.clone(),
        content,
        old_hash,
        new_hash,
    })
}

/// Write one validated change atomically. Files go through
/// `realwor_tools::WriteFileTool` (sibling temp file + rename, workspace
/// confinement); deletions use the confined helper above.
pub fn commit_change(workspace: &Path, change: &PreparedChange) -> Result<(), String> {
    match &change.content {
        Some(content) => {
            let tool = WriteFileTool::new();
            let context = ToolContext::new(workspace.to_path_buf());
            let arguments = serde_json::json!({
                "path": change.path,
                "content": content,
            });
            match tool.call(arguments, &context) {
                Ok(result) if result.is_error => Err(format!(
                    "could not write `{}`: {}",
                    change.path, result.content
                )),
                Ok(_) => Ok(()),
                Err(error) => Err(format!("could not write `{}`: {error}", change.path)),
            }
        }
        None => remove_workspace_file(workspace, &change.path),
    }
}

/// Convenience helper: validate and apply one reviewed patch.
pub fn apply_file_patch(workspace: &Path, file: &ReviewedFile) -> Result<(), String> {
    let change = prepare_apply(workspace, file)?;
    commit_change(workspace, &change)
}

/// Convenience helper: validate and revert one reviewed patch.
pub fn revert_file_patch(workspace: &Path, file: &ReviewedFile) -> Result<(), String> {
    let change = prepare_revert(workspace, file)?;
    commit_change(workspace, &change)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(text: &str) -> FilePatch {
        realwor_diff::parse_patch(text).unwrap()
    }

    #[test]
    fn patch_target_classifies_add_modify_delete() {
        let add = patch("--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n");
        assert_eq!(patch_target(&add).unwrap().1, PatchKind::Add);
        let delete = patch("--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-hello\n");
        assert_eq!(patch_target(&delete).unwrap().1, PatchKind::Delete);
        let modify = patch("--- a/f.txt\n+++ b/f.txt\n@@ -1 +1 @@\n-a\n+b\n");
        assert_eq!(patch_target(&modify).unwrap().1, PatchKind::Modify);
    }

    #[test]
    fn patch_target_rejects_escapes_and_renames() {
        let escape = patch("--- a/../secret.txt\n+++ b/../secret.txt\n@@ -1 +1 @@\n-a\n+b\n");
        assert!(patch_target(&escape).is_err());
        let absolute =
            patch("--- a/C:/Windows/win.ini\n+++ b/C:/Windows/win.ini\n@@ -1 +1 @@\n-a\n+b\n");
        assert!(patch_target(&absolute).is_err());
        let rename = patch("--- a/old.txt\n+++ b/new.txt\n@@ -1 +1 @@\n-a\n+b\n");
        assert!(patch_target(&rename).unwrap_err().contains("rename"));
    }

    #[test]
    fn side_label_is_stable() {
        assert_eq!(side_label(DiffSide::Old), "old");
        assert_eq!(side_label(DiffSide::New), "new");
    }
}
