//! Editor tab backed by `realwor-editor`'s [`EditorDocument`].
//!
//! The document is the editing source: the egui text widget writes through a
//! [`DocTextBuffer`] adapter (char-indexed, like egui expects) directly into the
//! document's UTF-8 buffer, so the document's undo/redo history, CRLF-safe
//! boundaries, dirty tracking and search always describe what is on screen.
//! Rendering uses the core's lexical [`highlight`] spans as an egui `LayoutJob`;
//! the find bar uses the core's literal search/replace (through
//! [`EditorBuffer`]).
//!
//! Loading still uses `std::fs` after a workspace containment check; saving goes
//! through the `realwor-tools` `write_file` tool.
//!
//! # Deliberate limits
//!
//! * Highlighting is lexical and re-tokenized from the start of the document
//!   when its text changes (no incremental/line-range highlighting, no LSP).
//! * Search is literal (no regex). Replace-all is one undo step; each typed edit
//!   is its own undo step (typing runs are not coalesced).
//! * One selection/cursor (the core supports several, the widget does not use
//!   them). Line numbers scroll horizontally with the code.
//! * Go-to-line, code folding, diagnostics, completion and a file watcher are
//!   not implemented.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, Galley, LayoutJob, TextFormat};
use egui::widgets::text_edit::TextEditState;
use egui::{
    Align, Align2, Color32, FontId, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin,
    Modifiers, Rect, RichText, Stroke, StrokeKind, TextBuffer as EguiTextBuffer, TextEdit, Ui,
};
use realwor_editor::{
    highlight, matching_bracket, EditorDocument, HighlightSpan, LineEnding, Selection, TokenKind,
};

use crate::state::{AppState, TabId, UiAction};
use crate::theme;
use crate::widgets;
use crate::workspace::{EditorBuffer, HighlightCache};

/// Editor font size in points (monospace).
const EDITOR_FONT_SIZE: f32 = 13.0;

/// Draw an editor tab.
pub fn ui(ui: &mut Ui, state: &mut AppState, tab_id: TabId, actions: &mut Vec<UiAction>) {
    let Some(buffer) = state.editors.get_mut(&tab_id) else {
        ui.label("This editor tab has no buffer.");
        return;
    };
    // Fold any direct assignment to the compatibility `text` mirror into the document.
    buffer.sync_text_mirror();

    // Keyboard shortcuts are consumed before the text widget is drawn, so egui's
    // own TextEdit undoer never sees Ctrl+Z / Ctrl+Y (the document owns history).
    // The more specific Ctrl+Shift+Z must be matched before Ctrl+Z because egui
    // treats extra Shift as a logical match.
    let (redo_shortcut, undo_shortcut, save_shortcut, find_shortcut) = ui.input_mut(|input| {
        let redo = input.consume_shortcut(&KeyboardShortcut::new(
            Modifiers::COMMAND.plus(Modifiers::SHIFT),
            Key::Z,
        )) || input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y));
        let undo = input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z));
        let save = input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::S));
        let find = input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::F));
        (redo, undo, save, find)
    });
    if redo_shortcut {
        buffer.redo();
    }
    if undo_shortcut {
        buffer.undo();
    }
    if find_shortcut {
        buffer.search.open = true;
    }
    if save_shortcut {
        actions.push(UiAction::EditorSave(tab_id));
    }

    header_ui(ui, buffer, tab_id, actions, find_shortcut);
    footer_ui(ui, buffer, tab_id);

    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::CODE_BG))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt(("rw_editor_scroll", tab_id.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    editor_canvas(ui, buffer, tab_id);
                });
        });
}

