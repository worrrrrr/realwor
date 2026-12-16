//! Headless tests for the diff review/apply/revert workflow: a real temporary
//! git repository, real workspace files, `realwor-diff` parsing and hashes, and
//! the UI state/action layer. No window or GPU is needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use realwor_diff::{parse_patch, FilePatch};
use realwor_ui::diff_review::{
    apply_file_patch, prepare_apply, DiffScope, DiffSide, DiffState, PatchKind, PatchStatus,
    ReviewedFile,
};
use realwor_ui::state::{AppState, UiAction};

static DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

const OLD_NOTES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
const NEW_NOTES: &str = "one\ntwo\nTHREE\nfour\nfive\ninserted\nsix\nseven\neight\nnine\nTEN\n";

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// A unique temp root containing a `repo` git repository. Dropping removes the
/// whole root (repo + any sibling files used by escape tests).
struct GitFixture {
    root: PathBuf,
    repo: PathBuf,
}

impl GitFixture {
    fn new(name: &str) -> Option<Self> {
        if !git_available() {
            return None;
        }
        let counter = DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "realwor-ui-diff-{name}-{}-{counter}-{nanos}",
            std::process::id()
        ));
        let repo = root.join("repo");
        fs::create_dir_all(&repo).expect("create repo dir");
        let fixture = Self { root, repo };
        fixture.git(&["init", "-q"]);
        fixture.git(&["config", "user.email", "test@example.invalid"]);
        fixture.git(&["config", "user.name", "Realwor Diff Test"]);
        Some(fixture)
    }

    fn workspace(&self) -> &Path {
        &self.repo
    }

    fn write(&self, relative: &str, content: &str) {
        let full = self.repo.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(full, content).expect("write file");
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.repo.join(relative)).expect("read file")
    }

    fn exists(&self, relative: &str) -> bool {
        self.repo.join(relative).exists()
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}{}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn commit_all(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }
}

impl Drop for GitFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn notes_repo(name: &str) -> Option<GitFixture> {
    let fixture = GitFixture::new(name)?;
    fixture.write("notes.txt", OLD_NOTES);
    fixture.commit_all("base");
    fixture.write("notes.txt", NEW_NOTES);
    Some(fixture)
}

#[test]
fn working_tree_diff_reverts_and_reapplies_with_retained_patch() {
    let Some(fixture) = notes_repo("roundtrip") else {
        return;
    };
    let workspace = fixture.workspace();
    let mut diff = DiffState::default();
    diff.refresh(workspace);

    assert!(diff.loaded);
    assert!(!diff.is_error, "status: {:?}", diff.status);
    assert_eq!(diff.files.len(), 1);
    let file = &diff.files[0];
    assert_eq!(file.path, "notes.txt");
    assert_eq!(file.kind, PatchKind::Modify);
    assert_eq!(file.status, PatchStatus::Applied);
    assert_eq!(file.additions, 3);
    assert_eq!(file.deletions, 2);
    assert!(file.patch.old_hash.is_some());
    assert!(file.patch.new_hash.is_some());
    assert!(diff.output.contains("--- a/notes.txt"));

    // Comment survives refresh and apply/revert operations.
    let id = diff
        .add_comment("notes.txt", DiffSide::New, 3, "is this right?")
        .expect("add comment");
    assert_eq!(diff.comment_count(), 1);
    assert_eq!(diff.unresolved_comment_count(), 1);

    // The working tree already contains the diff result: revert restores the
    // base and retains the patch because `git diff` no longer lists the file.
    diff.revert_path(workspace, "notes.txt").expect("revert");
    assert_eq!(fixture.read("notes.txt"), OLD_NOTES);
    assert!(diff.files.is_empty(), "git diff is clean after revert");
    assert_eq!(diff.retained.len(), 1);
    assert!(diff.retained[0].retained);
    assert_eq!(diff.retained[0].status, PatchStatus::NotApplied);
    assert_eq!(diff.comment_count(), 1);

    // Re-apply the retained patch: the file is restored and the patch returns
    // to the fresh diff.
    diff.apply_path(workspace, "notes.txt").expect("re-apply");
    assert_eq!(fixture.read("notes.txt"), NEW_NOTES);
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].status, PatchStatus::Applied);
    assert!(diff.retained.is_empty());

    // The comment is still anchored in the session review set.
    let comments = diff.comments_for("notes.txt");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].id, id);
    assert_eq!(comments[0].text, "is this right?");

    // Resolve / edit / delete through the state layer.
    assert!(diff.resolve_comment(id));
    assert_eq!(diff.unresolved_comment_count(), 0);
    diff.edit_comment(id, "looks right now").expect("edit");
    assert_eq!(diff.comments_for("notes.txt")[0].text, "looks right now");
    assert!(diff.delete_comment(id));
    assert_eq!(diff.comment_count(), 0);
}

