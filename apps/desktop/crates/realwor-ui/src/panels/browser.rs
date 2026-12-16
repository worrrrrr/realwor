//! Browser tab: address bar, navigation history, link/form side panel and the
//! realwor-web engine snapshot.
//!
//! Navigation is host-driven: the engine only *queues* navigation requests
//! (`location.href`, anchor clicks). The panel turns user gestures into
//! [`UiAction`]s; [`AppState`] drains those requests, loads pages on a worker
//! thread and updates the history. Canvas clicks are hit-tested against the
//! link layout boxes produced by the engine, not against pixels.

use egui::{Frame, Label, Margin, RichText, Stroke, Ui};

use crate::state::{AppState, UiAction};
use crate::theme;
use crate::widgets;
use crate::workspace::{BrowserControl, BrowserLink};

/// Draw the Browser tab.
pub fn ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    browser_controls(ui, state, actions);
    browser_note(ui);
    browser_side_panel(ui, state, actions);
    browser_viewport(ui, state, actions);
}

/// Address bar + history toolbar + URL load + HTML source editor.
fn browser_controls(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    egui::Panel::top("rw_browser_controls")
        .frame(
            Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::symmetric(12, 10))
                .stroke(Stroke::new(1.0, theme::BORDER)),
        )
        .show(ui, |ui| {
            let browser = &mut state.browser;
            widgets::section_label(ui, "Address bar");
            let idle = !browser.fetching;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(idle && browser.can_back(), egui::Button::new("Back"))
                    .on_hover_text("Go back to the previous history entry")
                    .clicked()
                {
                    actions.push(UiAction::BrowserBack);
                }
                if ui
                    .add_enabled(idle && browser.can_forward(), egui::Button::new("Forward"))
                    .on_hover_text("Go forward to the next history entry")
                    .clicked()
                {
                    actions.push(UiAction::BrowserForward);
                }
                let can_reload = browser.snapshot.is_some() || browser.current_url.is_some();
                if ui
                    .add_enabled(idle && can_reload, egui::Button::new("Reload"))
                    .on_hover_text("Reload the current page (URL or inline HTML)")
                    .clicked()
                {
                    actions.push(UiAction::BrowserReload);
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Home"))
                    .on_hover_text("Load the built-in home page")
                    .clicked()
                {
                    actions.push(UiAction::BrowserHome);
                }

                let label = ui.label(RichText::new("URL").size(11.5).color(theme::MUTED));
                // Leave room for the Load and legacy "Fetch & render" buttons.
                let input_width = (ui.available_width() - 190.0).max(140.0);
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut browser.url_input)
                            .hint_text("https://example.com/")
                            .desired_width(input_width)
                            .font(egui::TextStyle::Monospace),
                    )
                    .labelled_by(label.id);
                // Enter in the focused address field is an alias for Load.
                let enter_pressed = (response.lost_focus() || response.has_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let fetching = browser.fetching;
                if ui
                    .add_enabled(!fetching, egui::Button::new("Load"))
                    .on_hover_text(
                        "Fetch this HTTP(S) URL with realwor-web's PageLoader (shared cookie jar) and add it to history; redirects update the tracked URL",
                    )
                    .clicked()
                    || (enter_pressed && !fetching)
                {
                    actions.push(UiAction::BrowserFetchUrl);
                }
                // The pre-navigation Browser tab called this button
                // "Fetch & render"; keep the label as an alias so existing
                // panel tests and muscle memory keep working.
                if ui
                    .add_enabled(
                        !fetching,
                        egui::Button::new(RichText::new("Fetch & render").size(11.0)).small(),
                    )
                    .on_hover_text("Load the URL in the address bar (same as Load)")
                    .clicked()
                {
                    actions.push(UiAction::BrowserFetchUrl);
                }
            });

            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                match &browser.current_url {
                    Some(url) => {
                        ui.add(
                            Label::new(
                                RichText::new(format!("Current URL: {url}"))
                                    .size(11.0)
                                    .color(theme::MUTED),
                            )
                            .wrap(),
                        );
                    }
                    None => {
                        let text = if browser.snapshot.is_some() {
                            "Current page: inline HTML (no document URL)".to_owned()
                        } else {
                            "Current page: none".to_owned()
                        };
                        ui.add(Label::new(RichText::new(text).size(11.0).color(theme::MUTED)));
                    }
                }
                if let (Some(requested), Some(current)) =
                    (&browser.requested_url, &browser.current_url)
                {
                    if requested != current {
                        ui.label(
                            RichText::new(format!("redirected from {requested}"))
                                .size(10.5)
                                .color(theme::FAINT),
                        );
                    }
                }
                if !browser.history.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "history {}/{} ({} back, {} forward)",
                            browser.history_index + 1,
                            browser.history.len(),
                            browser.history_index,
                            browser.history.len() - browser.history_index - 1
                        ))
                        .size(10.5)
                        .color(theme::FAINT),
                    );
                }
            });
            widgets::hint(
                ui,
                "Load follows HTTP/HTTPS with redirects and a shared cookie jar; Back/Forward/Reload/Home use the history below. Unsupported schemes are rejected before any network I/O, and a failed load keeps the previous snapshot.",
            );

            ui.add_space(6.0);
            egui::CollapsingHeader::new(
                RichText::new("HTML source — rendered locally by realwor-web")
                    .size(12.0)
                    .color(theme::TEXT),
            )
            .id_salt("rw_browser_html_header")
            .default_open(true)
            .show(ui, |ui| {
                crate::panels::input_frame().show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("rw_browser_html_scroll")
                        .max_height(120.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut browser.html_input)
                                    .code_editor()
                                    .desired_rows(6)
                                    .desired_width(f32::INFINITY),
                            )
                            .on_hover_text("HTML source to render with the in-house engine");
                        });
                });
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Render HTML"))
                        .on_hover_text(
                            "Parse, run scripts, cascade CSS, lay out and rasterize with realwor-web",
                        )
                        .clicked()
                    {
                        actions.push(UiAction::BrowserRenderHtml);
                    }
                    widgets::hint(
                        ui,
                        "Inline <style> and external <link>/<script src> resources are loaded by PageLoader (HTTP/HTTPS); a load failure keeps the previous snapshot. Scripts run in a live DOM.",
                    );
                });
            });

            ui.add_space(4.0);
            if browser.fetching {
                widgets::busy_marker(
                    ui,
                    &format!(
                        "loading {}",
                        browser.fetching_url.as_deref().unwrap_or("page")
                    ),
                );
            }
            if let Some(status) = &browser.status {
                let color = if browser.is_error {
                    theme::DANGER
                } else {
                    theme::MUTED
                };
                let (line, _) = widgets::truncate_chars(status, 260);
                ui.add(Label::new(RichText::new(line).size(11.0).color(color)).truncate());
            }
        });
}

