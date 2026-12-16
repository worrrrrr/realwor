//! Explorer (right side panel) and the Files tab: a lazy workspace tree backed
//! by `realwor_tools::ListDirTool`.

use egui::{Align, Layout, RichText, Ui};

use crate::state::{AppState, UiAction};
use crate::theme;
use crate::widgets;
use crate::workspace::FileTreeState;

/// Right-hand Explorer panel.
pub fn panel_ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let workspace_name = state
        .workspace
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| state.workspace.display().to_string());

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Explorer")
                .size(13.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(egui::Button::new(RichText::new("Refresh").size(11.0)).small())
                .on_hover_text("Reload the tree with realwor-tools list_dir")
                .clicked()
            {
                actions.push(UiAction::RefreshExplorer);
            }
            if ui
                .add(egui::Button::new(RichText::new("Collapse").size(11.0)).small())
                .on_hover_text("Collapse all directories")
                .clicked()
            {
                actions.push(UiAction::CollapseExplorer);
            }
        });
    });
    ui.label(
        RichText::new(format!(
            "{} · {}",
            workspace_name,
            state.workspace.display()
        ))
        .size(10.5)
        .color(theme::FAINT),
    );
    widgets::hline(ui);

    egui::ScrollArea::both()
        .id_salt("rw_explorer_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            tree_contents(ui, state, actions);
        });
}

/// The Files tab (same tree, more room and extra explanation).
pub fn files_tab_ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    crate::panels::tab_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Workspace files").size(14.0).strong());
            widgets::badge(
                ui,
                format!("{} root entries", state.explorer.root_count()),
                theme::MUTED,
                theme::SURFACE,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Refresh").clicked() {
                    actions.push(UiAction::RefreshExplorer);
                }
                if ui.button("Collapse all").clicked() {
                    actions.push(UiAction::CollapseExplorer);
                }
            });
        });
        widgets::hint(
            ui,
            "Listings come from the realwor-tools list_dir tool (workspace-confined). Click a file to open an editor tab.",
        );
    });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("rw_files_tab_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    tree_contents(ui, state, actions);
                });
        });
}

fn tree_contents(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let workspace = state.workspace.clone();
    let explorer = &state.explorer;
    if let Some(error) = explorer.error(crate::workspace::ROOT_KEY) {
        ui.label(
            RichText::new(format!("Could not list the workspace root: {error}"))
                .size(11.5)
                .color(theme::DANGER),
        );
        return;
    }
    if explorer.entries(crate::workspace::ROOT_KEY).is_empty() {
        widgets::hint(ui, "The workspace root is empty.");
        return;
    }
    render_dir(ui, explorer, crate::workspace::ROOT_KEY, 0, actions);
    if explorer.truncated {
        widgets::hint(
            ui,
            "list_dir reported truncation; not every entry is shown.",
        );
    }
    ui.add_space(8.0);
    widgets::hint(
        ui,
        format!(
            "Root: {}. Double-check edits in the editor tab; saves go through write_file.",
            workspace.display()
        ),
    );
}

fn render_dir(
    ui: &mut Ui,
    explorer: &FileTreeState,
    dir: &str,
    depth: usize,
    actions: &mut Vec<UiAction>,
) {
    if depth > 24 {
        widgets::hint(
            ui,
            "Directory nesting deeper than 24 levels is not rendered.",
        );
        return;
    }
    for entry in explorer.entries(dir) {
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 12.0 + 2.0);
            if entry.is_dir {
                let expanded = explorer.expanded.contains(&entry.path);
                let arrow = if expanded { "▾" } else { "▸" };
                let label = format!("{arrow} {}", entry.name);
                let button =
                    egui::Button::new(RichText::new(label).size(12.0).color(if expanded {
                        theme::TEXT
                    } else {
                        theme::MUTED
                    }))
                    .frame(false);
                if ui
                    .add(button)
                    .on_hover_text(format!("Toggle directory {}", entry.path))
                    .clicked()
                {
                    actions.push(UiAction::ToggleDir(entry.path.clone()));
                }
            } else {
                let marker = if entry.is_link { "@" } else { "·" };
                let label = format!("{marker} {}", entry.name);
                let button =
                    egui::Button::new(RichText::new(label).size(12.0).color(if entry.is_link {
                        theme::FAINT
                    } else {
                        theme::TEXT
                    }))
                    .frame(false);
                if ui
                    .add(button)
                    .on_hover_text(format!("Open {} in an editor tab", entry.path))
                    .clicked()
                {
                    actions.push(UiAction::OpenEditor(entry.path.clone()));
                }
            }
        });
        if entry.is_dir && explorer.expanded.contains(&entry.path) {
            if let Some(error) = explorer.error(&entry.path) {
                ui.horizontal(|ui| {
                    ui.add_space(depth as f32 * 12.0 + 18.0);
                    ui.label(
                        RichText::new(format!("list_dir error: {error}"))
                            .size(11.0)
                            .color(theme::DANGER),
                    );
                });
            }
            render_dir(ui, explorer, &entry.path, depth + 1, actions);
        }
    }
}