#[test]
fn staged_diff_apply_then_revert_when_worktree_is_at_base() {
    let Some(fixture) = GitFixture::new("staged") else {
        return;
    };
    fixture.write("notes.txt", OLD_NOTES);
    fixture.commit_all("base");
    fixture.write("notes.txt", NEW_NOTES);
    fixture.git(&["add", "notes.txt"]);
    // Put the working tree back to the base while keeping the index staged.
    fixture.write("notes.txt", OLD_NOTES);

    let workspace = fixture.workspace();
    let mut diff = DiffState::default();
    diff.scope = DiffScope::Staged;
    diff.refresh(workspace);

    assert!(!diff.is_error, "status: {:?}", diff.status);
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].status, PatchStatus::NotApplied);
    assert_eq!(diff.files[0].kind, PatchKind::Modify);
    assert_eq!(diff.applicable_count(), 1);

    diff.apply_all(workspace).expect("apply staged diff");
    assert_eq!(fixture.read("notes.txt"), NEW_NOTES);
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].status, PatchStatus::Applied);
    assert_eq!(diff.applied_count(), 1);

    diff.revert_all(workspace).expect("revert staged diff");
    assert_eq!(fixture.read("notes.txt"), OLD_NOTES);
    // The staged diff still exists (index keeps the change); only the working
    // tree was reverted, so the same patch is now "ready to apply" again.
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].status, PatchStatus::NotApplied);
    assert!(diff.retained.is_empty());

    // Applying one file through an explicit path works as well.
    diff.apply_path(workspace, "notes.txt").expect("apply one");
    assert_eq!(fixture.read("notes.txt"), NEW_NOTES);
    diff.revert_path(workspace, "notes.txt")
        .expect("revert one");
    assert_eq!(fixture.read("notes.txt"), OLD_NOTES);
}

#[test]
fn add_and_delete_patches_handle_dev_null_paths() {
    // Added file: staged in the index but missing from the working tree.
    let Some(fixture) = GitFixture::new("add-delete") else {
        return;
    };
    fixture.write("base.txt", "base\n");
    fixture.commit_all("base");
    fixture.write("new.txt", "hello\nworld\n");
    fixture.git(&["add", "new.txt"]);
    fs::remove_file(fixture.workspace().join("new.txt")).expect("remove worktree copy");

    let workspace = fixture.workspace();
    let mut diff = DiffState::default();
    diff.scope = DiffScope::Staged;
    diff.refresh(workspace);
    let added = diff
        .files
        .iter()
        .find(|file| file.path == "new.txt")
        .expect("add patch");
    assert_eq!(added.kind, PatchKind::Add);
    assert_eq!(added.status, PatchStatus::NotApplied);

    diff.apply_path(workspace, "new.txt").expect("apply add");
    assert_eq!(fixture.read("new.txt"), "hello\nworld\n");
    assert_eq!(
        diff.files
            .iter()
            .find(|file| file.path == "new.txt")
            .expect("add patch after apply")
            .status,
        PatchStatus::Applied
    );

    diff.revert_path(workspace, "new.txt").expect("revert add");
    assert!(
        !fixture.exists("new.txt"),
        "reverting an add deletes the file"
    );
    assert!(!diff
        .files
        .iter()
        .any(|file| file.path == "new.txt" && file.status == PatchStatus::Applied));

    // Deleted file: committed file removed from the working tree (unstaged).
    let Some(fixture) = GitFixture::new("delete") else {
        return;
    };
    fixture.write("old.txt", "bye\n");
    fixture.commit_all("base");
    fs::remove_file(fixture.workspace().join("old.txt")).expect("remove old.txt");

    let mut diff = DiffState::default();
    diff.refresh(fixture.workspace());
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].kind, PatchKind::Delete);
    assert_eq!(diff.files[0].status, PatchStatus::Applied);

    diff.revert_path(fixture.workspace(), "old.txt")
        .expect("revert delete");
    assert_eq!(fixture.read("old.txt"), "bye\n");
    assert_eq!(diff.files.len(), 0);
    assert_eq!(diff.retained.len(), 1);
    assert_eq!(diff.retained[0].kind, PatchKind::Delete);
    assert_eq!(diff.retained[0].status, PatchStatus::NotApplied);

    diff.apply_path(fixture.workspace(), "old.txt")
        .expect("apply delete");
    assert!(
        !fixture.exists("old.txt"),
        "applying a delete removes the file"
    );
}

