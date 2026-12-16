//! Small reusable widgets shared by the panels.

use egui::{Color32, CornerRadius, Frame, Margin, Response, RichText, Stroke, Ui};

use crate::state::{SessionStatus, StatusKind, ToolCallStatus};
use crate::theme;

/// A filled, rounded, non-interactive label used for badges and chips.
pub fn badge(ui: &mut Ui, text: impl Into<String>, fg: Color32, bg: Color32) -> Response {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(11.0).color(fg).strong())
                    .selectable(false),
            )
        })
        .inner
}

/// A card frame with the shell's border and corner radius.
pub fn card() -> Frame {
    Frame::new()
        .fill(theme::TOOL_CARD)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

/// A small, muted, uppercase section heading.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text.to_ascii_uppercase())
            .size(10.5)
            .color(theme::FAINT)
            .strong(),
    );
}

/// A muted helper line.
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.add(
        egui::Label::new(RichText::new(text).size(11.5).color(theme::MUTED))
            .wrap()
            .selectable(false),
    );
}

/// A small warning-style line used to mark unimplemented or placeholder
/// behaviour honestly.
pub fn todo_note(ui: &mut Ui, text: impl Into<String>) {
    Frame::new()
        .fill(theme::WARN_SOFT)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(11.0).color(theme::WARN))
                    .wrap()
                    .selectable(false),
            );
        });
}

/// A key/value row used in headers and detail panes.
pub fn key_value(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(11.5).color(theme::MUTED));
        ui.add(
            egui::Label::new(RichText::new(value).size(11.5).color(theme::TEXT))
                .wrap()
                .selectable(true),
        );
    });
}

/// Foreground colour of a session status badge.
pub fn session_status_colors(status: SessionStatus) -> (Color32, Color32) {
    match status {
        SessionStatus::Idle => (theme::MUTED, theme::SURFACE),
        SessionStatus::Running => (theme::ACCENT, theme::ACCENT_SOFT),
        SessionStatus::WaitingForApproval => (theme::WARN, theme::WARN_SOFT),
        SessionStatus::Completed => (theme::SUCCESS, theme::SUCCESS_SOFT),
        SessionStatus::Cancelled => (theme::WARN, theme::WARN_SOFT),
        SessionStatus::Failed => (theme::DANGER, theme::DANGER_SOFT),
    }
}

/// Foreground colour of a tool call status badge.
pub fn tool_status_colors(status: ToolCallStatus) -> (Color32, Color32, &'static str) {
    match status {
        ToolCallStatus::Running => (theme::ACCENT, theme::ACCENT_SOFT, "running"),
        ToolCallStatus::Ok => (theme::SUCCESS, theme::SUCCESS_SOFT, "ok"),
        ToolCallStatus::Error => (theme::DANGER, theme::DANGER_SOFT, "error"),
    }
}

/// Foreground colour of a status-bar message kind.
pub fn status_color(kind: StatusKind) -> Color32 {
    match kind {
        StatusKind::Info => theme::MUTED,
        StatusKind::Success => theme::SUCCESS,
        StatusKind::Warn => theme::WARN,
        StatusKind::Error => theme::DANGER,
    }
}

/// Truncate a string to at most `max_chars` characters, appending `…` when
/// something was cut. Returns the string and whether truncation happened.
pub fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_owned(), false);
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push('…');
    (out, true)
}

/// A monospace code block with a dark background, bounded in height.
pub fn code_block(ui: &mut Ui, text: &str) {
    Frame::new()
        .fill(theme::CODE_BG)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .monospace()
                        .size(11.5)
                        .color(theme::TEXT),
                )
                .wrap()
                .selectable(true),
            );
        });
}

/// Horizontal hairline.
pub fn hline(ui: &mut Ui) {
    ui.add_space(2.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::BORDER);
    ui.add_space(2.0);
}

/// A compact text button with a tooltip (used for icon-like tab controls).
pub fn small_button(ui: &mut Ui, label: &str, hover: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(label).size(11.0)).small())
        .on_hover_text(hover)
}

/// Small spinner-free "in progress" marker text.
pub fn busy_marker(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(format!("● {text}"))
            .size(11.0)
            .color(theme::ACCENT),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_respects_character_boundaries() {
        assert_eq!(truncate_chars("hello", 10), ("hello".to_owned(), false));
        assert_eq!(
            truncate_chars("héllo wörld", 5),
            ("héllo…".to_owned(), true)
        );
        assert_eq!(truncate_chars("abc", 3).1, false);
    }
}