/// Honest limits note at the bottom of the Browser tab.
fn browser_note(ui: &mut Ui) {
    egui::Panel::bottom("rw_browser_note")
        .frame(crate::panels::tab_footer_frame())
        .show(ui, |ui| {
            widgets::todo_note(
                ui,
                "Pending in the canvas: focus/caret/keyboard typing (text controls are editable in the Form controls panel instead), form submission/POST, event bubbling, flex/grid CSS, scrolling interaction and native <select> dropdowns. Engine limits: placeholder bitmap font, a JavaScript subset and `<base href>`. This is the in-house realwor-web engine, not a webview.",
            );
        });
}

/// Links, form controls and form data for the current document.
fn browser_side_panel(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    let links = state.browser.links.clone();
    let controls = state.browser.controls.clone();
    let form_entries = state.browser.form_entries.clone();
    let fetching = state.browser.fetching;
    let has_snapshot = state.browser.snapshot.is_some();

    egui::Panel::right("rw_browser_page_side")
        .resizable(true)
        .default_size(300.0)
        .min_size(240.0)
        .max_size(440.0)
        .frame(
            Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::same(10))
                .stroke(Stroke::new(1.0, theme::BORDER)),
        )
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("rw_browser_side_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    widgets::section_label(ui, "Page links");
                    if links.is_empty() {
                        widgets::hint(
                            ui,
                            if has_snapshot {
                                "The current page has no <a href> links."
                            } else {
                                "Load a page to see its links."
                            },
                        );
                    }
                    for link in &links {
                        link_row(ui, link, !fetching, actions);
                    }

                    ui.add_space(6.0);
                    widgets::hline(ui);
                    widgets::section_label(ui, "Form controls");
                    if controls.is_empty() {
                        widgets::hint(
                            ui,
                            if has_snapshot {
                                "The current page has no form controls."
                            } else {
                                "Load a page to see its form controls."
                            },
                        );
                    }
                    for control in &controls {
                        control_row(ui, control, !fetching, actions);
                    }

                    ui.add_space(6.0);
                    widgets::hline(ui);
                    widgets::section_label(ui, "Form data");
                    if form_entries.is_empty() {
                        widgets::hint(ui, "No named, enabled form controls with values.");
                    } else {
                        let body = form_entries
                            .iter()
                            .map(|(name, value)| format!("{name}={value}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        widgets::code_block(ui, &body);
                    }
                    widgets::hint(
                        ui,
                        "Canvas focus, caret and keyboard typing are pending. Text fields are editable here; checkboxes, radios, selects and buttons dispatch real DOM click/input/change events.",
                    );
                });
        });
}

