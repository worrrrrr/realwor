//! Chat tab: session header, timeline of real runtime events, and the composer.

use egui::{Align, CornerRadius, Frame, Label, Layout, Margin, RichText, Stroke, Ui};

use crate::provider::{permission_mode_label, ProviderSettings};
use crate::state::{
    permission_choice_label, permission_decision_text, run_finished_label, AppState,
    PermissionView, SessionStatus, SessionView, TimelineItem, ToolCallView, UiAction,
};
use crate::theme;
use crate::widgets;
use realwor_agent_core::{RunStatus, SessionId};

/// Draw a chat tab for `session_id`.
pub fn ui(ui: &mut Ui, state: &mut AppState, session_id: &SessionId, actions: &mut Vec<UiAction>) {
    let Some(index) = state.session_index(session_id) else {
        ui.label("This session no longer exists.");
        return;
    };

    // -- header ----------------------------------------------------------
    egui::Panel::top(("rw_chat_header", session_id.as_str()))
        .frame(
            Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::symmetric(12, 7))
                .stroke(Stroke::new(1.0, theme::BORDER)),
        )
        .show(ui, |ui| {
            let session = &state.sessions[index];
            ui.horizontal(|ui| {
                let (title, _) = widgets::truncate_chars(&session.title, 48);
                ui.label(RichText::new(title).size(14.0).strong().color(theme::TEXT));
                widgets::badge(ui, session.short.as_str(), theme::MUTED, theme::SURFACE);
                let (fg, bg) = widgets::session_status_colors(session.status);
                widgets::badge(ui, session.status.label(), fg, bg);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} token(s) · {} message(s) in transcript",
                            session.usage.total_tokens(),
                            session.messages.len()
                        ))
                        .size(11.0)
                        .color(theme::FAINT),
                    );
                    if let Some(run) = &session.active_run {
                        ui.label(
                            RichText::new(run.run_id.as_str())
                                .size(10.5)
                                .color(theme::FAINT),
                        );
                    }
                });
            });
            if let Some(error) = &session.last_error {
                if session.status == SessionStatus::Failed {
                    let (line, _) = widgets::truncate_chars(error, 140);
                    ui.add(
                        Label::new(RichText::new(line).size(11.0).color(theme::DANGER)).truncate(),
                    );
                }
            }
        });

    // -- composer --------------------------------------------------------
    let provider_hint = if state.settings.kind.is_mock() {
        "MockProvider (offline, scripted). Try /list or /shell <command>.".to_owned()
    } else {
        format!(
            "Provider: {} · model {} (API key kept in memory)",
            state.settings.kind.label(),
            state.settings.model()
        )
    };
    let mut send_clicked = false;
    let mut cancel_clicked = false;
    egui::Panel::bottom(("rw_chat_composer", session_id.as_str()))
        .frame(
            Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::symmetric(12, 10))
                .stroke(Stroke::new(1.0, theme::BORDER)),
        )
        .show(ui, |ui| {
            let session = &mut state.sessions[index];
            let running = session.active_run.is_some();
            let can_send = !running && !session.draft.trim().is_empty();
            crate::panels::input_frame().show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut session.draft)
                        .hint_text("Message the agent…  (Ctrl+Enter to send)")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .frame(egui::Frame::NONE)
                        .font(egui::TextStyle::Monospace),
                )
                .on_hover_text("Message to the agent (Ctrl+Enter to send)");
            });
            if running {
                ui.label(
                    RichText::new(
                        "Run in progress — live events from the worker thread are appended to the timeline below. Cancel to stop cooperatively.",
                    )
                    .size(10.5)
                    .color(theme::FAINT),
                );
            }
            if ui.input(|input| input.modifiers.ctrl && input.key_pressed(egui::Key::Enter)) {
                if can_send {
                    send_clicked = true;
                }
            }
            ui.horizontal(|ui| {
                ui.add(
                    Label::new(RichText::new(provider_hint).size(11.0).color(theme::FAINT))
                        .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if running {
                        if ui.button("Cancel").on_hover_text("Cancel the run cooperatively").clicked() {
                            cancel_clicked = true;
                        }
                        ui.add_enabled(false, egui::Button::new("Send"));
                    } else {
                        if ui
                            .add_enabled(can_send, egui::Button::new("Send"))
                            .on_hover_text("Start a real agent run with the selected provider")
                            .clicked()
                        {
                            send_clicked = true;
                        }
                    }
                });
            });
        });
    if send_clicked {
        actions.push(UiAction::SendMessage(session_id.clone()));
    }
    if cancel_clicked {
        actions.push(UiAction::CancelRun(session_id.clone()));
    }

    // -- timeline --------------------------------------------------------
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            let session = &state.sessions[index];
            if session.timeline.is_empty() {
                empty_state(ui, session, &state.settings);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("rw_chat_scroll", session_id.as_str()))
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.set_width(ui.available_width());
                        for (row, item) in session.timeline.iter().enumerate() {
                            timeline_row(ui, item, row);
                            ui.add_space(5.0);
                        }
                        ui.add_space(8.0);
                    });
            }
        });
}

