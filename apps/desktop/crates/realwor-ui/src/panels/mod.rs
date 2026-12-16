//! egui panels that make up the Realwor desktop shell.
//!
//! Panels never mutate sessions, settings or buffers through commands
//! directly; they record [`UiAction`]s which `RealworApp` applies after layout.
//! Free-form inputs (composer drafts, settings fields, editor text, browser
//! HTML, terminal command) are edited in place.

pub mod browser;
pub mod chat;
pub mod diff;
pub mod editor;
pub mod explorer;
pub mod plugins;
pub mod settings;
pub mod sidebar;
pub mod terminal;
pub mod updates;

use egui::{Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui};

use crate::provider::permission_mode_short;
use crate::state::{AppState, TabKind, UiAction};
use crate::theme;
use crate::widgets;
use realwor_agent_core::{PermissionTarget, UserPermissionChoice};

/// Top application bar: identity, workspace, provider / permission chips and
/// quick access to settings.
pub fn top_bar(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    Frame::new()
        .fill(theme::PANEL_ALT)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::state::APP_NAME)
                        .size(16.0)
                        .strong()
                        .color(theme::TEXT),
                );
                widgets::badge(ui, "DESKTOP", theme::ACCENT, theme::ACCENT_SOFT);
                ui.label(
                    RichText::new("native egui + wgpu shell")
                        .size(11.0)
                        .color(theme::FAINT),
                );
                ui.separator();
                let workspace_name = state
                    .workspace
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| state.workspace.display().to_string());
                ui.label(RichText::new("Workspace").size(11.0).color(theme::MUTED));
                ui.add(
                    Label::new(
                        RichText::new(workspace_name)
                            .size(12.0)
                            .strong()
                            .color(theme::TEXT),
                    )
                    .selectable(false),
                )
                .on_hover_text(state.workspace.display().to_string());

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Provider settings").clicked() {
                        actions.push(UiAction::OpenTab(TabKind::Settings));
                    }
                    widgets::badge(
                        ui,
                        format!(
                            "perm: {}",
                            permission_mode_short(state.settings.permission_mode)
                        ),
                        theme::MUTED,
                        theme::SURFACE,
                    );
                    let running = state.running_session_count();
                    if running > 0 {
                        widgets::badge(
                            ui,
                            format!("{running} run(s) active"),
                            theme::ACCENT,
                            theme::ACCENT_SOFT,
                        );
                    }
                    widgets::badge(
                        ui,
                        format!(
                            "{} · {}",
                            state.settings.kind.short_label(),
                            state.settings.model().trim()
                        ),
                        theme::ACCENT,
                        theme::ACCENT_SOFT,
                    );
                });
            });
        });
}

/// Bottom status bar with the latest message and in-flight indicators.
pub fn status_bar(ui: &mut Ui, state: &mut AppState, _actions: &mut Vec<UiAction>) {
    Frame::new()
        .fill(theme::PANEL_ALT)
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let color = widgets::status_color(state.status.kind);
                ui.label(RichText::new("●").size(10.0).color(color));
                ui.add(
                    Label::new(RichText::new(&state.status.text).size(11.5).color(color))
                        .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} session(s) · {} tab(s) · {}",
                            state.sessions.len(),
                            state.tabs.len(),
                            state.persistence_label()
                        ))
                        .size(11.0)
                        .color(theme::FAINT),
                    );
                    let approvals = state.approval_count();
                    if approvals > 0 {
                        widgets::badge(
                            ui,
                            format!("{approvals} approval(s) pending"),
                            theme::WARN,
                            theme::WARN_SOFT,
                        );
                    }
                    if state.terminal.running {
                        widgets::badge(ui, "terminal running", theme::ACCENT, theme::ACCENT_SOFT);
                    }
                    if state.terminal_runtime.is_active() {
                        widgets::badge(
                            ui,
                            "PTY terminal active",
                            theme::ACCENT,
                            theme::ACCENT_SOFT,
                        );
                    }
                    if let Some(url) = &state.browser.fetching_url {
                        widgets::badge(
                            ui,
                            format!("fetching {url}"),
                            theme::ACCENT,
                            theme::ACCENT_SOFT,
                        );
                    }
                });
            });
        });
}

