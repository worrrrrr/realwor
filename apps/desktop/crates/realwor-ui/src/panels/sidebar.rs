//! Left sidebar: workspace picker, session list with "+ New session" and
//! history search, and a provider summary footer.

use egui::{Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Ui};

use crate::state::{AppState, SessionStatus, UiAction};
use crate::theme;
use crate::widgets;

/// Draw the sidebar.
pub fn ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    widgets::section_label(ui, "Workspace");
    let button_width = 52.0;
    let input_width = (ui.available_width() - button_width - 10.0).max(80.0);
    let mut open_clicked = false;
    ui.horizontal(|ui| {
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut state.workspace_input)
                    .hint_text("Project folder path")
                    .desired_width(input_width)
                    .font(egui::TextStyle::Small),
            )
            .on_hover_text("Workspace folder path (absolute path to a project folder)");
        if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            open_clicked = true;
        }
        if ui
            .add(egui::Button::new(RichText::new("Open").size(11.5)).small())
            .on_hover_text("Use this folder as the workspace root for tools and the explorer")
            .clicked()
        {
            open_clicked = true;
        }
    });
    if open_clicked {
        actions.push(UiAction::OpenWorkspace);
    }
    ui.add(
        Label::new(
            RichText::new(state.workspace.display().to_string())
                .size(10.5)
                .color(theme::FAINT),
        )
        .wrap()
        .selectable(true),
    );
    widgets::hint(
        ui,
        "Tool calls, the explorer, the editor and git diff are rooted here.",
    );

    ui.add_space(6.0);
    widgets::hline(ui);

    let mut new_clicked = false;
    ui.horizontal(|ui| {
        widgets::section_label(ui, "Sessions");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("+ New session").size(11.5).color(theme::TEXT))
                        .small(),
                )
                .on_hover_text("Create an empty session and open its chat tab")
                .clicked()
            {
                new_clicked = true;
            }
        });
    });
    if new_clicked {
        actions.push(UiAction::NewSession);
    }

    // History search over persisted messages (or the loaded transcripts in
    // in-memory mode). The store's search is a linear scan; no full-text index.
    ui.add(
        egui::TextEdit::singleline(&mut state.history_query)
            .hint_text("Search history…")
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Small),
    )
    .on_hover_text(
        "Case-insensitive search over stored messages and tool results (linear scan, newest first)",
    );
    let searching = !state.history_query.trim().is_empty();
    if searching {
        ui.add_space(2.0);
        widgets::hint(
            ui,
            format!(
                "{} hit(s) in stored history · click one to open its session",
                state.history_hits.len()
            ),
        );
    }

    let footer_height = 132.0;
    let list_height = (ui.available_height() - footer_height).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("rw_sessions_scroll")
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if searching {
                let mut select: Option<realwor_agent_core::SessionId> = None;
                if state.history_hits.is_empty() {
                    widgets::hint(ui, "No stored messages match this search.");
                }
                for hit in &state.history_hits {
                    let session_label = state
                        .session(&hit.session_id)
                        .map(|session| format!("{} · {}", session.short, session.title))
                        .unwrap_or_else(|| "session".to_owned());
                    Frame::new()
                        .fill(theme::PANEL)
                        .stroke(egui::Stroke::new(1.0, theme::BORDER))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let snippet = crate::state::message_preview(hit, 84);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(snippet).size(11.5).color(theme::TEXT),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Open the session containing this message")
                                .clicked()
                            {
                                select = Some(hit.session_id.clone());
                            }
                            ui.label(RichText::new(session_label).size(10.0).color(theme::FAINT));
                        });
                    ui.add_space(4.0);
                }
                if let Some(id) = select {
                    actions.push(UiAction::SelectSession(id));
                }
            } else {
                let mut select: Option<realwor_agent_core::SessionId> = None;
                let mut delete: Option<realwor_agent_core::SessionId> = None;
                let active_id = state.active_session_id();
                for session in &state.sessions {
                    let selected = active_id.as_ref() == Some(&session.id);
                    let fill = if selected {
                        theme::SURFACE
                    } else {
                        theme::PANEL
                    };
                    let stroke = if selected {
                        egui::Stroke::new(1.0, theme::BORDER_STRONG)
                    } else {
                        egui::Stroke::new(1.0, theme::PANEL)
                    };
                    Frame::new()
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (display_title, _) =
                                    widgets::truncate_chars(&session.title, 26);
                                let text_color = if selected { theme::TEXT } else { theme::MUTED };
                                let button = egui::Button::new(
                                    RichText::new(display_title)
                                        .size(12.5)
                                        .strong()
                                        .color(text_color),
                                )
                                .frame(false);
                                if ui
                                    .add(button)
                                    .on_hover_text(format!(
                                        "Open chat for session {}",
                                        session.short
                                    ))
                                    .clicked()
                                {
                                    select = Some(session.id.clone());
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×").size(11.5).color(theme::FAINT),
                                            )
                                            .frame(false)
                                            .small(),
                                        )
                                        .on_hover_text(format!(
                                            "Delete session {} and its stored history",
                                            session.short
                                        ))
                                        .clicked()
                                    {
                                        delete = Some(session.id.clone());
                                    }
                                    let (fg, bg) = widgets::session_status_colors(session.status);
                                    widgets::badge(ui, session.status.label(), fg, bg);
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} run(s) · {} token(s)",
                                        session.short,
                                        session.run_counter,
                                        session.usage.total_tokens()
                                    ))
                                    .size(10.5)
                                    .color(theme::FAINT),
                                );
                            });
                            if session.status == SessionStatus::Failed {
                                if let Some(error) = &session.last_error {
                                    let (line, _) = widgets::truncate_chars(error, 64);
                                    ui.add(
                                        Label::new(
                                            RichText::new(line).size(10.5).color(theme::DANGER),
                                        )
                                        .truncate(),
                                    );
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
                if let Some(id) = select {
                    actions.push(UiAction::SelectSession(id));
                }
                if let Some(id) = delete {
                    actions.push(UiAction::DeleteSession(id));
                }
            }
        });

    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            widgets::hline(ui);
            widgets::section_label(ui, "Provider");
            ui.label(
                RichText::new(state.settings.status_line())
                    .size(12.0)
                    .strong()
                    .color(theme::TEXT),
            );
            if state.settings.kind.is_mock() {
                widgets::hint(
                    ui,
                    "MockProvider: offline and scripted. No network calls are made; use Settings to configure a real provider.",
                );
            } else {
                widgets::hint(
                    ui,
                    "Runs call the configured provider adapter on a worker thread. API keys stay in memory.",
                );
            }
            if state.is_persistent() {
                widgets::hint(
                    ui,
                    "Sessions, history and settings persist in the data directory (redb + settings.json). API keys and remembered allow rules stay in memory.",
                );
            } else {
                widgets::hint(
                    ui,
                    "In-memory mode: sessions, history and settings are not written to disk.",
                );
            }
        });
    });
}