fn empty_state(ui: &mut Ui, session: &SessionView, settings: &ProviderSettings) {
    egui::ScrollArea::vertical()
        .id_salt("rw_chat_empty_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(18.0);
            Frame::new()
                .fill(theme::PANEL_ALT)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_max_width(760.0);
                    ui.label(
                        RichText::new("Realwor coding agent")
                            .size(20.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    widgets::hint(
                        ui,
                        "A native desktop shell wired to realwor-runtime, realwor-providers, realwor-tools and realwor-web. Send a message to start a run; streaming text, tool calls and approval requests arrive as live runtime events.",
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        widgets::badge(
                            ui,
                            settings.kind.label(),
                            theme::ACCENT,
                            theme::ACCENT_SOFT,
                        );
                        widgets::badge(ui, settings.model().trim(), theme::TEXT, theme::SURFACE);
                        widgets::badge(
                            ui,
                            format!(
                                "permissions: {}",
                                permission_mode_label(settings.permission_mode)
                            ),
                            theme::MUTED,
                            theme::SURFACE,
                        );
                        widgets::badge(
                            ui,
                            format!("session {}", session.short),
                            theme::MUTED,
                            theme::SURFACE,
                        );
                    });
                    ui.add_space(8.0);
                    if settings.kind.is_mock() {
                        widgets::section_label(ui, "Try the offline mock provider");
                        widgets::hint(
                            ui,
                            "• /list — requests a real list_dir tool call, then a scripted summary.",
                        );
                        widgets::hint(
                            ui,
                            "• /shell <command> — requests a real shell tool call; in Workspace write mode the run pauses on the approval dialog.",
                        );
                        widgets::hint(
                            ui,
                            "• anything else — streams a scripted echo reply in chunks (not a model completion).",
                        );
                    } else {
                        widgets::section_label(ui, "Live provider");
                        widgets::hint(
                            ui,
                            format!(
                                "Runs call {} at {} with model {}. API keys stay in memory. Streaming deltas, tool calls and approval requests are rendered as they arrive.",
                                settings.kind.label(),
                                settings.active().base_url,
                                settings.model()
                            ),
                        );
                    }
                });
            ui.add_space(10.0);
            widgets::todo_note(
                ui,
                "Visibly pending (not pretended): editor syntax highlighting/LSP, browser canvas focus/keyboard typing and form submission, diff staging actions/side-by-side/multi-revision compare, packaging/updater, OS keychain storage for API keys.",
            );
        });
}

fn timeline_row(ui: &mut Ui, item: &TimelineItem, index: usize) {
    match item {
        TimelineItem::UserMessage { text, .. } => {
            Frame::new()
                .fill(theme::USER_BUBBLE)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("You")
                            .size(10.5)
                            .strong()
                            .color(theme::ACCENT),
                    );
                    ui.add(
                        Label::new(RichText::new(text).size(13.0).color(theme::TEXT))
                            .wrap()
                            .selectable(true),
                    );
                });
        }
        TimelineItem::AssistantText {
            text,
            streaming,
            message_id,
            ..
        } => {
            Frame::new()
                .fill(theme::PANEL_ALT)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Assistant")
                                .size(10.5)
                                .strong()
                                .color(theme::TEXT),
                        );
                        if *streaming {
                            widgets::badge(ui, "streaming…", theme::ACCENT, theme::ACCENT_SOFT);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(message_id.as_str())
                                    .size(10.0)
                                    .color(theme::FAINT),
                            );
                        });
                    });
                    if text.is_empty() && *streaming {
                        widgets::hint(ui, "Waiting for the first text delta…");
                    } else {
                        ui.add(
                            Label::new(RichText::new(text).size(13.0).color(theme::TEXT))
                                .wrap()
                                .selectable(true),
                        );
                    }
                });
        }
        TimelineItem::ToolCall(call) => tool_call_row(ui, call, index),
        TimelineItem::Permission(view) => permission_row(ui, view, index),
        TimelineItem::RunStarted { run_id, model, .. } => {
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!(
                    "— run {} started · model {} —",
                    run_id,
                    model.as_deref().unwrap_or("(default)")
                ))
                .size(10.5)
                .color(theme::FAINT),
            );
        }
        TimelineItem::RunFinished {
            run_id,
            status,
            usage,
            error,
            ..
        } => {
            let color = match status {
                RunStatus::Completed => theme::MUTED,
                RunStatus::Cancelled => theme::WARN,
                _ => theme::DANGER,
            };
            ui.label(
                RichText::new(format!(
                    "— run {} finished: {} · {} token(s) (input {} / output {}) —",
                    run_id,
                    run_finished_label(status),
                    usage.total_tokens(),
                    usage.input_tokens,
                    usage.output_tokens
                ))
                .size(10.5)
                .color(color),
            );
            if let Some(error) = error {
                ui.label(
                    RichText::new(format!("run error: {error}"))
                        .size(11.0)
                        .color(theme::DANGER),
                );
            }
        }
        TimelineItem::Error { message, fatal, .. } => {
            Frame::new()
                .fill(theme::DANGER_SOFT)
                .stroke(Stroke::new(1.0, theme::DANGER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(if *fatal {
                            "Runtime error (fatal)"
                        } else {
                            "Runtime error"
                        })
                        .size(10.5)
                        .strong()
                        .color(theme::DANGER),
                    );
                    ui.add(
                        Label::new(RichText::new(message).size(12.0).color(theme::TEXT))
                            .wrap()
                            .selectable(true),
                    );
                });
        }
        TimelineItem::Notice { text, .. } => {
            widgets::hint(ui, format!("Notice: {text}"));
        }
    }
}

