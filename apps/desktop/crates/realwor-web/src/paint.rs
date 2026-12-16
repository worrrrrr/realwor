//! Style-to-display-list conversion.
//!
//! This is the boundary between layout and rendering backends. The same
//! display list can be consumed by the CPU rasterizer for headless snapshots
//! or by a future GPU backend.

use std::sync::Arc;

use crate::color::Color;
use crate::font::{FontContext, ShapedText};
use crate::image::ImageResource;
use crate::layout::{BoxKind, ControlKind, LayoutBox, LayoutResult, Rect};
use crate::style::ComputedStyle;

/// One drawing command.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    Rect {
        rect: Rect,
        color: Color,
    },
    Text {
        rect: Rect,
        text: String,
        color: Color,
        font_size: f32,
    },
    /// A run of text shaped with real font metrics: glyph ids, kernel
    /// positions and anti-aliased vector coverage bitmaps. Produced by
    /// [`DisplayList::build`] when the layout was made with
    /// [`LayoutEngine::layout_with_fonts`], or by
    /// [`DisplayList::build_with_fonts`] for control labels/alt text. The
    /// rasterizer draws the glyph coverage with clipping to `rect`.
    ShapedText {
        rect: Rect,
        text: String,
        color: Color,
        font_size: f32,
        shaped: Arc<ShapedText>,
    },
    /// A decoded image blitted into `rect` (the image's content box). The
    /// rasterizer scales the pixels to fit and alpha-blends them; backends
    /// that cannot draw images may ignore this variant.
    Image {
        rect: Rect,
        image: Arc<ImageResource>,
    },
}

/// A backend-agnostic display list in viewport pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayList {
    pub width: u32,
    pub height: u32,
    pub items: Vec<DisplayItem>,
}

impl DisplayList {
    /// Build a display list from a laid-out document.
    pub fn build(layout: &LayoutResult) -> Self {
        Self::build_inner(layout, None)
    }

    /// Build a display list, shaping text that layout did not already shape
    /// (form-control labels, alt text, broken-image markers) with `fonts`.
    ///
    /// For shaped text runs produced by layout, prefer laying out with
    /// [`LayoutEngine::layout_with_fonts`] so that line breaking and box
    /// widths use the same real metrics. If `fonts` has no fonts this is
    /// equivalent to [`DisplayList::build`].
    pub fn build_with_fonts(layout: &LayoutResult, fonts: &FontContext) -> Self {
        if fonts.has_fonts() {
            Self::build_inner(layout, Some(fonts))
        } else {
            Self::build(layout)
        }
    }

    fn build_inner(layout: &LayoutResult, fonts: Option<&FontContext>) -> Self {
        let width = layout.viewport.width.max(1.0).ceil() as u32;
        let height = layout.viewport.height.max(1.0).ceil() as u32;
        let mut items = Vec::new();
        paint_box(&layout.root, &mut items, fonts);
        Self {
            width,
            height,
            items,
        }
    }

    pub fn rects(&self) -> impl Iterator<Item = &DisplayItem> {
        self.items
            .iter()
            .filter(|item| matches!(item, DisplayItem::Rect { .. }))
    }

    pub fn texts(&self) -> impl Iterator<Item = &DisplayItem> {
        self.items.iter().filter(|item| {
            matches!(
                item,
                DisplayItem::Text { .. } | DisplayItem::ShapedText { .. }
            )
        })
    }

    pub fn images(&self) -> impl Iterator<Item = &DisplayItem> {
        self.items
            .iter()
            .filter(|item| matches!(item, DisplayItem::Image { .. }))
    }
}

