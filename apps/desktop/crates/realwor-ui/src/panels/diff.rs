//! Diff tab: real git diff review/apply/revert workflow.
//!
//! * The header chooses the diff source (`Working tree` = `git diff`,
//!   `Staged` = `git diff --staged`), filters by workspace-relative path and
//!   offers whole-diff Apply/Revert.
//! * Every file patch is rendered from the parsed `realwor-diff::FilePatch`
//!   with per-hunk line numbers, added/removed/context colours and comment
//!   markers.
//! * Clicking a line number starts a comment anchored to that file, diff side
//!   and line; "Comment file" anchors at line 0. Comments can be edited,
//!   resolved and deleted, and are stored in `realwor_diff::ReviewSet` for the
//!   session.
//! * Apply/Revert buttons only act on workspace state validated by SHA-256
//!   base/result hashes; conflicts show the reason and offer no write.
//! * Reverted patches are retained in the review list so they can be applied
//!   again after the refreshed `git diff` stops listing them.

use std::collections::BTreeSet;

use egui::{Align, Color32, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui};
use realwor_diff::{DiffLine, DiffSide};

use crate::diff_review::{
    side_label, CommentTarget, DiffScope, DiffState, PatchStatus, ReviewedFile,
};
use crate::state::{AppState, UiAction};
use crate::theme;
use crate::widgets;

/// Draw the Diff tab.
pub fn ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    egui::Panel::top("rw_diff_header")
        .frame(crate::panels::tab_header_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Diff").size(14.0).strong().color(theme::TEXT));
                widgets::badge(
                    ui,
                    format!("git diff · {}", state.diff.scope.label()),
                    theme::ACCENT,
                    theme::ACCENT_SOFT,
                );
                let files = state.diff.files.len();
                let retained = state.diff.retained.len();
                if files + retained > 0 {
                    widgets::badge(
                        ui,
                        format!("{files} file(s)"),
                        theme::MUTED,
                        theme::SURFACE,
                    );
                }
                if retained > 0 {
                    widgets::badge(
                        ui,
                        format!("{retained} retained"),
                        theme::WARN,
                        theme::WARN_SOFT,
                    );
                }
                let unresolved = state.diff.unresolved_comment_count();
                let total_comments = state.diff.comment_count();
                if total_comments > 0 {
                    widgets::badge(
                        ui,
                        format!("{unresolved} unresolved / {total_comments} comment(s)"),
                        if unresolved > 0 {
                            theme::WARN
                        } else {
                            theme::SUCCESS
                        },
                        if unresolved > 0 {
                            theme::WARN_SOFT
                        } else {
                            theme::SUCCESS_SOFT
                        },
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("Refresh diff"))
                        .on_hover_text(
                            "Run git diff (or git diff --staged) for the workspace, parse it with realwor-diff and re-check every file against its SHA-256 base/result hash",
                        )
                        .clicked()
                    {
                        actions.push(UiAction::DiffRefresh);
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Source").size(11.0).color(theme::MUTED));
                for scope in [DiffScope::WorkingTree, DiffScope::Staged] {
                    if ui
                        .selectable_label(state.diff.scope == scope, scope.label())
                        .on_hover_text(match scope {
                            DiffScope::WorkingTree => "git diff (index → working tree)",
                            DiffScope::Staged => "git diff --staged (HEAD → index)",
                        })
                        .clicked()
                    {
                        actions.push(UiAction::DiffSetScope(scope));
                    }
                }
                ui.separator();
                let label = ui.label(RichText::new("Path filter").size(11.5).color(theme::MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut state.diff.path_filter)
                        .hint_text("optional workspace-relative path, e.g. src/lib.rs")
                        .desired_width(260.0)
                        .font(egui::TextStyle::Monospace),
                )
                .labelled_by(label.id);
                ui.separator();
                let applicable = state.diff.applicable_count();
                if ui
                    .add_enabled(
                        applicable > 0,
                        egui::Button::new(format!("Apply all ({applicable})")),
                    )
                    .on_hover_text(
                        "Preflight every applicable file (SHA-256 base hash + context), then write all results atomically",
                    )
                    .clicked()
                {
                    actions.push(UiAction::DiffApply { path: None });
                }
                let applied = state.diff.applied_count();
                if ui
                    .add_enabled(applied > 0, egui::Button::new(format!("Revert all ({applied})")))
                    .on_hover_text(
                        "Preflight every applied file (SHA-256 result hash + reverse context), then restore all bases atomically",
                    )
                    .clicked()
                {
                    actions.push(UiAction::DiffRevert { path: None });
                }
            });
            if let Some(status) = &state.diff.status {
                let color = if state.diff.is_error {
                    theme::DANGER
                } else {
                    theme::MUTED
                };
                ui.add(
                    Label::new(RichText::new(status).size(11.0).color(color))
                        .wrap()
                        .selectable(false),
                );
            } else {
                widgets::hint(
                    ui,
                    "Press Refresh diff to read git diff and parse it into reviewable file patches.",
                );
            }
        });

    egui::Panel::bottom("rw_diff_footer")
        .frame(crate::panels::tab_footer_frame())
        .show(ui, |ui| {
            widgets::hint(
                ui,
                "Apply/Revert validate the file's SHA-256 against the patch base/result hash, check hunk context, write via write_file (temp file + rename, workspace-confined) and refresh the diff. Deleted files are removed only after the confined path check. A working-tree diff already contains its result in the workspace, so Revert is the primary action there and the reverted patch is retained for re-apply; a staged diff can be applied while the working tree is still at its base. Comments persist for this session (not saved to the store). Click a line number to anchor a comment on that diff side.",
            );
        });

    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::CODE_BG))
        .show(ui, |ui| {
            let diff = &mut state.diff;
            if !diff.loaded {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("No diff loaded yet")
                            .size(15.0)
                            .strong()
                            .color(theme::MUTED),
                    );
                    widgets::hint(
                        ui,
                        "Click \"Refresh diff\" to fetch git diff for the current workspace and parse it into file patches.",
                    );
                });
                return;
            }

            let empty = diff.files.is_empty() && diff.retained.is_empty();
            if empty {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let message = diff
                        .status
                        .clone()
                        .unwrap_or_else(|| "No changes to review.".to_owned());
                    let color = if diff.is_error {
                        theme::DANGER
                    } else {
                        theme::MUTED
                    };
                    ui.add(
                        Label::new(RichText::new(message).size(13.0).color(color))
                            .wrap()
                            .selectable(false),
                    );
                    widgets::hint(
                        ui,
                        "Switch the source between working tree and staged, or change the path filter, then refresh. Review comments stay in the list below.",
                    );
                });
                ui.add_space(12.0);
            }

            if empty && diff.comment_count() == 0 && diff.comment_target.is_none() {
                return;
            }

            egui::ScrollArea::both()
                .id_salt("rw_diff_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    render_review_content(ui, diff, actions);
                });
        });
}