fn tool_call_row(ui: &mut Ui, call: &ToolCallView, index: usize) {
    let status = call.status();
    let (fg, bg, label) = widgets::tool_status_colors(status);
    let border = match status {
        crate::state::ToolCallStatus::Running => theme::ACCENT,
        crate::state::ToolCallStatus::Ok => theme::BORDER,
        crate::state::ToolCallStatus::Error => theme::DANGER,
    };
    Frame::new()
        .fill(theme::TOOL_CARD)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::badge(
                    ui,
                    format!("tool · {}", call.name),
                    theme::TOOL_ACCENT,
                    theme::ACCENT_SOFT,
                );
                widgets::badge(ui, label, fg, bg);
                ui.label(
                    RichText::new(call.call_id.as_str())
                        .size(10.5)
                        .color(theme::FAINT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("timeline #{index}"))
                            .size(10.0)
                            .color(theme::FAINT),
                    );
                });
            });
            let arguments = serde_json::to_string_pretty(&call.arguments)
                .unwrap_or_else(|_| call.arguments.to_string());
            let (arguments_display, cut) = widgets::truncate_chars(&arguments, 1600);
            ui.label(
                RichText::new("Arguments")
                    .size(10.5)
                    .strong()
                    .color(theme::FAINT),
            );
            widgets::code_block(ui, &arguments_display);
            if cut {
                widgets::hint(ui, "Arguments truncated for display.");
            }
            match &call.result {
                Some(result) => {
                    ui.label(
                        RichText::new(if result.is_error {
                            "Result (error)"
                        } else {
                            "Result"
                        })
                        .size(10.5)
                        .strong()
                        .color(if result.is_error {
                            theme::DANGER
                        } else {
                            theme::FAINT
                        }),
                    );
                    let (output, cut) = widgets::truncate_chars(&result.content, 4000);
                    if output.trim().is_empty() {
                        widgets::hint(ui, "(empty output)");
                    } else {
                        widgets::code_block(ui, &output);
                    }
                    if cut {
                        widgets::hint(
                            ui,
                            "Output truncated for display; the full result is kept in the session transcript.",
                        );
                    }
                }
                None => {
                    widgets::hint(ui, "Waiting for the tool result…");
                }
            }
        });
}

fn permission_row(ui: &mut Ui, view: &PermissionView, index: usize) {
    let (status_text, fg, bg, border) = if view.awaiting_user {
        (
            "waiting for your answer".to_owned(),
            theme::WARN,
            theme::WARN_SOFT,
            theme::WARN,
        )
    } else if let Some(decision) = &view.decision {
        let text = permission_decision_text(decision);
        if decision.is_allow() {
            (text, theme::SUCCESS, theme::SUCCESS_SOFT, theme::BORDER)
        } else {
            (text, theme::DANGER, theme::DANGER_SOFT, theme::DANGER)
        }
    } else {
        (
            "pending".to_owned(),
            theme::MUTED,
            theme::SURFACE,
            theme::BORDER,
        )
    };
    Frame::new()
        .fill(theme::TOOL_CARD)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::badge(ui, "permission", theme::WARN, theme::WARN_SOFT);
                widgets::badge(
                    ui,
                    view.request.capability.to_string(),
                    theme::TEXT,
                    theme::SURFACE,
                );
                widgets::badge(ui, status_text, fg, bg);
                ui.label(
                    RichText::new(view.request_id.as_str())
                        .size(10.5)
                        .color(theme::FAINT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("timeline #{index}"))
                            .size(10.0)
                            .color(theme::FAINT),
                    );
                });
            });
            ui.add_space(2.0);
            widgets::key_value(ui, "Target", &crate::state::request_summary(&view.request));
            if let Some(reason) = &view.request.reason {
                widgets::key_value(ui, "Reason", reason);
            }
            if let Some(choice) = &view.choice {
                widgets::key_value(ui, "Your choice", permission_choice_label(choice));
            }
        });
}