#[test]
fn hash_and_context_mismatches_are_rejected_without_writing() {
    let Some(fixture) = notes_repo("mismatch") else {
        return;
    };
    let workspace = fixture.workspace();
    let mut diff = DiffState::default();
    diff.refresh(workspace);
    assert_eq!(diff.files[0].status, PatchStatus::Applied);

    // Change the file behind the review state's back.
    fixture.write("notes.txt", "tampered\n");
    let apply_error = diff
        .apply_path(workspace, "notes.txt")
        .expect_err("apply must reject a changed base");
    assert!(
        apply_error.contains("hash mismatch"),
        "apply error: {apply_error}"
    );
    let revert_error = diff
        .revert_path(workspace, "notes.txt")
        .expect_err("revert must reject a changed result");
    assert!(
        revert_error.contains("hash mismatch"),
        "revert error: {revert_error}"
    );
    assert_eq!(
        fixture.read("notes.txt"),
        "tampered\n",
        "rejected operations must not write"
    );

    // A patch without hashes whose context does not match is rejected by the
    // hunk check (the base hash is computed first, then apply fails).
    let patch: FilePatch =
        parse_patch("--- a/f.txt\n+++ b/f.txt\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n")
            .expect("parse patch");
    fixture.write("f.txt", "a\nX\nc\n");
    let file = ReviewedFile {
        path: "f.txt".to_owned(),
        kind: PatchKind::Modify,
        patch,
        status: PatchStatus::NotApplied,
        additions: 1,
        deletions: 1,
        retained: false,
    };
    let error = prepare_apply(workspace, &file).expect_err("context mismatch");
    assert!(
        error.contains("context does not match"),
        "context error: {error}"
    );
    let error = apply_file_patch(workspace, &file).expect_err("context mismatch");
    assert!(
        error.contains("context does not match"),
        "context error: {error}"
    );
    assert_eq!(fixture.read("f.txt"), "a\nX\nc\n", "file must be untouched");
}

#[test]
fn workspace_escape_paths_are_rejected() {
    let Some(fixture) = GitFixture::new("escape") else {
        return;
    };
    let workspace = fixture.workspace();
    let outside = fixture.root.join("outside.txt");
    fs::write(&outside, "secret\n").expect("write outside file");

    // `realwor-diff` strips the `a/` prefix, leaving `../outside.txt`.
    let patch =
        parse_patch("--- a/../outside.txt\n+++ b/../outside.txt\n@@ -1 +1 @@\n-secret\n+owned\n")
            .expect("parse escape patch");
    assert_eq!(patch.old_path.as_deref(), Some("../outside.txt"));

    let reviewed = ReviewedFile::review_working(patch.clone(), workspace);
    assert!(
        matches!(reviewed.status, PatchStatus::Conflict(_)),
        "status: {:?}",
        reviewed.status
    );
    if let PatchStatus::Conflict(message) = &reviewed.status {
        assert!(
            message.contains("..") || message.contains("workspace"),
            "escape message: {message}"
        );
    }

    // Even a hand-built reviewed file must not escape the workspace.
    let manual = ReviewedFile {
        path: "../outside.txt".to_owned(),
        kind: PatchKind::Modify,
        patch,
        status: PatchStatus::NotApplied,
        additions: 1,
        deletions: 1,
        retained: false,
    };
    let error = apply_file_patch(workspace, &manual).expect_err("escape must be rejected");
    assert!(
        error.contains("..") || error.contains("workspace"),
        "escape error: {error}"
    );
    assert_eq!(
        fs::read_to_string(&outside).expect("outside file still readable"),
        "secret\n",
        "outside file must not be changed"
    );
    assert!(!fixture.exists("owned"));
}