/// Header (path, dirty badge, Save/Reload), toolbar (undo/redo/find/comment),
/// find-and-replace bar and the document summary line.
fn header_ui(
    ui: &mut Ui,
    buffer: &mut EditorBuffer,
    tab_id: TabId,
    actions: &mut Vec<UiAction>,
    focus_search: bool,
) {
    egui::Panel::top(("rw_editor_header", tab_id.0))
        .frame(crate::panels::tab_header_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&buffer.path)
                        .size(13.0)
                        .strong()
                        .color(theme::TEXT),
                );
                if buffer.is_new {
                    widgets::badge(ui, "new file", theme::WARN, theme::WARN_SOFT);
                }
                if buffer.read_only {
                    widgets::badge(ui, "read-only", theme::DANGER, theme::DANGER_SOFT);
                } else if buffer.is_dirty() {
                    widgets::badge(ui, "unsaved changes", theme::WARN, theme::WARN_SOFT);
                } else {
                    widgets::badge(ui, "clean", theme::SUCCESS, theme::SUCCESS_SOFT);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(!buffer.read_only, egui::Button::new("Save"))
                        .on_hover_text(
                            "Save through the realwor-tools write_file tool (workspace-confined, atomic write) · Ctrl+S",
                        )
                        .clicked()
                    {
                        actions.push(UiAction::EditorSave(tab_id));
                    }
                    if ui
                        .add_enabled(!buffer.is_dirty(), egui::Button::new("Reload"))
                        .on_hover_text("Reload from disk, discarding unsaved edits")
                        .clicked()
                    {
                        actions.push(UiAction::EditorReload(tab_id));
                    }
                });
            });

            widgets::hline(ui);

            ui.horizontal(|ui| {
                let can_edit = !buffer.read_only;
                if ui
                    .add_enabled(
                        can_edit && buffer.document.can_undo(),
                        egui::Button::new("Undo").small(),
                    )
                    .on_hover_text("Undo the last edit · Ctrl+Z")
                    .clicked()
                {
                    buffer.undo();
                }
                if ui
                    .add_enabled(
                        can_edit && buffer.document.can_redo(),
                        egui::Button::new("Redo").small(),
                    )
                    .on_hover_text("Redo the last undone edit · Ctrl+Shift+Z / Ctrl+Y")
                    .clicked()
                {
                    buffer.redo();
                }
                ui.separator();
                let find_label = if buffer.search.open { "Hide find" } else { "Find" };
                if ui
                    .add(egui::Button::new(find_label).small())
                    .on_hover_text("Find and replace literal text · Ctrl+F")
                    .clicked()
                {
                    buffer.search.open = !buffer.search.open;
                }
                let can_comment =
                    can_edit && buffer.document.language().line_comment().is_some();
                if ui
                    .add_enabled(can_comment, egui::Button::new("Comment").small())
                    .on_hover_text("Toggle line comments on the current line or selection")
                    .clicked()
                {
                    match buffer.toggle_comment() {
                        Some(true) => buffer.status = Some("Line comment added".to_owned()),
                        Some(false) => buffer.status = Some("Line comment removed".to_owned()),
                        None => buffer.status = Some("Nothing to comment on this line".to_owned()),
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ending = match buffer.document.line_ending() {
                        LineEnding::Lf => "LF",
                        LineEnding::CrLf => "CRLF",
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} · {ending} · undo {} / redo {}",
                            buffer.document.language().name(),
                            buffer.document.undo_len(),
                            buffer.document.redo_len()
                        ))
                        .size(11.0)
                        .color(theme::FAINT),
                    );
                });
            });

            if buffer.search.open {
                widgets::hline(ui);
                search_ui(ui, buffer, tab_id, focus_search);
            }

            let status = buffer.status.clone().unwrap_or_default();
            widgets::hint(
                ui,
                format!(
                    "{} line(s) · {} char(s) · {} byte(s) loaded for editing · {status}",
                    buffer.document.line_count(),
                    buffer.document.text().chars().count(),
                    buffer.bytes_loaded
                ),
            );
        });
}