fn paint_box(layout: &LayoutBox, items: &mut Vec<DisplayItem>, fonts: Option<&FontContext>) {
    let is_text = matches!(layout.kind, BoxKind::Text { .. });
    if !is_text {
        if let Some(color) = background_color(&layout.style) {
            if color.a > 0 && layout.rect.width > 0.0 && layout.rect.height > 0.0 {
                items.push(DisplayItem::Rect {
                    rect: layout.rect,
                    color,
                });
            }
        }
        push_borders(layout, items);
    }

    if let BoxKind::Text { text } = &layout.kind {
        if !text.is_empty() && layout.rect.width > 0.0 && layout.rect.height > 0.0 {
            let color = text_color(&layout.style);
            let size = font_size(&layout.style);
            match &layout.shaped {
                Some(shaped) if !shaped.is_bitmap_fallback() => {
                    // The layout box is the line box (CSS line-height). Vector
                    // glyph ink may legitimately extend below it (descenders
                    // when the font's ascent+descent exceed line-height), so
                    // the paint clip box grows downward to the run's descent.
                    // The baseline stays relative to `layout.rect.y`.
                    let clip_height = layout.rect.height.max(shaped.baseline + shaped.descent);
                    items.push(DisplayItem::ShapedText {
                        rect: Rect {
                            height: clip_height,
                            ..layout.rect
                        },
                        text: text.clone(),
                        color,
                        font_size: size,
                        shaped: Arc::clone(shaped),
                    });
                }
                _ => items.push(DisplayItem::Text {
                    rect: layout.rect,
                    text: text.clone(),
                    color,
                    font_size: size,
                }),
            }
        }
    }

    if let BoxKind::Image { alt, resource, .. } = &layout.kind {
        match resource {
            Some(image) => {
                let rect = layout.content_rect;
                if rect.width > 0.0 && rect.height > 0.0 {
                    items.push(DisplayItem::Image {
                        rect,
                        image: Arc::clone(image),
                    });
                }
            }
            None => paint_broken_image(layout, alt, items, fonts),
        }
    }

    if let BoxKind::Control {
        kind,
        text,
        checked,
        disabled,
    } = &layout.kind
    {
        paint_control(layout, *kind, text, *checked, *disabled, items, fonts);
    }

    for child in &layout.children {
        paint_box(child, items, fonts);
    }
}

/// Push a label/marker text item, shaping it with `fonts` when available.
/// `rect.height` is used as the line-box height for baseline placement.
#[allow(clippy::too_many_arguments)]
fn push_label(
    items: &mut Vec<DisplayItem>,
    fonts: Option<&FontContext>,
    rect: Rect,
    text: String,
    color: Color,
    font_size: f32,
    style: &ComputedStyle,
) {
    if let Some(fonts) = fonts {
        let shaped = Arc::new(fonts.shape_for_style(&text, style, rect.height.max(1.0)));
        if !shaped.is_bitmap_fallback() {
            items.push(DisplayItem::ShapedText {
                rect,
                text,
                color,
                font_size,
                shaped,
            });
            return;
        }
    }
    items.push(DisplayItem::Text {
        rect,
        text,
        color,
        font_size,
    });
}

/// Paint the default (user-agent) appearance of a form control: a white or
/// light-gray box with a gray one-pixel outline and its label/value text.
/// Checkboxes and radios are a small outlined square with an "x" marker when
/// checked. Disabled controls use a muted outline and text color.
fn paint_control(
    layout: &LayoutBox,
    kind: ControlKind,
    text: &str,
    checked: bool,
    disabled: bool,
    items: &mut Vec<DisplayItem>,
    fonts: Option<&FontContext>,
) {
    let rect = layout.content_rect;
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let size = font_size(&layout.style);
    let outline = if disabled {
        Color::rgb(0x9C, 0xA3, 0xAF)
    } else {
        Color::rgb(0x60, 0x6B, 0x7B)
    };
    let background = match kind {
        ControlKind::Checkbox | ControlKind::Radio => Color::rgb(0xFF, 0xFF, 0xFF),
        ControlKind::SubmitButton | ControlKind::Button => Color::rgb(0xE5, 0xE7, 0xEB),
        _ => Color::rgb(0xFF, 0xFF, 0xFF),
    };
    items.push(DisplayItem::Rect {
        rect,
        color: background,
    });
    push_outline(rect, outline, items);

    let color = if disabled {
        Color::rgb(0x9C, 0xA3, 0xAF)
    } else {
        text_color(&layout.style)
    };

    match kind {
        ControlKind::Checkbox | ControlKind::Radio => {
            if checked {
                let glyph_width = (size * 0.5).max(1.0);
                let glyph_height = size;
                push_label(
                    items,
                    fonts,
                    Rect {
                        x: rect.x + ((rect.width - glyph_width) * 0.5).max(0.0),
                        y: rect.y + ((rect.height - glyph_height) * 0.5).max(0.0),
                        width: glyph_width + 0.5,
                        height: glyph_height,
                    },
                    "x".to_string(),
                    color,
                    size,
                    &layout.style,
                );
            }
        }
        _ => {
            let label = if kind == ControlKind::Select {
                format!("{text} v")
            } else {
                text.to_string()
            };
            if !label.is_empty() {
                let label_height = if fonts.is_some() {
                    crate::font::line_height_for(&layout.style).min(rect.height)
                } else {
                    rect.height.min(size)
                };
                push_label(
                    items,
                    fonts,
                    Rect {
                        x: rect.x + 4.0,
                        y: rect.y + ((rect.height - label_height) * 0.5).max(0.0),
                        width: (rect.width - 8.0).max(0.0),
                        height: label_height,
                    },
                    label,
                    color,
                    size,
                    &layout.style,
                );
            }
        }
    }
}