/// Tab strip with close buttons and the "+" new-tab menu.
pub fn tab_strip(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let response = Frame::new()
        .fill(theme::PANEL)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("rw_tab_strip_scroll")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mut activate: Option<crate::state::TabId> = None;
                        let mut close: Option<crate::state::TabId> = None;
                        let active_id = state.active_tab;
                        for tab in &state.tabs {
                            let active = active_id == Some(tab.id);
                            let selected = ui.selectable_label(
                                active,
                                RichText::new(&tab.title).size(12.0).strong(),
                            );
                            if selected.clicked() {
                                activate = Some(tab.id);
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×").size(12.0).color(theme::FAINT),
                                    )
                                    .frame(false)
                                    .small(),
                                )
                                .on_hover_text(format!("Close tab: {}", tab.title))
                                .clicked()
                            {
                                close = Some(tab.id);
                            }
                            ui.add_space(6.0);
                        }
                        if let Some(id) = activate {
                            actions.push(UiAction::ActivateTab(id));
                        }
                        if let Some(id) = close {
                            actions.push(UiAction::CloseTab(id));
                        }
                        ui.menu_button(RichText::new("+").size(15.0).strong(), |ui| {
                            ui.set_min_width(190.0);
                            widgets::section_label(ui, "Open a tab");
                            if ui.button("New chat session").clicked() {
                                actions.push(UiAction::NewSession);
                                ui.close();
                            }
                            if ui.button("Browser").clicked() {
                                actions.push(UiAction::OpenTab(TabKind::Browser));
                                ui.close();
                            }
                            if ui.button("Diff").clicked() {
                                actions.push(UiAction::OpenTab(TabKind::Diff));
                                ui.close();
                            }
                            if ui.button("Terminal").clicked() {
                                actions.push(UiAction::OpenTab(TabKind::Terminal));
                                ui.close();
                            }
                            if ui.button("File tree").clicked() {
                                actions.push(UiAction::OpenTab(TabKind::Files));
                                ui.close();
                            }
                            if ui.button("Settings").clicked() {
                                actions.push(UiAction::OpenTab(TabKind::Settings));
                                ui.close();
                            }
                            ui.separator();
                            widgets::hint(ui, "Editor tabs open from files in the Explorer panel.");
                        });
                    });
                });
        });
    let rect = response.response.rect;
    let painter = ui.painter();
    let rect = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 1.0),
        egui::pos2(rect.right(), rect.bottom()),
    );
    painter.rect_filled(rect, 0.0, theme::BORDER);
}

/// Shown in the central area when every tab was closed.
pub fn no_tabs(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    ui.vertical_centered(|ui| {
        ui.add_space(60.0);
        ui.label(
            RichText::new("No tabs are open")
                .size(18.0)
                .strong()
                .color(theme::TEXT),
        );
        widgets::hint(
            ui,
            "Open a chat tab for the selected session or one of the workspace panels.",
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Open chat").clicked() {
                if let Some(session) = state.active_session_id() {
                    actions.push(UiAction::OpenChat(session));
                }
            }
            if ui.button("Open browser").clicked() {
                actions.push(UiAction::OpenTab(TabKind::Browser));
            }
            if ui.button("Open terminal").clicked() {
                actions.push(UiAction::OpenTab(TabKind::Terminal));
            }
            if ui.button("Open diff").clicked() {
                actions.push(UiAction::OpenTab(TabKind::Diff));
            }
        });
    });
}