/// One link in the Page links list. Both the visible text (when it differs from
/// the URL) and the resolved absolute URL are clickable; unresolved references
/// are shown with their resolution error and are not navigable.
fn link_row(ui: &mut Ui, link: &BrowserLink, enabled: bool, actions: &mut Vec<UiAction>) {
    ui.add_space(2.0);
    match (&link.url, &link.error) {
        (Some(url), _) => {
            let show_text = !link.text.is_empty() && link.text.as_str() != url.as_str();
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if show_text {
                        let (text, _) = widgets::truncate_chars(&link.text, 80);
                        if ui
                            .add(egui::Button::new(RichText::new(text).size(11.5)).small())
                            .on_hover_text(format!("Follow this link to {url}"))
                            .clicked()
                        {
                            actions.push(UiAction::BrowserClickNode(link.node));
                        }
                    }
                    if ui
                        .link(
                            RichText::new(url)
                                .size(10.5)
                                .monospace()
                                .color(theme::ACCENT),
                        )
                        .on_hover_text(format!("Follow this link to {url}"))
                        .clicked()
                    {
                        actions.push(UiAction::BrowserClickNode(link.node));
                    }
                });
            });
        }
        (None, error) => {
            let source = if link.text.is_empty() {
                link.href.as_str()
            } else {
                link.text.as_str()
            };
            let (source, _) = widgets::truncate_chars(source, 80);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(source).size(11.5).color(theme::TEXT));
                let detail = error
                    .clone()
                    .unwrap_or_else(|| format!("unresolved link {}", link.href));
                ui.label(RichText::new(detail).size(10.5).color(theme::DANGER));
            });
        }
    }
}

/// A tag like "text · q" or "submit: Send" for the Form controls panel.
fn control_tag(control: &BrowserControl) -> String {
    if control.name.is_empty() {
        format!("{}: {}", control.kind, control.label)
    } else {
        format!("{} · {}", control.kind, control.name)
    }
}