/// Render every reviewed file, retained patch and review comment.
fn render_review_content(ui: &mut Ui, diff: &mut DiffState, actions: &mut Vec<UiAction>) {
    let mut rendered_comment_ids: BTreeSet<u64> = BTreeSet::new();
    let mut target_rendered = false;

    if !diff.files.is_empty() {
        let count = diff.files.len();
        widgets::section_label(ui, &format!("Changed files ({count})"));
        for index in 0..count {
            render_file_card(
                ui,
                diff,
                false,
                index,
                actions,
                &mut rendered_comment_ids,
                &mut target_rendered,
            );
            ui.add_space(6.0);
        }
    }

    if !diff.retained.is_empty() {
        let count = diff.retained.len();
        widgets::section_label(
            ui,
            &format!("Reverted locally · retained for re-apply ({count})"),
        );
        widgets::hint(
            ui,
            "These patches were reverted from the workspace in this session. They stay here after a refresh so they can be applied again.",
        );
        for index in 0..count {
            render_file_card(
                ui,
                diff,
                true,
                index,
                actions,
                &mut rendered_comment_ids,
                &mut target_rendered,
            );
            ui.add_space(6.0);
        }
    }

    // Comments whose anchors are not part of the current diff (after a
    // revert/refresh, or comments loaded from another scope) remain reachable.
    let DiffState {
        reviews,
        comment_draft,
        comment_target,
        editing_comment,
        editing_text,
        ..
    } = diff;
    let orphans: Vec<realwor_diff::ReviewComment> = reviews
        .comments
        .iter()
        .filter(|comment| !rendered_comment_ids.contains(&comment.id))
        .cloned()
        .collect();
    if !orphans.is_empty() {
        widgets::section_label(ui, &format!("Other review comments ({})", orphans.len()));
        widgets::hint(
            ui,
            "Anchors not present in the current diff; comments remain in the session review set.",
        );
        for comment in &orphans {
            render_comment(ui, comment, editing_comment, editing_text, actions);
        }
    }
    if let Some(target) = comment_target.clone() {
        if !target_rendered {
            widgets::hint(
                ui,
                format!(
                    "Draft anchor {} · {} line {} is not in the current diff; it can still be added.",
                    target.path,
                    side_label(target.side),
                    target.line
                ),
            );
            render_composer(ui, &target, comment_draft, comment_target, actions);
        }
    }
}