/// The approval dialog shown while the runtime is blocked on
/// `ApprovalHandler::approve`.
pub fn approval_modal(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let Some(pending) = state.pending_approval.as_ref() else {
        return;
    };
    let request = pending.request.clone();
    let session_title = state
        .session(&pending.session_id)
        .map(|session| session.title.clone())
        .unwrap_or_else(|| "session".to_owned());
    let run_id = pending.run_id.clone();
    let queued_others = state.approval_count().saturating_sub(1);
    let mut choice: Option<UserPermissionChoice> = None;
    let mut cancel = false;

    egui::Modal::new(egui::Id::unique("rw_approval_modal")).show(ui.ctx(), |ui| {
        ui.set_width(500.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Permission required")
                    .size(16.0)
                    .strong()
                    .color(theme::WARN),
            );
            widgets::badge(ui, "runtime paused", theme::WARN, theme::WARN_SOFT);
        });
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(format!(
                    "The agent run in session \"{session_title}\" is blocked inside the realwor-runtime permission gate until you answer."
                ))
                .size(12.0)
                .color(theme::MUTED),
            )
            .wrap(),
        );
        if queued_others > 0 {
            widgets::hint(
                ui,
                format!(
                    "{queued_others} other approval request(s) from parallel runs are queued behind this dialog (oldest first)."
                ),
            );
        }
        ui.add_space(8.0);
        widgets::card().show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::badge(
                    ui,
                    request.capability.to_string(),
                    theme::WARN,
                    theme::WARN_SOFT,
                );
                if let Some(tool) = &request.tool_name {
                    widgets::badge(
                        ui,
                        format!("tool: {tool}"),
                        theme::ACCENT,
                        theme::ACCENT_SOFT,
                    );
                }
                ui.label(RichText::new(run_id.as_str()).size(10.5).color(theme::FAINT));
            });
            ui.add_space(4.0);
            match &request.target {
                PermissionTarget::Path { path } => {
                    widgets::key_value(ui, "Target path", &path.display().to_string());
                }
                PermissionTarget::Command { program, args, cwd } => {
                    widgets::key_value(ui, "Program", program);
                    if !args.is_empty() {
                        widgets::key_value(ui, "Arguments", &args.join(" "));
                    }
                    widgets::key_value(ui, "Working directory", &cwd.display().to_string());
                }
            }
            if let Some(reason) = &request.reason {
                widgets::key_value(ui, "Reason", reason);
            }
            if let Some(tool_call_id) = &request.tool_call_id {
                widgets::key_value(ui, "Tool call", tool_call_id.as_str());
            }
        });
        ui.add_space(6.0);
        ui.add(
            Label::new(
                RichText::new(
                    "Allow always remembers an allow rule for this exact path or command prefix for later runs in this app session. It never overrides the permission mode ceiling or a deny rule.",
                )
                .size(11.0)
                .color(theme::FAINT),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("Deny").clicked() {
                choice = Some(UserPermissionChoice::Deny);
            }
            if ui.button("Allow once").clicked() {
                choice = Some(UserPermissionChoice::AllowOnce);
            }
            if ui.button("Allow always").clicked() {
                choice = Some(UserPermissionChoice::AllowAlways);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Cancel run").clicked() {
                    cancel = true;
                }
            });
        });
        ui.add_space(4.0);
        widgets::hint(
            ui,
            "Nothing is sent to the provider while this dialog is open; the worker thread waits on your answer.",
        );
    });

    if cancel {
        if let Some(session_id) = state
            .pending_approval
            .as_ref()
            .map(|pending| pending.session_id.clone())
        {
            actions.push(UiAction::CancelRun(session_id));
        }
    } else if let Some(choice) = choice {
        actions.push(UiAction::ResolveApproval(choice));
    }
}

/// Thin card frame used by in-tab headers.
pub(crate) fn tab_header_frame() -> Frame {
    Frame::new()
        .fill(theme::PANEL)
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0, theme::BORDER))
}

/// Thin footer frame used by in-tab notes.
pub(crate) fn tab_footer_frame() -> Frame {
    Frame::new()
        .fill(theme::PANEL_ALT)
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0, theme::BORDER))
}

/// Rounded dark box used for inputs inside panel headers.
pub(crate) fn input_frame() -> Frame {
    Frame::new()
        .fill(theme::INPUT_BG)
        .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(5))
}