/// One form control row. Text-like inputs/textarea and select-one are editable
/// from here; checkboxes/radios/buttons dispatch real DOM `click` events. Any
/// other control type (hidden, file, range, select-multiple, ...) is shown as
/// its current value.
fn control_row(ui: &mut Ui, control: &BrowserControl, enabled: bool, actions: &mut Vec<UiAction>) {
    ui.push_id(("rw_browser_control", control.node), |ui| {
        let enabled = enabled && !control.disabled;
        let kind = control.kind.as_str();
        if let Some(checked) = control.checked {
            let mut checked = checked;
            let title = if control.label.is_empty() {
                control.kind.clone()
            } else {
                control.label.clone()
            };
            let changed = if kind == "radio" {
                ui.add_enabled(
                    enabled,
                    egui::RadioButton::new(checked, RichText::new(title).size(11.5)),
                )
                .changed()
            } else {
                ui.add_enabled(
                    enabled,
                    egui::Checkbox::new(&mut checked, RichText::new(title).size(11.5)),
                )
                .changed()
            };
            if changed {
                actions.push(UiAction::BrowserClickNode(control.node));
            }
            return;
        }
        match kind {
            "submit" | "reset" | "button" | "image" => {
                let title = if control.label.is_empty() {
                    "Button".to_owned()
                } else {
                    control.label.clone()
                };
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(RichText::new(title).size(11.5)).small(),
                    )
                    .clicked()
                {
                    actions.push(UiAction::BrowserClickNode(control.node));
                }
            }
            "select-one" => {
                ui.label(
                    RichText::new(control_tag(control))
                        .size(10.5)
                        .color(theme::MUTED),
                );
                let mut value = control.value.clone();
                egui::ComboBox::from_id_salt(("rw_browser_select", control.node))
                    .selected_text(if value.is_empty() {
                        "(none)".to_owned()
                    } else {
                        value.clone()
                    })
                    .show_ui(ui, |ui| {
                        for option in &control.options {
                            ui.selectable_value(&mut value, option.clone(), option);
                        }
                    });
                if value != control.value {
                    actions.push(UiAction::BrowserSetControlValue {
                        node: control.node,
                        value,
                    });
                }
            }
            "textarea" | "text" | "search" | "email" | "url" | "tel" | "password" | "number"
            | "date" | "datetime-local" | "month" | "time" | "week" => {
                let tag = ui.label(
                    RichText::new(control_tag(control))
                        .size(10.5)
                        .color(theme::MUTED),
                );
                let mut value = control.value.clone();
                let mut edit = egui::TextEdit::singleline(&mut value).desired_width(150.0);
                if kind == "password" {
                    edit = edit.password(true);
                }
                let response = ui.add_enabled(enabled, edit).labelled_by(tag.id);
                if response.changed() {
                    actions.push(UiAction::BrowserSetControlValue {
                        node: control.node,
                        value,
                    });
                }
            }
            _ => {
                // Read-only fallback: hidden inputs, file/range/color inputs,
                // select-multiple and any future control type are shown with
                // their current value rather than a fake editor.
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(control_tag(control))
                            .size(10.5)
                            .color(theme::MUTED),
                    );
                    let (value, _) = widgets::truncate_chars(&control.value, 48);
                    ui.label(
                        RichText::new(if value.is_empty() {
                            "(empty)".to_owned()
                        } else {
                            value
                        })
                        .size(11.0)
                        .color(theme::TEXT),
                    );
                });
            }
        }
    });
}

