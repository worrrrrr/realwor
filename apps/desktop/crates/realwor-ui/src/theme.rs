//! Dark theme palette and egui style installation for the Realwor shell.

use egui::{Color32, Stroke};

/// Deepest background (chat canvas, code blocks).
pub const BG: Color32 = Color32::from_rgb(13, 15, 20);
/// Side panels, top bar, status bar.
pub const PANEL: Color32 = Color32::from_rgb(20, 23, 31);
/// Slightly lighter panel background.
pub const PANEL_ALT: Color32 = Color32::from_rgb(25, 29, 39);
/// Buttons and cards.
pub const SURFACE: Color32 = Color32::from_rgb(31, 36, 48);
/// Hovered surfaces.
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(40, 46, 62);
/// Text-input backgrounds.
pub const INPUT_BG: Color32 = Color32::from_rgb(15, 18, 25);
/// Hairline borders.
pub const BORDER: Color32 = Color32::from_rgb(42, 48, 64);
/// Stronger borders (cards, focused elements).
pub const BORDER_STRONG: Color32 = Color32::from_rgb(62, 72, 96);
/// Primary text.
pub const TEXT: Color32 = Color32::from_rgb(230, 233, 239);
/// Secondary text.
pub const MUTED: Color32 = Color32::from_rgb(139, 147, 167);
/// Tertiary text / hints.
pub const FAINT: Color32 = Color32::from_rgb(102, 110, 131);
/// Accent blue.
pub const ACCENT: Color32 = Color32::from_rgb(91, 140, 255);
/// Soft accent fill.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(30, 45, 82);
/// User message bubble.
pub const USER_BUBBLE: Color32 = Color32::from_rgb(28, 42, 72);
/// Success green.
pub const SUCCESS: Color32 = Color32::from_rgb(74, 194, 107);
/// Soft success fill.
pub const SUCCESS_SOFT: Color32 = Color32::from_rgb(22, 46, 33);
/// Warning amber.
pub const WARN: Color32 = Color32::from_rgb(224, 168, 58);
/// Soft warning fill.
pub const WARN_SOFT: Color32 = Color32::from_rgb(56, 44, 20);
/// Error red.
pub const DANGER: Color32 = Color32::from_rgb(248, 96, 88);
/// Soft error fill.
pub const DANGER_SOFT: Color32 = Color32::from_rgb(64, 27, 30);
/// Tool card background.
pub const TOOL_CARD: Color32 = Color32::from_rgb(23, 27, 37);
/// Code / preformatted background.
pub const CODE_BG: Color32 = Color32::from_rgb(12, 15, 21);
/// Interactive terminal canvas (default cell background).
pub const TERM_BG: Color32 = Color32::from_rgb(12, 15, 21);
/// Default terminal foreground.
pub const TERM_FG: Color32 = Color32::from_rgb(230, 233, 239);
/// Terminal block cursor.
pub const TERM_CURSOR: Color32 = Color32::from_rgb(230, 233, 239);
/// Diff added line background.
pub const ADDED_BG: Color32 = Color32::from_rgb(18, 46, 30);
/// Diff removed line background.
pub const REMOVED_BG: Color32 = Color32::from_rgb(58, 24, 27);
/// Diff hunk header.
pub const HUNK_FG: Color32 = Color32::from_rgb(130, 170, 255);
/// Purple accent for tool names.
pub const TOOL_ACCENT: Color32 = Color32::from_rgb(176, 146, 255);

/// Install the dark palette and spacing on an egui context.
pub fn install(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL_ALT;
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.faint_bg_color = PANEL_ALT;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = Color32::from_rgb(44, 68, 120);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.bg_fill = ACCENT_SOFT;
    visuals.widgets.active.weak_bg_fill = ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.open.bg_fill = SURFACE;
    visuals.widgets.open.weak_bg_fill = SURFACE;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT);

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.window_margin = egui::Margin::same(14);
        style.spacing.menu_margin = egui::Margin::same(8);
    });
}