/// Find/replace bar: literal query, case/whole-word toggles, next/prev,
/// replace, replace-all and a match counter.
fn search_ui(ui: &mut Ui, buffer: &mut EditorBuffer, tab_id: TabId, focus_search: bool) {
    let find_id = Id::unique(("rw_editor_find", tab_id.0));
    let replace_id = Id::unique(("rw_editor_replace", tab_id.0));
    let read_only = buffer.read_only;
    let mut prev_clicked = false;
    let mut next_clicked = false;
    let mut enter_pressed = false;

    ui.horizontal(|ui| {
        ui.label(RichText::new("Find").size(11.5).color(theme::MUTED));
        let response = ui.add(
            TextEdit::singleline(&mut buffer.search.query)
                .id(find_id)
                .desired_width(220.0)
                .hint_text("Literal text"),
        );
        if focus_search {
            response.request_focus();
        }
        enter_pressed = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let _ = response.on_hover_text("Find text (literal, not regex)");
        ui.checkbox(&mut buffer.search.case_sensitive, "Case");
        ui.checkbox(&mut buffer.search.whole_word, "Word");

        // Pick up query/option edits and any document edit from earlier frames.
        buffer.refresh_search();
        let count = buffer.search.match_count();
        let has_query = !buffer.search.query.is_empty();
        prev_clicked = ui
            .add_enabled(has_query, egui::Button::new("Prev").small())
            .on_hover_text("Previous match (wraps around)")
            .clicked();
        next_clicked = ui
            .add_enabled(has_query, egui::Button::new("Next").small())
            .on_hover_text("Next match (wraps around) · Enter in the find field")
            .clicked();
        if !has_query {
            ui.label(
                RichText::new("type to search")
                    .size(11.0)
                    .color(theme::FAINT),
            );
        } else if count == 0 {
            ui.label(RichText::new("no matches").size(11.0).color(theme::DANGER));
        } else if let Some(index) = buffer.search.current_index() {
            ui.label(
                RichText::new(format!("{} / {count}", index + 1))
                    .size(11.0)
                    .color(theme::ACCENT),
            );
        } else {
            ui.label(
                RichText::new(format!("{count} match(es)"))
                    .size(11.0)
                    .color(theme::MUTED),
            );
        }
    });

    if next_clicked || enter_pressed {
        buffer.search_next();
    }
    if prev_clicked {
        buffer.search_previous();
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Replace").size(11.5).color(theme::MUTED));
        let response = ui.add(
            TextEdit::singleline(&mut buffer.search.replacement)
                .id(replace_id)
                .desired_width(220.0)
                .hint_text("Replacement text"),
        );
        let _ = response.on_hover_text("Replacement text (literal)");
        let replace_clicked = ui
            .add_enabled(!read_only, egui::Button::new("Replace").small())
            .on_hover_text("Replace the current/next match and select the following one")
            .clicked();
        let replace_all_clicked = ui
            .add_enabled(!read_only, egui::Button::new("Replace all").small())
            .on_hover_text("Replace all matches as one undoable edit")
            .clicked();
        if replace_clicked {
            buffer.replace_search_match();
        }
        if replace_all_clicked {
            buffer.replace_all_search();
        }
        if let Some(status) = &buffer.search.status {
            ui.label(RichText::new(status).size(11.0).color(theme::MUTED));
        }
    });
}

/// Cursor/selection status, honest limitations and the last error.
fn footer_ui(ui: &mut Ui, buffer: &EditorBuffer, tab_id: TabId) {
    egui::Panel::bottom(("rw_editor_footer", tab_id.0))
        .frame(crate::panels::tab_footer_frame())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let selection = buffer.document.selection();
                let position = match buffer.document.line_col(selection.head) {
                    Ok(position) => format!("Ln {}, Col {}", position.line + 1, position.column + 1),
                    Err(_) => "Ln ?, Col ?".to_owned(),
                };
                ui.label(RichText::new(position).size(11.5).color(theme::TEXT));
                if !selection.is_empty() {
                    let chars = buffer
                        .document
                        .text()
                        .get(selection.range())
                        .map(|text| text.chars().count())
                        .unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{chars} selected"))
                            .size(11.0)
                            .color(theme::MUTED),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let state = if buffer.is_dirty() {
                        "unsaved changes"
                    } else {
                        "saved"
                    };
                    ui.label(
                        RichText::new(format!("{} · {state}", buffer.document.language().name()))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                });
            });
            widgets::todo_note(
                ui,
                "Lexical highlighting only: no LSP/diagnostics/completion, no multi-cursor, no regex search, and each typed edit is its own undo step (typing runs are not coalesced). Highlighting re-tokenizes the document from the start when its text changes (no incremental highlighting). Files above 512 KiB are not loaded.",
            );
            if let Some(error) = &buffer.error {
                ui.add(
                    Label::new(
                        RichText::new(format!("Error: {error}"))
                            .size(11.5)
                            .color(theme::DANGER),
                    )
                    .wrap(),
                );
            }
        });
}