#[test]
fn workspace_that_is_a_repository_subdirectory_is_scoped_and_stripped() {
    let Some(fixture) = GitFixture::new("subdir") else {
        return;
    };
    fixture.write("outside.txt", "root old\n");
    fixture.write("sub/notes.txt", OLD_NOTES);
    fixture.commit_all("base");
    fixture.write("outside.txt", "root new\n");
    fixture.write("sub/notes.txt", NEW_NOTES);

    let workspace = fixture.workspace().join("sub");
    let mut diff = DiffState::default();
    diff.refresh(&workspace);

    assert!(!diff.is_error, "status: {:?}", diff.status);
    assert_eq!(
        diff.files.len(),
        1,
        "only files under the workspace subdirectory belong to this diff"
    );
    assert_eq!(diff.files[0].path, "notes.txt");
    assert_eq!(diff.files[0].status, PatchStatus::Applied);

    diff.revert_path(&workspace, "notes.txt").expect("revert");
    assert_eq!(fixture.read("sub/notes.txt"), OLD_NOTES);
    // The repository-root change is outside the workspace and untouched.
    assert_eq!(fixture.read("outside.txt"), "root new\n");

    diff.apply_path(&workspace, "notes.txt").expect("re-apply");
    assert_eq!(fixture.read("sub/notes.txt"), NEW_NOTES);
}

#[test]
fn app_state_actions_drive_refresh_comments_apply_and_revert() {
    let Some(fixture) = notes_repo("app-state") else {
        return;
    };
    let workspace = fixture.workspace();
    let mut state = AppState::new(workspace);

    state.apply_action(UiAction::DiffRefresh);
    assert!(state.diff.loaded);
    assert!(!state.diff.is_error, "status: {:?}", state.diff.status);
    assert_eq!(state.diff.files.len(), 1);
    assert_eq!(state.diff.files[0].status, PatchStatus::Applied);

    // Add / edit / resolve / delete comments through UiAction.
    state.diff.comment_draft = "first note".to_owned();
    state.apply_action(UiAction::DiffAddComment {
        path: "notes.txt".to_owned(),
        side: DiffSide::New,
        line: 3,
        text: state.diff.comment_draft.clone(),
    });
    assert_eq!(state.diff.comment_count(), 1);
    let id = state.diff.reviews.comments[0].id;
    assert_eq!(state.diff.reviews.comments[0].line, 3);
    assert_eq!(state.diff.reviews.comments[0].side, DiffSide::New);
    state.apply_action(UiAction::DiffEditComment {
        id,
        text: "edited note".to_owned(),
    });
    assert_eq!(state.diff.reviews.comments[0].text, "edited note");
    state.apply_action(UiAction::DiffResolveComment(id));
    assert!(state.diff.reviews.comments[0].resolved);
    state.apply_action(UiAction::DiffDeleteComment(id));
    assert_eq!(state.diff.comment_count(), 0);

    // Revert through the action layer, then re-apply the retained patch.
    state.apply_action(UiAction::DiffRevert {
        path: Some("notes.txt".to_owned()),
    });
    assert_eq!(fixture.read("notes.txt"), OLD_NOTES);
    assert!(state
        .diff
        .status
        .as_deref()
        .is_some_and(|status| status.contains("Reverted")));
    assert_eq!(state.diff.retained.len(), 1);

    state.apply_action(UiAction::DiffApply { path: None });
    assert_eq!(fixture.read("notes.txt"), NEW_NOTES);
    assert_eq!(state.diff.files.len(), 1);
    assert_eq!(state.diff.files[0].status, PatchStatus::Applied);

    // Switching scope refreshes from `git diff --staged` (clean here).
    state.apply_action(UiAction::DiffSetScope(DiffScope::Staged));
    assert!(state.diff.files.is_empty());
    assert!(!state.diff.is_error, "status: {:?}", state.diff.status);
}