/// Render one file review card (header, comments, hunks).
fn render_file_card(
    ui: &mut Ui,
    diff: &mut DiffState,
    retained: bool,
    index: usize,
    actions: &mut Vec<UiAction>,
    rendered_comment_ids: &mut BTreeSet<u64>,
    target_rendered: &mut bool,
) {
    let DiffState {
        files,
        retained: retained_files,
        reviews,
        comment_draft,
        comment_target,
        editing_comment,
        editing_text,
        expanded,
        collapsed,
        expand_all,
        ..
    } = diff;
    let file: &ReviewedFile = if retained {
        &retained_files[index]
    } else {
        &files[index]
    };
    let path = file.path.clone();
    let show_hunks = if collapsed.contains(&file.path) {
        false
    } else if expanded.contains(&file.path) {
        true
    } else {
        *expand_all
    };

    Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (status_label, status_fg, status_bg) = match &file.status {
                    PatchStatus::NotApplied => {
                        ("ready to apply", theme::ACCENT, theme::ACCENT_SOFT)
                    }
                    PatchStatus::Applied => {
                        ("applied in workspace", theme::SUCCESS, theme::SUCCESS_SOFT)
                    }
                    PatchStatus::Conflict(_) => ("conflict", theme::DANGER, theme::DANGER_SOFT),
                };
                widgets::badge(ui, status_label, status_fg, status_bg);
                widgets::badge(ui, file.kind.label(), theme::MUTED, theme::SURFACE);
                if file.retained {
                    widgets::badge(ui, "retained", theme::WARN, theme::WARN_SOFT);
                }
                ui.add(
                    Label::new(
                        RichText::new(&path)
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(theme::TEXT),
                    )
                    .selectable(true),
                )
                .on_hover_text(format!(
                    "{} · base SHA-256 {} → result SHA-256 {}",
                    path,
                    file.patch.old_hash.as_deref().unwrap_or("(unknown)"),
                    file.patch.new_hash.as_deref().unwrap_or("(unknown)")
                ));
                if file.additions > 0 || file.deletions > 0 {
                    ui.label(
                        RichText::new(format!("+{} −{}", file.additions, file.deletions))
                            .monospace()
                            .size(10.5)
                            .color(theme::MUTED),
                    );
                }
                let file_comments = reviews
                    .comments
                    .iter()
                    .filter(|comment| comment.path == path)
                    .count();
                if file_comments > 0 {
                    widgets::badge(
                        ui,
                        format!("● {file_comments}"),
                        theme::ACCENT,
                        theme::ACCENT_SOFT,
                    );
                }
                if ui
                    .add(egui::Button::new(if show_hunks {
                        "Hide lines"
                    } else {
                        "Show lines"
                    })
                    .small())
                    .on_hover_text("Show or hide the hunks of this file")
                    .clicked()
                {
                    if show_hunks {
                        expanded.remove(&path);
                        collapsed.insert(path.clone());
                    } else {
                        collapsed.remove(&path);
                        expanded.insert(path.clone());
                    }
                }
                if ui
                    .add(egui::Button::new("Comment file").small())
                    .on_hover_text("Add a file-level review comment (anchored at line 0)")
                    .clicked()
                {
                    set_target(comment_target, comment_draft, &path, DiffSide::New, 0);
                }
                match &file.status {
                    PatchStatus::NotApplied => {
                        if ui
                            .add(egui::Button::new("Apply file").small())
                            .on_hover_text(
                                "Validate the SHA-256 base hash and hunk context, then write the result atomically",
                            )
                            .clicked()
                        {
                            actions.push(UiAction::DiffApply {
                                path: Some(path.clone()),
                            });
                        }
                    }
                    PatchStatus::Applied => {
                        if ui
                            .add(egui::Button::new("Revert file").small())
                            .on_hover_text(
                                "Validate the SHA-256 result hash and reverse context, then restore the base atomically; the patch is retained for re-apply",
                            )
                            .clicked()
                        {
                            actions.push(UiAction::DiffRevert {
                                path: Some(path.clone()),
                            });
                        }
                    }
                    PatchStatus::Conflict(_) => {}
                }
                if file.retained
                    && ui
                        .add(egui::Button::new("Forget").small())
                        .on_hover_text(
                            "Remove this retained patch from the review list without touching the workspace",
                        )
                        .clicked()
                {
                    actions.push(UiAction::DiffForget(path.clone()));
                }
            });

            if let PatchStatus::Conflict(message) = &file.status {
                ui.add_space(2.0);
                ui.add(
                    Label::new(RichText::new(message).size(11.0).color(theme::DANGER))
                        .wrap()
                        .selectable(false),
                );
            }
            if let (Some(old), Some(new)) = (&file.patch.old_hash, &file.patch.new_hash) {
                ui.add(
                    Label::new(
                        RichText::new(format!(
                            "SHA-256  base {}  →  result {}",
                            short_hash(old),
                            short_hash(new)
                        ))
                        .monospace()
                        .size(9.5)
                        .color(theme::FAINT),
                    )
                    .selectable(false),
                );
            }

            // File-level comments (line 0).
            let file_comments: Vec<realwor_diff::ReviewComment> = reviews
                .comments
                .iter()
                .filter(|comment| comment.path == path && comment.line == 0)
                .cloned()
                .collect();
            for comment in &file_comments {
                rendered_comment_ids.insert(comment.id);
                render_comment(ui, comment, editing_comment, editing_text, actions);
            }
            if let Some(target) = comment_target.clone() {
                if target.path == path && target.line == 0 {
                    *target_rendered = true;
                    render_composer(ui, &target, comment_draft, comment_target, actions);
                }
            }

            // Hunks (collapsed per file for large diffs; line display bounded).
            if show_hunks {
                let mut lines_shown = 0usize;
                let mut truncated = false;
                for (hunk_index, hunk) in file.patch.hunks.iter().enumerate() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Hunk {}  @@ -{},{} +{},{} @@",
                            hunk_index + 1,
                            hunk.old_start,
                            hunk.old_len,
                            hunk.new_start,
                            hunk.new_len
                        ))
                        .monospace()
                        .size(10.5)
                        .color(theme::HUNK_FG),
                    );
                });
                let mut old_line = hunk.old_start;
                let mut new_line = hunk.new_start;
                for line in &hunk.lines {
                    if lines_shown >= MAX_RENDERED_LINES_PER_FILE {
                        truncated = true;
                        break;
                    }
                    lines_shown += 1;
                    let (old_no, new_no, marker, text, fg, bg): (
                        Option<u32>,
                        Option<u32>,
                        &str,
                        &str,
                        Color32,
                        Option<Color32>,
                    ) = match line {
                        DiffLine::Context(text) => {
                            let old = old_line as u32;
                            let new = new_line as u32;
                            old_line += 1;
                            new_line += 1;
                            (
                                Some(old),
                                Some(new),
                                " ",
                                text.as_str(),
                                theme::MUTED,
                                None,
                            )
                        }
                        DiffLine::Removed(text) => {
                            let old = old_line as u32;
                            old_line += 1;
                            (
                                Some(old),
                                None,
                                "-",
                                text.as_str(),
                                theme::DANGER,
                                Some(theme::REMOVED_BG),
                            )
                        }
                        DiffLine::Added(text) => {
                            let new = new_line as u32;
                            new_line += 1;
                            (
                                None,
                                Some(new),
                                "+",
                                text.as_str(),
                                theme::SUCCESS,
                                Some(theme::ADDED_BG),
                            )
                        }
                    };
                    let line_comment_total = reviews
                        .comments
                        .iter()
                        .filter(|comment| {
                            comment.path == path
                                && comment.line != 0
                                && ((comment.side == DiffSide::Old
                                    && Some(comment.line) == old_no)
                                    || (comment.side == DiffSide::New
                                        && Some(comment.line) == new_no))
                        })
                        .count();
                    let old_has_comment = reviews.comments.iter().any(|comment| {
                        comment.path == path
                            && comment.side == DiffSide::Old
                            && Some(comment.line) == old_no
                    });
                    let new_has_comment = reviews.comments.iter().any(|comment| {
                        comment.path == path
                            && comment.side == DiffSide::New
                            && Some(comment.line) == new_no
                    });
                    let mut clicked: Option<(DiffSide, u32)> = None;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        match old_no {
                            Some(number) => {
                                let response = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{number:>4}"))
                                                .monospace()
                                                .size(10.5)
                                                .color(if old_has_comment {
                                                    theme::ACCENT
                                                } else {
                                                    theme::FAINT
                                                }),
                                        )
                                        .frame(false)
                                        .small(),
                                    )
                                    .on_hover_text(format!("Comment on old line {number}"));
                                if response.clicked() {
                                    clicked = Some((DiffSide::Old, number));
                                }
                            }
                            None => {
                                ui.add(
                                    Label::new(
                                        RichText::new("    ")
                                            .monospace()
                                            .size(10.5)
                                            .color(theme::FAINT),
                                    )
                                    .selectable(false),
                                );
                            }
                        }
                        match new_no {
                            Some(number) => {
                                let response = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{number:>4}"))
                                                .monospace()
                                                .size(10.5)
                                                .color(if new_has_comment {
                                                    theme::ACCENT
                                                } else {
                                                    theme::FAINT
                                                }),
                                        )
                                        .frame(false)
                                        .small(),
                                    )
                                    .on_hover_text(format!("Comment on new line {number}"));
                                if response.clicked() {
                                    clicked = Some((DiffSide::New, number));
                                }
                            }
                            None => {
                                ui.add(
                                    Label::new(
                                        RichText::new("    ")
                                            .monospace()
                                            .size(10.5)
                                            .color(theme::FAINT),
                                    )
                                    .selectable(false),
                                );
                            }
                        }
                        ui.add(
                            Label::new(RichText::new(marker).monospace().size(11.5).color(fg))
                                .selectable(false),
                        );
                        let mut rich = RichText::new(if text.is_empty() { " " } else { text })
                            .monospace()
                            .size(11.5)
                            .color(fg);
                        if let Some(background) = bg {
                            rich = rich.background_color(background);
                        }
                        ui.add(
                            Label::new(rich)
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .selectable(true),
                        );
                        if line_comment_total > 0 {
                            widgets::badge(
                                ui,
                                format!("● {line_comment_total}"),
                                theme::ACCENT,
                                theme::ACCENT_SOFT,
                            );
                        }
                    });
                    if let Some((side, number)) = clicked {
                        set_target(comment_target, comment_draft, &path, side, number);
                    }

                    // Inline comments anchored to this row (old and/or new side).
                    let row_comments: Vec<realwor_diff::ReviewComment> = reviews
                        .comments
                        .iter()
                        .filter(|comment| {
                            comment.path == path
                                && comment.line != 0
                                && ((comment.side == DiffSide::Old
                                    && Some(comment.line) == old_no)
                                    || (comment.side == DiffSide::New
                                        && Some(comment.line) == new_no))
                        })
                        .cloned()
                        .collect();
                    for comment in &row_comments {
                        rendered_comment_ids.insert(comment.id);
                        render_comment(ui, comment, editing_comment, editing_text, actions);
                    }
                    if let Some(target) = comment_target.clone() {
                        let matches_row = target.path == path
                            && target.line != 0
                            && ((target.side == DiffSide::Old && Some(target.line) == old_no)
                                || (target.side == DiffSide::New && Some(target.line) == new_no));
                        if matches_row {
                            *target_rendered = true;
                            render_composer(ui, &target, comment_draft, comment_target, actions);
                        }
                    }
                }
                if truncated {
                    break;
                }
                }
                if truncated {
                    widgets::hint(
                        ui,
                        format!(
                            "Display truncated: showing the first {MAX_RENDERED_LINES_PER_FILE} diff lines of this file. Use the path filter to focus the diff."
                        ),
                    );
                }
            } else {
                widgets::hint(
                    ui,
                    format!(
                        "{} hunk(s) hidden — click Show lines to review them (line comments still live in the list below).",
                        file.patch.hunks.len()
                    ),
                );
            }
        });
}