/// Draw the code area: highlighted `TextEdit` backed by the document, plus line
/// numbers, search-match highlights, bracket-match outlines and reveal scrolling.
fn editor_canvas(ui: &mut Ui, buffer: &mut EditorBuffer, tab_id: TabId) {
    let text_edit_id = Id::unique(("rw_editor_text", tab_id.0));
    let font_id = FontId::monospace(EDITOR_FONT_SIZE);
    let read_only = buffer.read_only;
    let language = buffer.document.language();
    let line_count = buffer.document.line_count();
    let char_width = ui.fonts_mut(|fonts| fonts.glyph_width(&font_id, '0'));
    let digits = line_count.to_string().len().max(2);
    let gutter_width = ((char_width * digits as f32) + 14.0).round();
    let margin = Margin {
        left: gutter_width.clamp(0.0, 127.0) as i8,
        right: 10,
        top: 8,
        bottom: 8,
    };

    // The highlight cache is taken out of the buffer so the layouter closure can
    // own it while the document is mutably borrowed by the text widget.
    let mut cache = buffer.highlight_cache.take();
    let mut layouter = |ui: &Ui, text: &dyn EguiTextBuffer, _wrap_width: f32| -> Arc<Galley> {
        let source = text.as_str();
        let hash = realwor_editor::content_hash(source);
        let fresh = cache
            .as_ref()
            .is_some_and(|cached| cached.language == language && cached.hash == hash);
        if !fresh {
            cache = Some(HighlightCache {
                language,
                hash,
                spans: highlight(source, language),
            });
        }
        let spans = &cache
            .as_ref()
            .expect("highlight cache was populated above")
            .spans;
        let mut job = build_layout_job(source, spans, &font_id);
        // Code does not soft-wrap; horizontal scrolling is provided by the ScrollArea.
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };

    // Apply a pending programmatic selection (undo/redo, search navigation,
    // auto-indent, go-to-match) to the widget's cursor before it is drawn.
    if let Some(selection) = buffer.pending_cursor.take() {
        apply_widget_selection(ui.ctx(), text_edit_id, buffer.document.text(), selection);
    }

    let text_color = if read_only { theme::MUTED } else { theme::TEXT };
    let mut output = {
        let mut doc_buffer = DocTextBuffer {
            doc: &mut buffer.document,
            mutable: !read_only,
        };
        TextEdit::multiline(&mut doc_buffer)
            .id(text_edit_id)
            .font(font_id.clone())
            .lock_focus(true)
            .text_color(text_color)
            // The text widget applies `margin` only when it supplies its own frame,
            // so the left gutter is reserved through the frame's inner margin.
            .frame(Frame::NONE.inner_margin(margin))
            .desired_width(f32::INFINITY)
            .desired_rows(28)
            .interactive(!read_only)
            .layouter(&mut layouter)
            .show(ui)
    };
    drop(layouter);
    buffer.highlight_cache = cache;

    // Give the multiline input an accessible name/description (egui uses the
    // hover text for both the tooltip and AccessKit's label when none is set).
    let _ = output
        .response
        .response
        .clone()
        .on_hover_text("File contents (syntax-highlighted text, editable source)");

    // The document owns undo/redo. Clear the widget's parallel undo stack (the
    // stored state shares this `Arc<Mutex<Undoer>>`) so it neither duplicates
    // history nor accumulates snapshots of large files.
    output.state.clear_undoer();

    // Keep the compatibility mirror in sync with what the widget edited.
    buffer.text = buffer.document.text().to_owned();

    // Mirror the widget's cursor/selection into the document; a user-initiated
    // cursor move invalidates the tracked search match so "Next" starts from the
    // caret.
    if let Some(cursor_range) = output.cursor_range {
        let text = buffer.document.text();
        let anchor = char_to_byte(text, cursor_range.secondary.index.0);
        let head = char_to_byte(text, cursor_range.primary.index.0);
        let selection = Selection::new(anchor, head);
        if selection != buffer.document.selection() {
            buffer.search.current = None;
            let _ = buffer.document.set_selection(selection);
        }
    }

    // Pick up document edits (typing, undo via shortcut, search replace) for the
    // overlay highlights.
    buffer.search.refresh(&buffer.document);

    let editor_rect = output.response.response.rect;
    let galley_offset = output.galley_pos.to_vec2();
    let text = buffer.document.text();

    // --- Search-match highlights (drawn over the text as translucent fills). ---
    let painter = ui.painter().with_clip_rect(output.text_clip_rect);
    if buffer.search.open && !buffer.search.query.is_empty() {
        let current = buffer.search.current.clone();
        for found in buffer.search.matches() {
            let is_current = current.as_ref() == Some(&found.range());
            let fill = if is_current {
                Color32::from_rgba_unmultiplied(224, 168, 58, 80)
            } else {
                Color32::from_rgba_unmultiplied(91, 140, 255, 38)
            };
            for rect in range_rects(&output.galley, text, found.range()) {
                painter.rect_filled(rect.translate(galley_offset), 2.0, fill);
            }
            if is_current {
                for rect in range_rects(&output.galley, text, found.range()) {
                    painter.rect_stroke(
                        rect.translate(galley_offset),
                        2.0,
                        Stroke::new(1.0, theme::WARN),
                        StrokeKind::Inside,
                    );
                }
            }
        }
    }

    // --- Bracket matching: outline the bracket at (or just before) the caret and its partner. ---
    let selection = buffer.document.selection();
    if let Some((first, second)) = bracket_pair(text, selection.head) {
        for offset in [first, second] {
            if let Some(rect) = char_rect(&output.galley, text, offset) {
                painter.rect_stroke(
                    rect.translate(galley_offset),
                    2.0,
                    Stroke::new(1.0, theme::ACCENT),
                    StrokeKind::Inside,
                );
            }
        }
    }

    // --- Line numbers in the reserved left margin, clipped to the visible rows. ---
    let gutter_clip = editor_rect.intersect(ui.clip_rect());
    let gutter_painter = ui.painter().with_clip_rect(gutter_clip);
    let active_line = buffer
        .document
        .line_col(selection.head)
        .ok()
        .map(|position| position.line);
    for (index, row) in output.galley.rows.iter().enumerate() {
        let row_top = output.galley_pos.y + row.pos.y;
        let row_height = row.rect().height();
        if row_top + row_height < gutter_clip.top() || row_top > gutter_clip.bottom() {
            continue;
        }
        let color = if Some(index) == active_line {
            theme::TEXT
        } else {
            theme::FAINT
        };
        gutter_painter.text(
            egui::pos2(editor_rect.left() + gutter_width - 6.0, row_top),
            Align2::RIGHT_TOP,
            (index + 1).to_string(),
            font_id.clone(),
            color,
        );
    }

    // --- Scroll a search match / undo target into view. ---
    if let Some(byte) = buffer.pending_reveal.take() {
        let char_index = byte_to_char(buffer.document.text(), byte);
        let cursor_rect = output.galley.pos_from_cursor(CCursor::new(char_index));
        ui.scroll_to_rect(cursor_rect.translate(galley_offset), Some(Align::Center));
    }
}