/// The rendered realwor-web snapshot, clickable over link layout boxes.
fn browser_viewport(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            let needs_texture = state.browser.snapshot.is_some()
                && (state.browser.texture.is_none()
                    || state.browser.texture_rev != state.browser.snapshot_rev);
            if needs_texture {
                let (image, revision) = {
                    let browser = &state.browser;
                    let snapshot = browser
                        .snapshot
                        .as_ref()
                        .expect("checked snapshot presence above");
                    (
                        egui::ColorImage::from_rgba_unmultiplied(
                            [snapshot.frame.width as usize, snapshot.frame.height as usize],
                            &snapshot.frame.pixels,
                        ),
                        browser.snapshot_rev,
                    )
                };
                let texture = ui.ctx().load_texture(
                    format!("rw_browser_snapshot_{revision}"),
                    image,
                    egui::TextureOptions::NEAREST,
                );
                state.browser.texture = Some(texture);
                state.browser.texture_rev = revision;
            }

            let browser = &state.browser;
            match (&browser.snapshot, &browser.texture) {
                (Some(snapshot), Some(texture)) => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        widgets::badge(
                            ui,
                            "realwor-web snapshot",
                            theme::ACCENT,
                            theme::ACCENT_SOFT,
                        );
                        let (title, _) = widgets::truncate_chars(&snapshot.title, 60);
                        ui.label(RichText::new(title).size(12.5).strong().color(theme::TEXT));
                        ui.label(
                            RichText::new(format!(
                                "{}×{} px · {} display items · {} external resource(s) · JS {}",
                                snapshot.frame.width,
                                snapshot.frame.height,
                                snapshot.display_items,
                                snapshot.resources_loaded,
                                if snapshot.js_error.is_some() {
                                    "error"
                                } else {
                                    "ok / none"
                                }
                            ))
                            .size(11.0)
                            .color(theme::FAINT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("source: {}", snapshot.source))
                                    .size(10.5)
                                    .color(theme::FAINT),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::both()
                        .id_salt("rw_browser_viewport_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let width = snapshot.frame.width as f32;
                            let height = snapshot.frame.height as f32;
                            let available = ui.available_width().max(240.0);
                            let scale = (available / width).clamp(0.3, 1.0);
                            let size = egui::vec2(width * scale, height * scale);
                            let response = ui.add(
                                egui::Image::new((texture.id(), size))
                                    .corner_radius(4)
                                    .fit_to_exact_size(size)
                                    .sense(egui::Sense::click()),
                            );
                            // Hit-test against the engine's link layout boxes
                            // (CSS pixel coordinates) mapped through the
                            // displayed image scale. No pixel guessing.
                            let hover_target = response.hover_pos().and_then(|pos| {
                                let local = pos - response.rect.min;
                                browser.hit_test(local.x / scale, local.y / scale)
                            });
                            let response = if hover_target.is_some() {
                                response.on_hover_cursor(egui::CursorIcon::PointingHand)
                            } else {
                                response
                            };
                            if response.clicked() && !browser.fetching {
                                if let Some(pos) = response.interact_pointer_pos() {
                                    let local = pos - response.rect.min;
                                    if let Some(node) = browser
                                        .hit_test(local.x / scale, local.y / scale)
                                    {
                                        actions.push(UiAction::BrowserClickNode(node));
                                    }
                                }
                            }
                            if snapshot.cropped {
                                widgets::hint(
                                    ui,
                                    "Page taller than the 2400 px snapshot cap; the frame is cropped here.",
                                );
                            }
                            if let Some(error) = &snapshot.js_error {
                                ui.add(
                                    Label::new(
                                        RichText::new(format!("JavaScript error: {error}"))
                                            .size(11.5)
                                            .color(theme::DANGER),
                                    )
                                    .wrap(),
                                );
                            }
                            if !snapshot.js_output.is_empty() {
                                widgets::section_label(ui, "JS console output");
                                widgets::code_block(ui, &snapshot.js_output.join("\n"));
                            }
                        });
                    if !browser.links.is_empty() {
                        widgets::hint(
                            ui,
                            "Click a link directly on the page (hit-tested against layout boxes) or pick it in the Page links list.",
                        );
                    }
                }
                _ => {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("No browser snapshot yet")
                                .size(16.0)
                                .strong()
                                .color(theme::MUTED),
                        );
                        widgets::hint(
                            ui,
                            "Enter an http:// or https:// URL above and press Load, or render the HTML source, to produce a realwor-web frame.",
                        );
                    });
                }
            }
        });
}