/// Broken/unloaded image: a light placeholder with a one-pixel outline, then
/// the alt text if there is one or an "x" marker otherwise. Nothing here
/// fakes image pixels; the indicator is visibly a placeholder.
fn paint_broken_image(
    layout: &LayoutBox,
    alt: &str,
    items: &mut Vec<DisplayItem>,
    fonts: Option<&FontContext>,
) {
    let rect = layout.content_rect;
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let outline = Color::rgb(0x94, 0xA3, 0xB8);
    items.push(DisplayItem::Rect {
        rect,
        color: Color::rgb(0xE8, 0xEC, 0xF2),
    });
    push_outline(rect, outline, items);

    let size = font_size(&layout.style);
    if !alt.is_empty() {
        push_label(
            items,
            fonts,
            Rect {
                x: rect.x + 2.0,
                y: rect.y,
                width: (rect.width - 2.0).max(0.0),
                height: rect.height,
            },
            alt.to_string(),
            text_color(&layout.style),
            size,
            &layout.style,
        );
    } else {
        // No alt text: a centered "x" marker identifies the broken image.
        let glyph_width = size * 0.5;
        push_label(
            items,
            fonts,
            Rect {
                x: rect.x + ((rect.width - glyph_width) * 0.5).max(0.0),
                y: rect.y + ((rect.height - size) * 0.5).max(0.0),
                width: glyph_width + 0.5,
                height: size,
            },
            "x".to_string(),
            outline,
            size,
            &layout.style,
        );
    }
}

fn push_outline(rect: Rect, color: Color, items: &mut Vec<DisplayItem>) {
    let thickness = rect.width.min(rect.height).min(1.0);
    if thickness <= 0.0 {
        return;
    }
    items.push(DisplayItem::Rect {
        rect: Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: thickness,
        },
        color,
    });
    items.push(DisplayItem::Rect {
        rect: Rect {
            x: rect.x,
            y: rect.y + rect.height - thickness,
            width: rect.width,
            height: thickness,
        },
        color,
    });
    items.push(DisplayItem::Rect {
        rect: Rect {
            x: rect.x,
            y: rect.y,
            width: thickness,
            height: rect.height,
        },
        color,
    });
    items.push(DisplayItem::Rect {
        rect: Rect {
            x: rect.x + rect.width - thickness,
            y: rect.y,
            width: thickness,
            height: rect.height,
        },
        color,
    });
}

fn push_borders(layout: &LayoutBox, items: &mut Vec<DisplayItem>) {
    let rect = layout.rect;
    let top = border_color(&layout.style, "border-top-color");
    let right = border_color(&layout.style, "border-right-color");
    let bottom = border_color(&layout.style, "border-bottom-color");
    let left = border_color(&layout.style, "border-left-color");

    if layout.border.top > 0.0 && top.a > 0 {
        items.push(DisplayItem::Rect {
            rect: Rect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: layout.border.top,
            },
            color: top,
        });
    }
    if layout.border.bottom > 0.0 && bottom.a > 0 {
        items.push(DisplayItem::Rect {
            rect: Rect {
                x: rect.x,
                y: rect.y + rect.height - layout.border.bottom,
                width: rect.width,
                height: layout.border.bottom,
            },
            color: bottom,
        });
    }
    if layout.border.left > 0.0 && left.a > 0 {
        items.push(DisplayItem::Rect {
            rect: Rect {
                x: rect.x,
                y: rect.y,
                width: layout.border.left,
                height: rect.height,
            },
            color: left,
        });
    }
    if layout.border.right > 0.0 && right.a > 0 {
        items.push(DisplayItem::Rect {
            rect: Rect {
                x: rect.x + rect.width - layout.border.right,
                y: rect.y,
                width: layout.border.right,
                height: rect.height,
            },
            color: right,
        });
    }
}