/// Maximum number of diff lines rendered for one expanded file.
const MAX_RENDERED_LINES_PER_FILE: usize = 2000;

fn short_hash(hash: &str) -> &str {
    let end = hash.len().min(12);
    &hash[..end]
}

fn set_target(
    target: &mut Option<CommentTarget>,
    draft: &mut String,
    path: &str,
    side: DiffSide,
    line: u32,
) {
    let same = target
        .as_ref()
        .map(|existing| existing.path == path && existing.side == side && existing.line == line)
        .unwrap_or(false);
    if !same {
        draft.clear();
    }
    *target = Some(CommentTarget {
        path: path.to_owned(),
        side,
        line,
    });
}

fn render_comment(
    ui: &mut Ui,
    comment: &realwor_diff::ReviewComment,
    editing_comment: &mut Option<u64>,
    editing_text: &mut String,
    actions: &mut Vec<UiAction>,
) {
    let is_editing = *editing_comment == Some(comment.id);
    Frame::new()
        .fill(theme::TOOL_CARD)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                widgets::badge(
                    ui,
                    if comment.resolved { "resolved" } else { "open" },
                    if comment.resolved {
                        theme::FAINT
                    } else {
                        theme::WARN
                    },
                    if comment.resolved {
                        theme::SURFACE
                    } else {
                        theme::WARN_SOFT
                    },
                );
                let anchor = if comment.line == 0 {
                    "file-level".to_owned()
                } else {
                    format!("{} line {}", side_label(comment.side), comment.line)
                };
                ui.label(
                    RichText::new(format!("#{} · {} · {anchor}", comment.id, comment.path))
                        .size(10.5)
                        .color(theme::FAINT),
                );
                if !is_editing {
                    if ui.add(egui::Button::new("Edit").small()).clicked() {
                        *editing_comment = Some(comment.id);
                        *editing_text = comment.text.clone();
                    }
                    if !comment.resolved && ui.add(egui::Button::new("Resolve").small()).clicked() {
                        actions.push(UiAction::DiffResolveComment(comment.id));
                    }
                    if ui.add(egui::Button::new("Delete").small()).clicked() {
                        actions.push(UiAction::DiffDeleteComment(comment.id));
                    }
                }
            });
            if is_editing {
                ui.add(
                    egui::TextEdit::multiline(editing_text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        actions.push(UiAction::DiffEditComment {
                            id: comment.id,
                            text: editing_text.clone(),
                        });
                    }
                    if ui.button("Cancel").clicked() {
                        *editing_comment = None;
                        editing_text.clear();
                    }
                });
            } else {
                ui.add(
                    Label::new(RichText::new(&comment.text).size(11.5).color(
                        if comment.resolved {
                            theme::MUTED
                        } else {
                            theme::TEXT
                        },
                    ))
                    .wrap()
                    .selectable(true),
                );
            }
        });
}

fn render_composer(
    ui: &mut Ui,
    target: &CommentTarget,
    draft: &mut String,
    target_slot: &mut Option<CommentTarget>,
    actions: &mut Vec<UiAction>,
) {
    let anchor = if target.line == 0 {
        "file-level".to_owned()
    } else {
        format!("{} line {}", side_label(target.side), target.line)
    };
    Frame::new()
        .fill(theme::INPUT_BG)
        .stroke(Stroke::new(1.0, theme::ACCENT_SOFT))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("New review comment · {} · {anchor}", target.path))
                    .size(10.5)
                    .color(theme::ACCENT),
            );
            ui.add(
                egui::TextEdit::multiline(draft)
                    .hint_text("Write a comment for this anchor…")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            ui.horizontal(|ui| {
                if ui.button("Add comment").clicked() {
                    actions.push(UiAction::DiffAddComment {
                        path: target.path.clone(),
                        side: target.side,
                        line: target.line,
                        text: draft.clone(),
                    });
                }
                if ui.button("Cancel").clicked() {
                    *target_slot = None;
                    draft.clear();
                }
            });
        });
}
