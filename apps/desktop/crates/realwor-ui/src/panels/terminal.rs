//! Terminal tab.
//!
//! The default view is a real interactive terminal: `realwor-terminal`
//! (`PtySession` + `TerminalScreen`) runs the platform shell in a PTY and the
//! panel paints its [`TerminalSnapshot`] cells (ANSI colors, attributes,
//! cursor, scrollback) in a monospace grid. Input from egui is translated to
//! terminal bytes and written to the PTY; the PTY is resized with the panel.
//!
//! The previous one-shot command runner (through `realwor-tools`' shell tool)
//! remains available as a secondary mode from the header, preserving its
//! worker-thread execution and state API.

use egui::{
    Align, Align2, FontId, Frame, Label, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, Vec2,
};
use realwor_terminal::{Cell, TerminalSize};

use crate::state::{AppState, TerminalMode, UiAction};
use crate::terminal::{cell_style, encode_events, viewport_row, TerminalCellStyle, TerminalPhase};
use crate::theme;
use crate::widgets;

/// Monospace font size of the terminal grid.
const TERM_FONT_SIZE: f32 = 12.5;
/// Inner padding between the panel edge and the first cell.
const CELL_PAD: f32 = 4.0;
/// Horizontal offset of the second draw used to fake bold glyphs.
const BOLD_OFFSET: f32 = 0.6;

/// Draw the Terminal tab.
pub fn ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    match state.terminal.mode {
        TerminalMode::Interactive => interactive_ui(ui, state, actions),
        TerminalMode::OneShot => one_shot_ui(ui, state, actions),
    }
}

fn phase_colors(phase: &TerminalPhase) -> (egui::Color32, egui::Color32) {
    match phase {
        TerminalPhase::Idle => (theme::MUTED, theme::SURFACE),
        TerminalPhase::Starting => (theme::ACCENT, theme::ACCENT_SOFT),
        TerminalPhase::Running => (theme::SUCCESS, theme::SUCCESS_SOFT),
        TerminalPhase::Exited(status) => {
            if status.success {
                (theme::WARN, theme::WARN_SOFT)
            } else {
                (theme::DANGER, theme::DANGER_SOFT)
            }
        }
        TerminalPhase::Failed(_) => (theme::DANGER, theme::DANGER_SOFT),
    }
}

// ---------------------------------------------------------------------------
// Interactive PTY terminal
// ---------------------------------------------------------------------------