#[test]
fn comment_drafts_are_anchored_validated_and_cancellable() {
    let mut diff = DiffState::default();
    diff.begin_comment("src/lib.rs", DiffSide::New, 5);
    diff.comment_draft = "draft".to_owned();
    // Same anchor keeps the draft.
    diff.begin_comment("src/lib.rs", DiffSide::New, 5);
    assert_eq!(diff.comment_draft, "draft");
    // A different side/line discards the draft.
    diff.begin_comment("src/lib.rs", DiffSide::Old, 5);
    assert!(diff.comment_draft.is_empty());
    assert_eq!(
        diff.comment_target.as_ref().map(|target| target.side),
        Some(DiffSide::Old)
    );
    diff.cancel_comment();
    assert!(diff.comment_target.is_none());
    assert!(diff.comment_draft.is_empty());

    let file_note = diff
        .add_comment("src/lib.rs", DiffSide::New, 0, "  file level note  ")
        .expect("file-level comment");
    assert_eq!(diff.comments_for("src/lib.rs")[0].line, 0);
    assert_eq!(diff.comments_for("src/lib.rs")[0].text, "file level note");
    assert!(diff
        .add_comment("src/lib.rs", DiffSide::New, 1, "   ")
        .is_err());
    assert!(diff.edit_comment(file_note + 1000, "x").is_err());
    assert!(diff.edit_comment(file_note, "   ").is_err());
    assert!(!diff.resolve_comment(file_note + 1000));
    assert!(diff.delete_comment(file_note));
    assert!(!diff.delete_comment(file_note));
}

#[test]
fn whole_patch_apply_is_blocked_when_any_file_conflicts() {
    let Some(fixture) = GitFixture::new("conflict-block") else {
        return;
    };
    fixture.write("a.txt", "a-old\n");
    fixture.write("b.txt", "b-old\n");
    fixture.commit_all("base");
    fixture.write("a.txt", "a-new\n");
    fixture.write("b.txt", "b-new\n");
    fixture.git(&["add", "a.txt", "b.txt"]);
    // a.txt is reset to the base in the working tree (ready to apply); b.txt
    // has an extra working-tree edit beyond the index (a conflict).
    fixture.write("a.txt", "a-old\n");
    fixture.write("b.txt", "b-extra\n");

    let workspace = fixture.workspace();
    let mut diff = DiffState::default();
    diff.scope = DiffScope::Staged;
    diff.refresh(workspace);
    let a = diff
        .files
        .iter()
        .find(|file| file.path == "a.txt")
        .expect("a");
    assert_eq!(a.status, PatchStatus::NotApplied);
    let b = diff
        .files
        .iter()
        .find(|file| file.path == "b.txt")
        .expect("b");
    assert!(
        matches!(b.status, PatchStatus::Conflict(_)),
        "b status: {:?}",
        b.status
    );
    assert_eq!(diff.conflict_count(), 1);

    let error = diff
        .apply_all(workspace)
        .expect_err("whole apply must be blocked");
    assert!(error.contains("conflict"), "error: {error}");
    assert_eq!(fixture.read("a.txt"), "a-old\n", "no file may be written");
    assert_eq!(fixture.read("b.txt"), "b-extra\n");

    // Per-file apply of the non-conflicting file still works.
    diff.apply_path(workspace, "a.txt").expect("per-file apply");
    assert_eq!(fixture.read("a.txt"), "a-new\n");
    assert_eq!(fixture.read("b.txt"), "b-extra\n");
}