/// Modal shown before closing an editor tab with unsaved changes.
///
/// Rendered at the shell level so it is visible regardless of which tab is
/// active. The tab stays open until the user chooses Save and close, Discard and
/// close or Cancel (Escape / clicking outside the modal cancels).
pub fn unsaved_close_modal(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let Some(tab_id) = state.pending_editor_close else {
        return;
    };
    let Some(path) = state.editors.get(&tab_id).map(|buffer| buffer.path.clone()) else {
        // The tab was closed elsewhere in the meantime.
        state.pending_editor_close = None;
        return;
    };
    let mut action: Option<UiAction> = None;
    let modal = egui::Modal::new(Id::unique("rw_editor_unsaved_close")).show(ui.ctx(), |ui| {
        ui.set_width(460.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Unsaved changes")
                    .size(16.0)
                    .strong()
                    .color(theme::WARN),
            );
            widgets::badge(ui, "editor", theme::WARN, theme::WARN_SOFT);
        });
        ui.add_space(4.0);
        ui.add(
            Label::new(
                RichText::new(format!(
                    "`{path}` has changes that have not been written to disk. Save them before closing the tab?"
                ))
                .size(12.0)
                .color(theme::MUTED),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                action = Some(UiAction::EditorCloseCancel);
            }
            if ui.button("Discard and close").clicked() {
                action = Some(UiAction::EditorCloseDiscard(tab_id));
            }
            if ui.button("Save and close").clicked() {
                action = Some(UiAction::EditorSaveAndClose(tab_id));
            }
        });
        ui.add_space(4.0);
        widgets::hint(
            ui,
            "Nothing is discarded until you choose: Save and close writes through the write_file tool, Discard and close drops the edits.",
        );
    });
    if action.is_none() && modal.should_close() {
        action = Some(UiAction::EditorCloseCancel);
    }
    if let Some(action) = action {
        actions.push(action);
    }
}

/// Apply a [`Selection`] (byte offsets) to the egui text widget's stored cursor.
fn apply_widget_selection(ctx: &egui::Context, id: Id, text: &str, selection: Selection) {
    let anchor = byte_to_char(text, selection.anchor);
    let head = byte_to_char(text, selection.head);
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange {
        primary: CCursor::new(head),
        secondary: CCursor::new(anchor),
        h_pos: None,
    }));
    state.store(ctx, id);
}