fn interactive_ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let mut header_action: Option<UiAction> = None;
    let mut jump_to_bottom = false;

    egui::Panel::top("rw_terminal_header")
        .frame(crate::panels::tab_header_frame())
        .show(ui, |ui| {
            let phase = state.terminal_runtime.phase().clone();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Terminal")
                        .size(14.0)
                        .strong()
                        .color(theme::TEXT),
                );
                widgets::badge(ui, "interactive PTY", theme::ACCENT, theme::ACCENT_SOFT);
                let (fg, bg) = phase_colors(&phase);
                widgets::badge(ui, phase.label(), fg, bg);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let size = state.terminal_runtime.size();
                    if ui
                        .button("One-shot runner")
                        .on_hover_text(
                            "Switch to the legacy one-shot command runner (realwor-tools shell tool)",
                        )
                        .clicked()
                    {
                        header_action = Some(UiAction::TerminalMode(TerminalMode::OneShot));
                    }
                    match phase {
                        TerminalPhase::Idle => {
                            if ui
                                .button("Start terminal")
                                .on_hover_text("Start the platform shell in a new PTY")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalStart {
                                    rows: size.rows,
                                    cols: size.cols,
                                });
                            }
                        }
                        TerminalPhase::Starting => {
                            if ui
                                .button("Close terminal")
                                .on_hover_text("Cancel the pending PTY start and close the session")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalClose);
                            }
                        }
                        TerminalPhase::Running => {
                            if ui
                                .button("Close terminal")
                                .on_hover_text("Close the PTY session and terminate the shell")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalClose);
                            }
                            if ui
                                .button("Kill terminal")
                                .on_hover_text("Ask the shell process to terminate (non-blocking)")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalKill);
                            }
                            if ui
                                .button("Restart terminal")
                                .on_hover_text("Close this PTY and start a fresh shell")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalRestart {
                                    rows: size.rows,
                                    cols: size.cols,
                                });
                            }
                        }
                        TerminalPhase::Exited(_) => {
                            if ui
                                .button("Close terminal")
                                .on_hover_text("Close the exited PTY session")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalClose);
                            }
                            if ui
                                .button("Restart terminal")
                                .on_hover_text("Start a fresh shell in a new PTY")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalRestart {
                                    rows: size.rows,
                                    cols: size.cols,
                                });
                            }
                        }
                        TerminalPhase::Failed(_) => {
                            if ui
                                .button("Retry terminal")
                                .on_hover_text("Try to start the shell in a new PTY again")
                                .clicked()
                            {
                                header_action = Some(UiAction::TerminalRestart {
                                    rows: size.rows,
                                    cols: size.cols,
                                });
                            }
                        }
                    }
                });
            });

            ui.horizontal(|ui| {
                let runtime = &state.terminal_runtime;
                if let Some(program) = runtime.program() {
                    ui.label(
                        RichText::new(format!("shell: {program}"))
                            .monospace()
                            .size(11.0)
                            .color(theme::MUTED),
                    );
                }
                if let Some(cwd) = runtime.cwd() {
                    let (line, _) = widgets::truncate_chars(&cwd.display().to_string(), 52);
                    ui.label(
                        RichText::new(format!("cwd: {line}"))
                            .size(11.0)
                            .color(theme::FAINT),
                    )
                    .on_hover_text(cwd.display().to_string());
                }
                if let Some(pid) = runtime.pid() {
                    ui.label(
                        RichText::new(format!("pid {pid}"))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                }
                let size = runtime.size();
                ui.label(
                    RichText::new(format!("{}×{}", size.cols, size.rows))
                        .size(11.0)
                        .color(theme::FAINT),
                );
                if let Some(title) = runtime
                    .snapshot()
                    .and_then(|snapshot| snapshot.title.as_deref())
                    .filter(|title| !title.is_empty())
                {
                    let (line, _) = widgets::truncate_chars(title, 60);
                    ui.label(
                        RichText::new(format!("title: {line}"))
                            .size(11.0)
                            .color(theme::MUTED),
                    );
                }
                if runtime.is_scrolled_back() {
                    if ui
                        .button("Jump to bottom")
                        .on_hover_text("Return to live output")
                        .clicked()
                    {
                        jump_to_bottom = true;
                    }
                    let offset = runtime.scroll_offset();
                    ui.label(
                        RichText::new(format!("scrolled back {offset} line(s)"))
                            .size(11.0)
                            .color(theme::WARN),
                    );
                }
            });
        });

    if let Some(action) = header_action {
        actions.push(action);
    }
    if jump_to_bottom {
        state.terminal_runtime.scroll_to_bottom();
    }

    egui::Panel::bottom("rw_terminal_footer")
        .frame(crate::panels::tab_footer_frame())
        .show(ui, |ui| {
            let phase = state.terminal_runtime.phase().clone();
            if let Some(error) = state.terminal_runtime.last_error() {
                widgets::todo_note(ui, format!("Terminal error: {error}"));
            }
            match &phase {
                TerminalPhase::Idle => {
                    if state.terminal_runtime.auto_start() {
                        widgets::hint(
                            ui,
                            "The interactive terminal is idle. The panel starts a shell in the workspace when it is shown.",
                        );
                    } else {
                        widgets::hint(
                            ui,
                            "The interactive terminal is closed. Use Start terminal in the header to open a new shell in the workspace (or open the Terminal tab again).",
                        );
                    }
                }
                TerminalPhase::Starting => {
                    widgets::hint(
                        ui,
                        "Starting the platform shell inside a real pseudo-terminal (ConPTY on Windows, Unix PTY elsewhere). The UI stays responsive.",
                    );
                }
                TerminalPhase::Running => {
                    widgets::hint(
                        ui,
                        "Click the terminal to focus. Enter, Backspace, Tab, arrows, Home/End, PageUp/Down and Ctrl+C (plus other Ctrl+letter controls) are sent to the shell; paste uses bracketed paste when enabled by the application. Mouse wheel or Shift+PageUp/PageDown scrolls back on the main screen; typing returns to live output. Selection/copy, mouse reporting and reflow on resize are not implemented.",
                    );
                }
                TerminalPhase::Exited(status) => {
                    widgets::hint(
                        ui,
                        format!(
                            "The shell process exited ({status}). The final screen stays visible; use Restart terminal to open a new PTY session or Close terminal."
                        ),
                    );
                }
                TerminalPhase::Failed(message) => {
                    widgets::todo_note(
                        ui,
                        format!("The terminal could not be started: {message}"),
                    );
                }
            }
        });

    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::TERM_BG))
        .show(ui, |ui| {
            terminal_surface(ui, state, actions);
        });
}