fn background_color(style: &ComputedStyle) -> Option<Color> {
    if let Some(value) = style.get("background-color") {
        return Color::parse(value);
    }
    style.get("background").and_then(parse_first_color)
}

fn border_color(style: &ComputedStyle, longhand: &str) -> Color {
    if let Some(value) = style.get(longhand) {
        if let Some(color) = parse_first_color(value) {
            return color;
        }
    }
    if let Some(value) = style.get("border-color") {
        if let Some(color) = parse_first_color(value) {
            return color;
        }
    }
    if let Some(value) = style.get("border") {
        if let Some(color) = parse_first_color(value) {
            return color;
        }
    }
    text_color(style)
}

fn text_color(style: &ComputedStyle) -> Color {
    style
        .get("color")
        .and_then(Color::parse)
        .unwrap_or(Color::BLACK)
}

fn parse_first_color(value: &str) -> Option<Color> {
    if let Some(color) = Color::parse(value) {
        return Some(color);
    }
    for token in value.split_ascii_whitespace() {
        if let Some(color) = Color::parse(token) {
            return Some(color);
        }
    }
    None
}

fn font_size(style: &ComputedStyle) -> f32 {
    style
        .get("font-size")
        .and_then(|value| value.trim().strip_suffix("px"))
        .and_then(|value| value.trim().parse::<f32>().ok())
        .unwrap_or(16.0)
        .max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::dom::Document;
    use crate::image::{ImageResource, ImageStatus};
    use crate::layout::LayoutEngine;
    use crate::style::StyleResolver;

    fn bundled_fonts() -> crate::font::FontContext {
        crate::font::FontContext::from_font_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("fonts")
                .join("NotoSans-Regular.ttf"),
        )
        .expect("bundled OFL font loads")
    }

    #[test]
    fn builds_background_border_and_text_items() {
        let document = Document::parse("<body><div class=\"box\">Hi</div></body>").unwrap();
        let styles = StyleResolver::from_css(
            "html, body { margin: 0; } .box { width: 100px; height: 50px; margin: 10px; background-color: red; border: 2px solid blue; color: white; font-size: 8px; }",
        )
        .compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 200.0);
        let display = DisplayList::build(&layout);
        assert_eq!(display.width, 200);
        assert!(display.height >= 50);

        let red = display
            .rects()
            .any(|item| matches!(item, DisplayItem::Rect { color, .. } if *color == Color::RED));
        let blue = display
            .rects()
            .any(|item| matches!(item, DisplayItem::Rect { color, .. } if *color == Color::BLUE));
        assert!(red, "background red rectangle missing");
        assert!(blue, "border blue rectangle missing");
        assert!(display.texts().any(|item| {
            matches!(item, DisplayItem::Text { text, color, .. } if text == "Hi" && *color == Color::WHITE)
        }));
    }

    #[test]
    fn parses_background_shorthand_and_border_color() {
        assert_eq!(
            parse_first_color("1px solid #123456"),
            Some(Color::rgb(0x12, 0x34, 0x56))
        );
        assert_eq!(parse_first_color("red"), Some(Color::RED));
        assert_eq!(parse_first_color("no-color-here"), None);
    }

    #[test]
    fn builds_image_display_item_with_decoded_pixels() {
        let mut document =
            Document::parse("<body><img id=\"pic\" src=\"pic.png\" alt=\"Pixel\"></body>").unwrap();
        let pic = document.find_by_id("pic").unwrap();
        let resource = ImageResource::from_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap();
        document.set_image(
            pic,
            ImageStatus::loaded("https://example.com/pic.png", resource),
        );
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 100.0);
        let display = DisplayList::build(&layout);

        assert_eq!(display.images().count(), 1);
        let image_item = display.images().next().unwrap();
        match image_item {
            DisplayItem::Image { rect, image } => {
                assert_eq!(
                    *rect,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 2.0,
                        height: 2.0
                    }
                );
                assert_eq!(image.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
                assert_eq!(image.pixel(1, 1), Some(Color::rgb(255, 255, 255)));
            }
            other => panic!("expected an image display item, got {other:?}"),
        }
    }

    #[test]
    fn broken_images_paint_placeholder_and_alt_text_instead_of_pixels() {
        let mut document = Document::parse(
            "<body><img id=\"alt\" src=\"missing.png\" alt=\"Alt\"><img id=\"plain\" src=\"missing.png\"></body>",
        )
        .unwrap();
        let alt = document.find_by_id("alt").unwrap();
        document.set_image(
            alt,
            ImageStatus::failed(
                Some("https://example.com/missing.png".to_string()),
                "HTTP 404",
            ),
        );
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 100.0);
        let display = DisplayList::build(&layout);

        assert_eq!(
            display.images().count(),
            0,
            "broken images must not emit fake image pixels"
        );
        let texts: Vec<&str> = display
            .texts()
            .filter_map(|item| match item {
                DisplayItem::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["Alt", "x"], "alt text and the broken marker");

        // Each broken image: one placeholder fill + a four-rect outline.
        assert_eq!(display.rects().count(), 10);
        let placeholder = Color::rgb(0xE8, 0xEC, 0xF2);
        let outline = Color::rgb(0x94, 0xA3, 0xB8);
        assert!(display
            .rects()
            .any(|item| matches!(item, DisplayItem::Rect { color, .. } if *color == placeholder)));
        assert!(display
            .rects()
            .any(|item| matches!(item, DisplayItem::Rect { color, .. } if *color == outline)));
    }

    #[test]
    fn form_controls_lay_out_as_boxes_and_paint_labels_and_markers() {
        let document = Document::parse(
            "<body><form>\
             <input id=\"name\" type=\"text\" value=\"Ada\">\
             <input id=\"pw\" type=\"password\" value=\"secret\">\
             <input id=\"agree\" type=\"checkbox\" checked>\
             <input id=\"hidden\" type=\"hidden\" value=\"x\">\
             <button id=\"go\">Go</button>\
             <button id=\"plain\" type=\"button\">Plain</button>\
             <input id=\"submit\" type=\"submit\" value=\"Send\">\
             <textarea id=\"bio\">hello</textarea>\
             <select id=\"sel\"><option value=\"a\">A</option><option value=\"b\" selected>B</option></select>\
             </form></body>",
        )
        .unwrap();
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 400.0);

        let name = document.find_by_id("name").unwrap();
        let name_box = layout.root.find_node(name).expect("text input layout box");
        assert!(matches!(
            name_box.kind,
            BoxKind::Control {
                kind: ControlKind::TextInput,
                ..
            }
        ));
        assert!(name_box.rect.width >= 160.0 && name_box.rect.height > 0.0);

        let pw = document.find_by_id("pw").unwrap();
        assert!(matches!(
            layout.root.find_node(pw).unwrap().kind,
            BoxKind::Control {
                kind: ControlKind::PasswordInput,
                ..
            }
        ));
        let agree = document.find_by_id("agree").unwrap();
        assert!(matches!(
            layout.root.find_node(agree).unwrap().kind,
            BoxKind::Control {
                kind: ControlKind::Checkbox,
                checked: true,
                ..
            }
        ));
        let go = document.find_by_id("go").unwrap();
        let go_box = layout.root.find_node(go).unwrap();
        assert!(matches!(
            go_box.kind,
            BoxKind::Control {
                kind: ControlKind::SubmitButton,
                ..
            }
        ));
        assert!(go_box.rect.width > 24.0);
        let plain = document.find_by_id("plain").unwrap();
        assert!(matches!(
            layout.root.find_node(plain).unwrap().kind,
            BoxKind::Control {
                kind: ControlKind::Button,
                ..
            }
        ));
        let hidden = document.find_by_id("hidden").unwrap();
        assert!(
            layout.root.find_node(hidden).is_none(),
            "type=hidden inputs must not produce a layout box"
        );

        let display = DisplayList::build(&layout);
        let texts: Vec<&str> = display
            .texts()
            .filter_map(|item| match item {
                DisplayItem::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Ada"), "text input value: {texts:?}");
        assert!(texts.contains(&"******"), "password mask: {texts:?}");
        assert!(texts.contains(&"Go"), "button label: {texts:?}");
        assert!(texts.contains(&"Plain"), "button label: {texts:?}");
        assert!(texts.contains(&"Send"), "submit label: {texts:?}");
        assert!(texts.contains(&"hello"), "textarea value: {texts:?}");
        assert!(
            texts.iter().any(|text| text.starts_with("B ")),
            "select label: {texts:?}"
        );
        assert!(texts.contains(&"x"), "checked checkbox marker: {texts:?}");
        // One background + four outline rects per painted control, at least.
        assert!(display.rects().count() >= 7 * 5);
    }

    #[test]
    fn shaped_layout_emits_shaped_text_display_items() {
        let fonts = bundled_fonts();
        let document = Document::parse("<body><p>Hello</p></body>").unwrap();
        let styles = StyleResolver::from_css(
            "html, body, p { margin: 0; } p { font-size: 20px; color: black; background-color: white; }",
        )
        .compute(&document);
        let layout = LayoutEngine::layout_with_fonts(&document, &styles, 200.0, &fonts);
        let display = DisplayList::build(&layout);

        let shaped_items: Vec<&DisplayItem> = display
            .items
            .iter()
            .filter(|item| matches!(item, DisplayItem::ShapedText { .. }))
            .collect();
        assert_eq!(
            shaped_items.len(),
            1,
            "one shaped text run for <p>Hello</p>"
        );
        assert_eq!(display.texts().count(), 1);
        match shaped_items[0] {
            DisplayItem::ShapedText {
                rect,
                text,
                color,
                font_size,
                shaped,
            } => {
                assert_eq!(text, "Hello");
                assert_eq!(*color, Color::BLACK);
                assert_eq!(*font_size, 20.0);
                assert!(!shaped.is_bitmap_fallback());
                assert!(shaped.glyph_count() >= 5);
                assert_eq!(rect.width, shaped.width);
                // The clip box includes the run's descent below the line box.
                assert!(rect.height >= shaped.baseline + shaped.descent);
                assert_eq!(rect.x, 0.0);
                assert_eq!(rect.y, 0.0);
            }
            other => panic!("expected shaped text, got {other:?}"),
        }
    }

    #[test]
    fn build_with_fonts_shapes_control_labels_and_alt_text() {
        let fonts = bundled_fonts();
        let document = Document::parse(
            "<body><button>Go</button><input type=\"text\" value=\"Ada\"><img src=\"missing.png\" alt=\"Alt\"></body>",
        )
        .unwrap();
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let layout = LayoutEngine::layout_with_fonts(&document, &styles, 400.0, &fonts);

        let display = DisplayList::build_with_fonts(&layout, &fonts);
        let labels: Vec<String> = display
            .texts()
            .map(|item| match item {
                DisplayItem::ShapedText {
                    text, shaped, rect, ..
                } => {
                    assert!(
                        !shaped.is_bitmap_fallback(),
                        "label {text:?} must be shaped"
                    );
                    assert!(rect.width > 0.0 && rect.height > 0.0);
                    text.clone()
                }
                other => panic!("expected shaped label text, got {other:?}"),
            })
            .collect();
        for expected in ["Go", "Ada", "Alt"] {
            assert!(
                labels.iter().any(|label| label == expected),
                "missing shaped label {expected:?} in {labels:?}"
            );
        }

        // The same layout painted without a font context keeps plain Text.
        let plain = DisplayList::build(&layout);
        assert!(plain
            .texts()
            .all(|item| matches!(item, DisplayItem::Text { .. })));
        assert_eq!(plain.texts().count(), labels.len());
    }
}