/// Colour of a highlighted token in the application's dark theme.
pub(crate) fn token_color(kind: TokenKind) -> Color32 {
    match kind {
        TokenKind::Keyword => Color32::from_rgb(198, 146, 255),
        TokenKind::Type => Color32::from_rgb(104, 199, 226),
        TokenKind::Function => Color32::from_rgb(121, 172, 255),
        TokenKind::Identifier => Color32::from_rgb(230, 233, 239),
        TokenKind::Constant => Color32::from_rgb(236, 154, 96),
        TokenKind::Number => Color32::from_rgb(236, 170, 110),
        TokenKind::String => Color32::from_rgb(152, 205, 130),
        TokenKind::Comment => Color32::from_rgb(112, 124, 148),
        TokenKind::Punctuation => Color32::from_rgb(188, 196, 212),
        TokenKind::Operator => Color32::from_rgb(214, 170, 120),
        TokenKind::Boolean | TokenKind::Null => Color32::from_rgb(236, 154, 96),
        TokenKind::Property => Color32::from_rgb(121, 172, 255),
        TokenKind::Whitespace | TokenKind::Text => theme::TEXT,
        TokenKind::Heading => Color32::from_rgb(121, 172, 255),
        TokenKind::Emphasis => Color32::from_rgb(214, 196, 150),
        TokenKind::Strong => Color32::from_rgb(240, 214, 150),
        TokenKind::Code | TokenKind::CodeBlock => Color32::from_rgb(152, 205, 130),
        TokenKind::Link => theme::ACCENT,
        TokenKind::ListMarker => Color32::from_rgb(224, 168, 58),
        TokenKind::Quote => Color32::from_rgb(139, 147, 167),
    }
}

/// Text format for one token kind (colour plus light emphasis styles).
fn token_format(kind: TokenKind, font: &FontId) -> TextFormat {
    let color = token_color(kind);
    let mut format = TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    match kind {
        TokenKind::Comment | TokenKind::Emphasis => format.italics = true,
        TokenKind::Link => format.underline = Stroke::new(1.0, color),
        _ => {}
    }
    format
}

/// Build the egui layout job for `source` from the core's contiguous spans.
///
/// Falls back to plain text if the spans do not cover the whole input, so the
/// widget can never show less text than the document contains.
fn build_layout_job(source: &str, spans: &[HighlightSpan], font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let covered = !spans.is_empty()
        && spans.first().is_some_and(|span| span.range.start == 0)
        && spans
            .last()
            .is_some_and(|span| span.range.end == source.len())
        && spans
            .windows(2)
            .all(|pair| pair[0].range.end == pair[1].range.start);
    if covered {
        for span in spans {
            if let Some(text) = source.get(span.range.clone()) {
                job.append(text, 0.0, token_format(span.kind, font));
            }
        }
    } else if !source.is_empty() {
        job.append(source, 0.0, token_format(TokenKind::Text, font));
    }
    job
}

// ---------------------------------------------------------------------------
// egui TextBuffer adapter over EditorDocument
// ---------------------------------------------------------------------------

/// Character-indexed [`egui::TextBuffer`] adapter that writes straight into an
/// [`EditorDocument`], so every widget edit is a real document edit.
struct DocTextBuffer<'a> {
    doc: &'a mut EditorDocument,
    mutable: bool,
}

impl EguiTextBuffer for DocTextBuffer<'_> {
    fn is_mutable(&self) -> bool {
        self.mutable
    }

    fn as_str(&self) -> &str {
        self.doc.text()
    }

    fn insert_text(&mut self, text: &str, char_index: egui::text::CharIndex) -> usize {
        if !self.mutable {
            return 0;
        }
        let offset = char_to_byte(self.doc.text(), char_index.0);
        // Plain Enter: insert the line break with the core's auto-indent rule
        // (follows the document's line ending and indent style).
        if text == "\n" || text == "\r\n" {
            return match self.doc.newline_at(offset) {
                Ok(cursor) => self.doc.text()[offset..cursor].chars().count(),
                Err(_) => 0,
            };
        }
        if self.doc.insert(offset, text).is_ok() {
            text.chars().count()
        } else {
            0
        }
    }

    fn delete_char_range(&mut self, char_range: Range<egui::text::CharIndex>) {
        if !self.mutable {
            return;
        }
        let text = self.doc.text();
        let mut start = char_to_byte(text, char_range.start.0);
        let mut end = char_to_byte(text, char_range.end.0);
        if start > end {
            return;
        }
        // The document treats CRLF as atomic; widen a deletion that would split
        // a pair so deleting the `\n` of a CRLF line break also removes its `\r`.
        if start > 0
            && text.as_bytes().get(start) == Some(&b'\n')
            && text.as_bytes().get(start - 1) == Some(&b'\r')
        {
            start -= 1;
        }
        if end > 0
            && end < text.len()
            && text.as_bytes().get(end) == Some(&b'\n')
            && text.as_bytes().get(end - 1) == Some(&b'\r')
        {
            end += 1;
        }
        let _ = self.doc.delete(start..end);
    }

    fn clear(&mut self) {
        if self.mutable {
            let len = self.doc.len();
            let _ = self.doc.delete(0..len);
        }
    }

    fn replace_with(&mut self, text: &str) {
        if self.mutable {
            self.doc.set_text(text);
        }
    }

    fn take(&mut self) -> String {
        let text = self.doc.text().to_owned();
        if self.mutable {
            let len = self.doc.len();
            let _ = self.doc.delete(0..len);
        }
        text
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<DocTextBuffer<'static>>()
    }
}

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// Byte offset of character `char_index` (clamped to the end of `text`).
fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