fn terminal_surface(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let available = ui.available_size();
    if available.x < 8.0 || available.y < 8.0 {
        return;
    }

    let font_id = FontId::monospace(TERM_FONT_SIZE);
    let (glyph_width, row_height) = ui
        .painter()
        .fonts_mut(|fonts| (fonts.glyph_width(&font_id, 'M'), fonts.row_height(&font_id)));
    let cell_w = if glyph_width > 0.5 {
        glyph_width
    } else {
        TERM_FONT_SIZE * 0.62
    };
    let cell_h = if row_height > 0.5 {
        row_height
    } else {
        TERM_FONT_SIZE * 1.35
    };
    let usable_w = (available.x - 2.0 * CELL_PAD).max(cell_w);
    let usable_h = (available.y - 2.0 * CELL_PAD).max(cell_h);
    let cols = ((usable_w / cell_w).floor() as i64).clamp(1, 1000) as u16;
    let rows = ((usable_h / cell_h).floor() as i64).clamp(1, 1000) as u16;
    let desired = TerminalSize::new(rows, cols);

    let phase = state.terminal_runtime.phase().clone();
    match &phase {
        TerminalPhase::Idle => {
            // First frame of the tab (or after the tab is reopened): ask the
            // app to start the shell at the size the panel can actually show.
            // After an explicit Close the runtime keeps auto_start false so
            // the terminal stays idle until the user presses Start.
            if state.terminal_runtime.auto_start() {
                actions.push(UiAction::TerminalStart { rows, cols });
            }
        }
        TerminalPhase::Starting | TerminalPhase::Running => {
            // Resizes the PTY only when rows/cols actually changed.
            let _ = state.terminal_runtime.resize(desired);
        }
        TerminalPhase::Exited(_) | TerminalPhase::Failed(_) => {}
    }

    let (rect, response) = ui.allocate_exact_size(available, Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::TERM_BG);

    // Keyboard focus: click or the pending request set when a session starts.
    if response.clicked() || state.terminal_runtime.take_focus_pending() {
        response.request_focus();
    }
    let focus_id = response.id;
    if ui.memory(|memory| memory.has_focus(focus_id)) {
        // Keep Tab, arrows and Escape for the terminal instead of egui focus
        // navigation while the terminal surface is focused.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                focus_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
    let focused = response.has_focus() || ui.memory(|memory| memory.has_focus(focus_id));

    // Placeholders for states without a snapshot.
    let snapshot_meta = state
        .terminal_runtime
        .snapshot()
        .map(|snapshot| (snapshot.modes.clone(), snapshot.rows));
    let Some((modes, snapshot_rows)) = snapshot_meta else {
        let message = match &phase {
            TerminalPhase::Failed(message) => format!("Terminal failed to start.\n{message}"),
            TerminalPhase::Exited(_) => "The shell exited.".to_owned(),
            TerminalPhase::Idle if !state.terminal_runtime.auto_start() => {
                "Terminal session closed.\nUse Start terminal in the header to open a new shell."
                    .to_owned()
            }
            _ => "Starting the shell in a real PTY…".to_owned(),
        };
        let color = if matches!(phase, TerminalPhase::Failed(_)) {
            theme::DANGER
        } else {
            theme::MUTED
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            message,
            FontId::proportional(13.0),
            color,
        );
        return;
    };

    // Mouse wheel scrollback (also while viewing the final screen of an exited
    // shell). The alternate screen never pushes history, so scrolling is
    // disabled there (mouse reporting is not implemented).
    if response.hovered() {
        let scroll_y = ui.input(|input| input.smooth_scroll_delta.y);
        let alt = state
            .terminal_runtime
            .snapshot()
            .map(|snapshot| snapshot.alternate_screen)
            .unwrap_or(false);
        if scroll_y != 0.0 && !alt {
            let lines = ((scroll_y.abs() / cell_h).ceil() as usize).max(1);
            if scroll_y > 0.0 {
                state.terminal_runtime.scroll_up(lines);
            } else {
                state.terminal_runtime.scroll_down(lines);
            }
        }
    }

    // Keyboard input only while focused, running, and not blocked by the
    // approval modal (which owns the keyboard while it is open).
    if focused && matches!(phase, TerminalPhase::Running) && state.pending_approval.is_none() {
        let events = ui.input(|input| input.events.clone());
        let frame_modifiers = ui.input(|input| input.modifiers);
        let encoded = encode_events(&events, frame_modifiers, &modes, true);
        if encoded.scroll_pages != 0 {
            let page = snapshot_rows.saturating_sub(1).max(1);
            if encoded.scroll_pages > 0 {
                for _ in 0..encoded.scroll_pages {
                    state.terminal_runtime.scroll_up(page);
                }
            } else {
                for _ in 0..(-encoded.scroll_pages) {
                    state.terminal_runtime.scroll_down(page);
                }
            }
        }
        if !encoded.bytes.is_empty() {
            // Typing returns to the live view; errors are recorded by the
            // runtime and shown in the footer.
            let _ = state.terminal_input(&encoded.bytes);
        }
    }

    // Paint the current snapshot.
    let runtime = &state.terminal_runtime;
    let Some(snapshot) = runtime.snapshot() else {
        return;
    };
    let scrollback = runtime.scrollback_view();
    let offset = runtime.scroll_offset().min(snapshot.scrollback_len);
    let origin = rect.min + Vec2::splat(CELL_PAD);
    // SGR blink cells are shown/hidden at ~1.5 Hz. At time 0 they are visible.
    let blink_on = ((ui.input(|input| input.time) * 1.5).floor() as i64) % 2 == 0;

    for row in 0..snapshot.rows {
        let Some(cells) = viewport_row(snapshot, scrollback, offset, row) else {
            continue;
        };
        let y = origin.y + row as f32 * cell_h;
        let width = cells.len().min(snapshot.cols);
        if width == 0 {
            continue;
        }

        // Background runs (skip the default background).
        let mut col = 0usize;
        while col < width {
            let style = cell_style(&cells[col]);
            if style.bg == theme::TERM_BG {
                col += 1;
                continue;
            }
            let start = col;
            let bg = style.bg;
            col += 1;
            while col < width && cell_style(&cells[col]).bg == bg {
                col += 1;
            }
            let rect = Rect::from_min_size(
                Pos2::new(origin.x + start as f32 * cell_w, y),
                Vec2::new((col - start) as f32 * cell_w, cell_h),
            );
            painter.rect_filled(rect, 0.0, bg);
        }

        // Foreground runs: consecutive single-width cells with the same style.
        let mut col = 0usize;
        while col < width {
            let cell = &cells[col];
            let style = effective_style(cell, blink_on);
            if cell.wide_tail || style.hidden {
                col += 1;
                continue;
            }
            let wide = col + 1 < width && cells[col + 1].wide_tail;
            if wide {
                // Draw the wide glyph at its exact grid column (the tail cell
                // is skipped by the next iteration).
                paint_text_run(
                    &painter,
                    &font_id,
                    origin.x + col as f32 * cell_w,
                    y,
                    &cell.ch.to_string(),
                    style,
                    cell_h,
                );
                col += 1;
                continue;
            }
            let start = col;
            let mut text = String::new();
            while col < width {
                let cell = &cells[col];
                let next_style = effective_style(cell, blink_on);
                if cell.wide_tail || next_style.hidden {
                    break;
                }
                let next_is_wide = col + 1 < width && cells[col + 1].wide_tail;
                if next_is_wide {
                    break;
                }
                if next_style != style {
                    break;
                }
                text.push(if cell.ch == '\0' { ' ' } else { cell.ch });
                col += 1;
            }
            if !text.is_empty() {
                paint_text_run(
                    &painter,
                    &font_id,
                    origin.x + start as f32 * cell_w,
                    y,
                    &text,
                    style,
                    cell_h,
                );
            }
        }
    }

    // Cursor (hidden while viewing scrollback). A focused terminal shows a
    // solid block; an unfocused one shows its outline.
    if snapshot.cursor.visible && offset == 0 {
        let cursor_row = snapshot.cursor.row;
        let cursor_col = snapshot.cursor.col;
        if cursor_row < snapshot.rows && cursor_col < snapshot.cols {
            let wide = snapshot
                .cell(cursor_row, cursor_col + 1)
                .map(|cell| cell.wide_tail)
                .unwrap_or(false);
            let cursor_rect = Rect::from_min_size(
                Pos2::new(
                    origin.x + cursor_col as f32 * cell_w,
                    origin.y + cursor_row as f32 * cell_h,
                ),
                Vec2::new(if wide { 2.0 } else { 1.0 } * cell_w, cell_h),
            );
            if focused {
                painter.rect_filled(cursor_rect, 0.0, theme::TERM_CURSOR);
                if let Some(cell) = snapshot.cell(cursor_row, cursor_col) {
                    if !cell.wide_tail && !cell.attrs.hidden && cell.ch != ' ' && cell.ch != '\0' {
                        let style = TerminalCellStyle {
                            fg: theme::TERM_BG,
                            bg: theme::TERM_CURSOR,
                            bold: cell.attrs.bold,
                            italic: cell.attrs.italic,
                            underline: cell.attrs.underline,
                            strikethrough: cell.attrs.strikethrough,
                            blink: false,
                            hidden: false,
                        };
                        paint_text_run(
                            &painter,
                            &font_id,
                            cursor_rect.min.x,
                            cursor_rect.min.y,
                            &cell.ch.to_string(),
                            style,
                            cell_h,
                        );
                    }
                }
            } else {
                painter.rect_stroke(
                    cursor_rect,
                    0.0,
                    Stroke::new(1.0, theme::TERM_CURSOR),
                    StrokeKind::Inside,
                );
            }
        }
    }

    if offset > 0 {
        let label = format!("SCROLLBACK ↑ {offset} line(s) · type or wheel down to return");
        let galley = painter.layout_no_wrap(label, FontId::proportional(11.0), theme::WARN);
        let badge = Rect::from_min_size(
            Pos2::new(
                (rect.right() - galley.size().x - 14.0).max(rect.left() + 4.0),
                rect.top() + 6.0,
            ),
            galley.size() + Vec2::new(12.0, 6.0),
        );
        painter.rect_filled(badge, 4.0, theme::WARN_SOFT);
        painter.galley(badge.min + Vec2::new(6.0, 3.0), galley, theme::WARN);
    }
}

/// Resolve a cell's style for this blink phase; blinking cells are skipped on
/// the off phase.
fn effective_style(cell: &Cell, blink_on: bool) -> TerminalCellStyle {
    let mut style = cell_style(cell);
    if style.blink && !blink_on {
        style.hidden = true;
        style.fg = style.bg;
    }
    style
}

fn paint_text_run(
    painter: &egui::Painter,
    font_id: &FontId,
    x: f32,
    y: f32,
    text: &str,
    style: TerminalCellStyle,
    cell_h: f32,
) {
    let format = egui::text::TextFormat {
        font_id: font_id.clone(),
        color: style.fg,
        italics: style.italic,
        underline: if style.underline {
            Stroke::new(1.0, style.fg)
        } else {
            Stroke::NONE
        },
        strikethrough: if style.strikethrough {
            Stroke::new(1.0, style.fg)
        } else {
            Stroke::NONE
        },
        // Match the cell height so the glyph is vertically centred in its row.
        line_height: Some(cell_h),
        ..Default::default()
    };
    let job = egui::text::LayoutJob::single_section(text.to_owned(), format);
    let galley = painter.layout_job(job);
    let pos = Pos2::new(x, y);
    painter.galley(pos, galley.clone(), style.fg);
    if style.bold {
        // egui's bundled monospace face has no bold weight; a sub-pixel second
        // draw approximates it while the bright ANSI color does the rest.
        painter.galley(pos + Vec2::new(BOLD_OFFSET, 0.0), galley, style.fg);
    }
}

// ---------------------------------------------------------------------------
// Legacy one-shot command runner
// ---------------------------------------------------------------------------

fn one_shot_ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let mut run_clicked = false;
    let mut switch_interactive = false;

    egui::Panel::top("rw_terminal_header")
        .frame(crate::panels::tab_header_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Terminal")
                        .size(14.0)
                        .strong()
                        .color(theme::TEXT),
                );
                widgets::badge(ui, "one-shot shell", theme::MUTED, theme::SURFACE);
                if state.terminal.running {
                    widgets::busy_marker(ui, "running on a worker thread…");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_run = !state.terminal.running && !state.terminal.command.trim().is_empty();
                    if ui
                        .add_enabled(can_run, egui::Button::new("Run"))
                        .on_hover_text("Run through the realwor-tools shell tool on a worker thread")
                        .clicked()
                    {
                        run_clicked = true;
                    }
                    if ui
                        .button("Interactive PTY")
                        .on_hover_text("Switch back to the real interactive PTY terminal")
                        .clicked()
                    {
                        switch_interactive = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                let command_label = ui.label(RichText::new("Command").size(11.5).color(theme::MUTED));
                let command_width = (ui.available_width() - 280.0).max(160.0);
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut state.terminal.command)
                            .hint_text("e.g. git status   (interpreted by the platform shell)")
                            .desired_width(command_width)
                            .font(egui::TextStyle::Monospace),
                    )
                    .labelled_by(command_label.id);
                if response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && !state.terminal.running
                    && !state.terminal.command.trim().is_empty()
                {
                    run_clicked = true;
                }
                let cwd_label = ui.label(RichText::new("cwd").size(11.5).color(theme::MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut state.terminal.cwd)
                        .hint_text(".")
                        .desired_width(90.0)
                        .font(egui::TextStyle::Monospace),
                )
                .labelled_by(cwd_label.id);
                let timeout_label =
                    ui.label(RichText::new("timeout").size(11.5).color(theme::MUTED));
                ui.add(
                    egui::DragValue::new(&mut state.terminal.timeout_secs)
                        .range(1..=600)
                        .suffix(" s"),
                )
                .labelled_by(timeout_label.id);
            });
            widgets::hint(
                ui,
                "One-shot mode: runs in the workspace root (cwd is workspace-relative) through realwor-tools' shell tool with a timeout and bounded output. Switch to Interactive PTY for a real shell.",
            );
        });

    egui::Panel::bottom("rw_terminal_footer")
        .frame(crate::panels::tab_footer_frame())
        .show(ui, |ui| {
            widgets::hint(
                ui,
                "One-shot commands are not OS-sandboxed once started; the shell tool kills only the direct child on timeout. The interactive PTY mode is the default and supports ANSI output, cursor, scrollback, resize, input and kill.",
            );
        });

    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::CODE_BG))
        .show(ui, |ui| {
            match &state.terminal.output {
                Some(output) => {
                    let is_error = state.terminal.is_error;
                    ui.horizontal(|ui| {
                        widgets::section_label(ui, "Output");
                        widgets::badge(
                            ui,
                            if is_error { "error / non-zero exit" } else { "finished" },
                            if is_error { theme::DANGER } else { theme::SUCCESS },
                            if is_error {
                                theme::DANGER_SOFT
                            } else {
                                theme::SUCCESS_SOFT
                            },
                        );
                        if let Some(command) = &state.terminal.last_command {
                            let (line, _) = widgets::truncate_chars(command, 90);
                            ui.label(
                                RichText::new(format!("$ {line}"))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme::MUTED),
                            );
                        }
                    });
                    ui.add_space(2.0);
                    egui::ScrollArea::both()
                        .id_salt("rw_terminal_output_scroll")
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            let text = if output.is_empty() { "(no output)" } else { output.as_str() };
                            ui.add(
                                Label::new(
                                    RichText::new(text)
                                        .monospace()
                                        .size(12.0)
                                        .color(if is_error { theme::DANGER } else { theme::TEXT }),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .selectable(true),
                            );
                        });
                }
                None => {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        if state.terminal.running {
                            ui.label(
                                RichText::new("Command running…")
                                    .size(14.0)
                                    .strong()
                                    .color(theme::ACCENT),
                            );
                            widgets::hint(
                                ui,
                                "The UI stays responsive; output appears when the shell tool returns (bounded, with timeout).",
                            );
                        } else {
                            ui.label(
                                RichText::new("No output yet")
                                    .size(15.0)
                                    .strong()
                                    .color(theme::MUTED),
                            );
                            widgets::hint(
                                ui,
                                "Type a command above and press Enter or click Run. It executes via realwor-tools' shell tool in the workspace root.",
                            );
                        }
                    });
                }
            }
        });

    if switch_interactive {
        actions.push(UiAction::TerminalMode(TerminalMode::Interactive));
    }
    if run_clicked {
        actions.push(UiAction::TerminalRun);
    }
}