/// Character index (Unicode scalar count) of byte offset `byte`, rounded down
/// to a character boundary and clamped to the end of `text`.
fn byte_to_char(text: &str, byte: usize) -> usize {
    let mut boundary = byte.min(text.len());
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    text[..boundary].chars().count()
}

/// Matching bracket pair for the caret at `head`: the bracket under the caret,
/// or else the bracket immediately before it.
fn bracket_pair(text: &str, head: usize) -> Option<(usize, usize)> {
    if head > text.len() || !text.is_char_boundary(head) {
        return None;
    }
    if let Some(other) = matching_bracket(text, head) {
        return Some((head, other));
    }
    if head > 0 {
        if let Some((previous, _)) = text[..head].char_indices().next_back() {
            if let Some(other) = matching_bracket(text, previous) {
                return Some((previous, other));
            }
        }
    }
    None
}

/// Galley rectangle covering one character starting at byte offset `byte`.
fn char_rect(galley: &Galley, text: &str, byte: usize) -> Option<Rect> {
    if byte >= text.len() || !text.is_char_boundary(byte) {
        return None;
    }
    let char_index = text[..byte].chars().count();
    let start = galley.pos_from_cursor(CCursor::new(char_index));
    let end = galley.pos_from_cursor(CCursor::new(char_index + 1));
    Some(start.union(end))
}

/// Galley rectangles covering the byte range `range`, split at line breaks.
/// Empty (newline-only) segments get a small marker at the end of the line.
fn range_rects(galley: &Galley, text: &str, range: Range<usize>) -> Vec<Rect> {
    let mut rects = Vec::new();
    let end_limit = range.end.min(text.len());
    let mut byte = range.start.min(end_limit);
    loop {
        let line_end = text[byte..end_limit]
            .find('\n')
            .map(|offset| byte + offset)
            .unwrap_or(end_limit);
        let start_char = text[..byte].chars().count();
        if line_end > byte {
            let end_char = text[..line_end].chars().count();
            let start_rect = galley.pos_from_cursor(CCursor::new(start_char));
            let end_rect = galley.pos_from_cursor(CCursor::new(end_char));
            rects.push(start_rect.union(end_rect));
        } else if byte < end_limit {
            // A newline in the match: mark the end of the current row.
            let cursor_rect = galley.pos_from_cursor(CCursor::new(start_char));
            rects.push(Rect::from_min_size(
                cursor_rect.min,
                egui::vec2(4.0, cursor_rect.height()),
            ));
        }
        if line_end >= end_limit {
            break;
        }
        byte = line_end + 1;
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;
    use realwor_editor::Language;

    #[test]
    fn layout_job_uses_distinct_theme_colours_per_token_kind() {
        let source = "fn main() { let s = \"hi\"; // note\n}";
        let spans = highlight(source, Language::Rust);
        let font = FontId::monospace(EDITOR_FONT_SIZE);
        let job = build_layout_job(source, &spans, &font);
        assert_eq!(job.text, source);
        let keyword = job
            .sections
            .iter()
            .find(|section| section.format.color == token_color(TokenKind::Keyword))
            .expect("keyword section");
        assert_eq!(
            &job.text[keyword.byte_range.start.0..keyword.byte_range.end.0],
            "fn"
        );
        assert!(job
            .sections
            .iter()
            .any(|section| section.format.color == token_color(TokenKind::String)));
        assert!(job
            .sections
            .iter()
            .any(|section| section.format.color == token_color(TokenKind::Comment)));
        assert_ne!(
            token_color(TokenKind::Keyword),
            token_color(TokenKind::Identifier)
        );
        assert!(job
            .sections
            .iter()
            .all(|section| section.format.font_id == font));
    }

    #[test]
    fn layout_job_falls_back_to_plain_text_when_spans_do_not_cover_the_source() {
        let source = "fn main() {}";
        let font = FontId::monospace(EDITOR_FONT_SIZE);
        let job = build_layout_job(source, &[], &font);
        assert_eq!(job.text, source);
        assert_eq!(job.sections.len(), 1);
        assert_eq!(job.sections[0].format.color, theme::TEXT);
    }

    #[test]
    fn doc_text_buffer_auto_indents_enter_like_the_document() {
        let mut doc = EditorDocument::new("fn main() {");
        let mut widget = DocTextBuffer {
            doc: &mut doc,
            mutable: true,
        };
        let char_index = widget.as_str().chars().count();
        let inserted = widget.insert_text("\n", egui::text::CharIndex(char_index));
        assert_eq!(widget.as_str(), "fn main() {\n    ");
        assert_eq!(inserted, 5, "newline plus four spaces of indentation");
        // The document's own selection was at offset 0 and is not moved by an
        // edit later in the text; the egui widget advances its cursor itself.
        assert!(widget.doc.can_undo());
        drop(widget);
        assert!(doc.undo());
        assert_eq!(doc.text(), "fn main() {");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn doc_text_buffer_enter_preserves_crlf_and_auto_indent() {
        let mut doc = EditorDocument::new("a{\r\nb");
        // Caret after the opening brace, i.e. before the CRLF pair.
        let char_index = "a{".chars().count();
        let mut widget = DocTextBuffer {
            doc: &mut doc,
            mutable: true,
        };
        let inserted = widget.insert_text("\n", egui::text::CharIndex(char_index));
        assert_eq!(widget.as_str(), "a{\r\n    \r\nb");
        assert_eq!(inserted, 6, "CRLF plus four spaces");
    }

    #[test]
    fn doc_text_buffer_typing_and_deleting_are_undoable_document_edits() {
        let mut doc = EditorDocument::new("ac");
        {
            let mut widget = DocTextBuffer {
                doc: &mut doc,
                mutable: true,
            };
            assert_eq!(widget.insert_text("b", egui::text::CharIndex(1)), 1);
            widget.delete_char_range(egui::text::CharIndex(2)..egui::text::CharIndex(3));
            assert_eq!(widget.as_str(), "ab");
        }
        assert!(doc.is_dirty());
        assert!(doc.undo());
        assert_eq!(doc.text(), "abc");
        assert!(doc.is_dirty());
        assert!(doc.undo());
        assert_eq!(doc.text(), "ac");
        assert!(!doc.is_dirty());
        assert!(doc.redo());
        assert_eq!(doc.text(), "abc");
        assert!(doc.redo());
        assert_eq!(doc.text(), "ab");
    }

    #[test]
    fn doc_text_buffer_does_not_split_a_crlf_pair_when_deleting() {
        let mut doc = EditorDocument::new("a\r\nb");
        {
            let mut widget = DocTextBuffer {
                doc: &mut doc,
                mutable: true,
            };
            // Delete just the '\n' (char index 2): the adapter also removes the
            // paired '\r' so the document's CRLF invariant holds.
            widget.delete_char_range(egui::text::CharIndex(2)..egui::text::CharIndex(3));
            assert_eq!(widget.as_str(), "ab");
        }
    }

    #[test]
    fn read_only_adapter_ignores_edits() {
        let mut doc = EditorDocument::new("fixed");
        {
            let mut widget = DocTextBuffer {
                doc: &mut doc,
                mutable: false,
            };
            assert_eq!(widget.insert_text("x", egui::text::CharIndex(0)), 0);
            widget.delete_char_range(egui::text::CharIndex(0)..egui::text::CharIndex(5));
            widget.replace_with("other");
            assert_eq!(widget.as_str(), "fixed");
        }
        assert_eq!(doc.text(), "fixed");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn bracket_pair_handles_caret_on_and_after_the_bracket() {
        let text = "fn f() { (1 + 2) }";
        let open = text.find('{').unwrap();
        let close = text.rfind('}').unwrap();
        assert_eq!(bracket_pair(text, open), Some((open, close)));
        // Caret immediately after the opening brace still highlights it.
        assert_eq!(bracket_pair(text, open + 1), Some((open, close)));
        assert_eq!(bracket_pair(text, close), Some((close, open)));
        assert_eq!(bracket_pair(text, 0), None);
    }

    #[test]
    fn byte_and_char_offsets_round_trip_across_multibyte_text() {
        let text = "aé漢z";
        for (char_index, (byte, _)) in text.char_indices().enumerate() {
            assert_eq!(char_to_byte(text, char_index), byte);
            assert_eq!(byte_to_char(text, byte), char_index);
        }
        assert_eq!(char_to_byte(text, 99), text.len());
        assert_eq!(byte_to_char(text, 99), 4);
    }
}
