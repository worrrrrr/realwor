//! Block and inline layout foundation.
//!
//! This milestone implements a real CSS box model for block flow:
//! margins, padding, borders, auto/explicit widths, heights, text wrapping and
//! inline content flattening. Inline element boxes are not materialized yet;
//! their text runs are laid out with the inline element's computed style.
//! `<img>` elements are replaced boxes: their intrinsic size comes from the
//! decoded [`crate::image::ImageResource`] recorded on the document, explicit
//! CSS `width`/`height` (or the HTML `width`/`height` presentational hints)
//! override it, and broken/unloaded images fall back to alt text or a small
//! placeholder box. Images work both as inline replaced elements (the
//! default) and as block boxes via `display: block`. Image sizing honors
//! `px`/`%` CSS widths, `px` CSS heights and HTML `width`/`height` hints;
//! percentage heights, `min`/`max` sizes and `object-fit` are not implemented.
//! Inline images are top-aligned within their line box (text baseline
//! alignment is approximate).
//!
//! Text metrics default to deterministic placeholders (50% of font-size per
//! glyph, 25% for ASCII whitespace) for API/test compatibility. When a
//! [`FontContext`] is supplied through [`LayoutEngine::layout_with_fonts`],
//! line breaking and box widths use real shaped advances, text boxes record
//! the shaped glyph run in [`LayoutBox::shaped`], and the display list /
//! rasterizer draw vector glyphs. The placeholder path is still used when the
//! context has no fonts; wrapping rules are unchanged.

use std::collections::HashMap;
use std::sync::Arc;

use crate::dom::{Document, NodeId, NodeKind};
use crate::font::{FontContext, ShapedText};
use crate::image::{ImageResource, ImageStatus};
use crate::style::ComputedStyle;

/// A two-dimensional size in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// An axis-aligned rectangle in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Four CSS edges (margins, borders or padding).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

/// What kind of layout box this is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoxKind {
    Document,
    Block,
    Text {
        text: String,
    },
    /// A replaced image box. `resource` is `Some` when the image decoded and
    /// `None` for broken/unloaded images, which paint as alt text plus a
    /// broken-image placeholder instead of pixels.
    Image {
        src: Option<String>,
        alt: String,
        resource: Option<Arc<ImageResource>>,
    },
    /// A form control replaced box (`<input>`, `<button>`, `<textarea>`,
    /// `<select>`). `text` is the label/value drawn inside the control;
    /// checkbox and radio controls draw a small square marker instead of
    /// laying out their (nonexistent) children.
    Control {
        kind: ControlKind,
        text: String,
        checked: bool,
        disabled: bool,
    },
}

/// The rendering category of a form control box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    TextInput,
    PasswordInput,
    Checkbox,
    Radio,
    SubmitButton,
    Button,
    Textarea,
    Select,
}

/// One laid-out box in a border-box coordinate system.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutBox {
    pub node: Option<NodeId>,
    pub kind: BoxKind,
    /// Border box in viewport coordinates.
    pub rect: Rect,
    /// Content box (inside border and padding) in viewport coordinates.
    pub content_rect: Rect,
    pub margin: Edges,
    pub border: Edges,
    pub padding: Edges,
    pub style: ComputedStyle,
    pub children: Vec<LayoutBox>,
    /// Shaped glyph run for a `BoxKind::Text` box when layout ran with a
    /// [`FontContext`] that has fonts. `None` means the text box uses the
    /// legacy placeholder metrics and `font8x8` bitmap rendering.
    pub shaped: Option<Arc<ShapedText>>,
}

impl LayoutBox {
    /// Depth-first search for the layout box belonging to a DOM node.
    pub fn find_node(&self, node: NodeId) -> Option<&LayoutBox> {
        if self.node == Some(node) {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_node(node) {
                return Some(found);
            }
        }
        None
    }
}

/// Result of laying out a document.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutResult {
    pub viewport: Size,
    pub root: LayoutBox,
}

/// Stateless layout facade.
#[derive(Debug, Clone, Copy, Default)]
pub struct LayoutEngine;

impl LayoutEngine {
    /// Lay out with placeholder text metrics (the historical behavior).
    pub fn layout(
        document: &Document,
        styles: &HashMap<NodeId, ComputedStyle>,
        viewport_width: f32,
    ) -> LayoutResult {
        Self::layout_with_shaper(document, styles, viewport_width, &TextMetrics::Placeholder)
    }

    /// Lay out using real shaped text metrics from `fonts`.
    ///
    /// If `fonts` has no fonts this is equivalent to [`LayoutEngine::layout`]
    /// (placeholder metrics, no shaped runs). Wrapping rules are unchanged:
    /// line breaks are taken before a character whose measured advance would
    /// overflow, and whitespace at the start of a new line is dropped.
    pub fn layout_with_fonts(
        document: &Document,
        styles: &HashMap<NodeId, ComputedStyle>,
        viewport_width: f32,
        fonts: &FontContext,
    ) -> LayoutResult {
        let metrics = TextMetrics::Fonts {
            context: fonts,
            available: fonts.has_fonts(),
        };
        Self::layout_with_shaper(document, styles, viewport_width, &metrics)
    }

    fn layout_with_shaper(
        document: &Document,
        styles: &HashMap<NodeId, ComputedStyle>,
        viewport_width: f32,
        metrics: &TextMetrics<'_>,
    ) -> LayoutResult {
        let root_id = document.root();
        let fallback = block_style();
        let root_style = styles.get(&root_id).unwrap_or(&fallback);
        let root = build_block(
            document,
            styles,
            root_id,
            root_style,
            0.0,
            0.0,
            viewport_width.max(0.0),
            true,
            metrics,
        );
        LayoutResult {
            viewport: Size {
                width: viewport_width.max(0.0),
                height: root.rect.height,
            },
            root,
        }
    }
}

/// Where text measurements come from for one layout pass.
enum TextMetrics<'a> {
    /// Legacy deterministic placeholder metrics (no shaping).
    Placeholder,
    /// Real shaped metrics; `available` is false when the context has no
    /// fonts, in which case the placeholder metrics are used.
    Fonts {
        context: &'a FontContext,
        available: bool,
    },
}

impl TextMetrics<'_> {
    fn active(&self) -> Option<&FontContext> {
        match self {
            TextMetrics::Fonts {
                context,
                available: true,
            } => Some(context),
            _ => None,
        }
    }

    fn char_advance(&self, ch: char, style: &ComputedStyle) -> f32 {
        match self.active() {
            Some(fonts) => {
                let width = fonts.char_advance_for_style(ch, style);
                if width.is_finite() && width >= 0.0 {
                    width
                } else {
                    measure_char(ch, style)
                }
            }
            None => measure_char(ch, style),
        }
    }

    fn text_width(&self, text: &str, style: &ComputedStyle) -> f32 {
        match self.active() {
            Some(fonts) => {
                let width = fonts.measure_for_style(text, style);
                if width.is_finite() && width >= 0.0 {
                    width
                } else {
                    text.chars().map(|ch| measure_char(ch, style)).sum()
                }
            }
            None => text.chars().map(|ch| measure_char(ch, style)).sum(),
        }
    }

    fn shape(
        &self,
        text: &str,
        style: &ComputedStyle,
        line_height: f32,
    ) -> Option<Arc<ShapedText>> {
        self.active()
            .map(|fonts| Arc::new(fonts.shape_for_style(text, style, line_height)))
    }
}

fn block_style() -> ComputedStyle {
    let mut style = ComputedStyle::default();
    style.set("display", "block");
    style
}

#[allow(clippy::too_many_arguments)]
fn build_block(
    document: &Document,
    styles: &HashMap<NodeId, ComputedStyle>,
    node: NodeId,
    style: &ComputedStyle,
    containing_x: f32,
    containing_y: f32,
    available_width: f32,
    is_document: bool,
    metrics: &TextMetrics<'_>,
) -> LayoutBox {
    let margin = resolve_edges(
        style,
        "margin",
        &["margin-top", "margin-right", "margin-bottom", "margin-left"],
        available_width,
        true,
    );
    let padding = resolve_edges(
        style,
        "padding",
        &[
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ],
        available_width,
        false,
    );
    let border = resolve_border(style, available_width);

    // Replaced `<img>` boxes never lay out children; sizing comes from the
    // decoded resource, explicit dimensions, or the alt-text fallback.
    if is_image_element(document, node) {
        let image = layout_image(
            document,
            node,
            style,
            available_width,
            margin,
            padding,
            border,
            metrics,
        );
        return build_image_box(node, style.clone(), &image, containing_x, containing_y);
    }
    // Form controls are replaced boxes too: a text field/button/select gets a
    // box with its label, a checkbox/radio a small marker box.
    if is_control_element(document, node) {
        let control = layout_control(
            document,
            node,
            style,
            available_width,
            margin,
            padding,
            border,
            metrics,
        );
        return control.to_layout_box(node, style.clone(), containing_x, containing_y);
    }

    let explicit_width = style
        .get("width")
        .and_then(|value| parse_length(value, available_width));
    let content_width = explicit_width.unwrap_or_else(|| {
        (available_width - margin.horizontal() - border.horizontal() - padding.horizontal())
            .max(0.0)
    });
    let explicit_height = style
        .get("height")
        .and_then(|value| parse_length(value, 0.0));

    let border_x = containing_x + margin.left;
    let border_y = containing_y + margin.top;
    let content_x = border_x + border.left + padding.left;
    let content_y = border_y + border.top + padding.top;

    let mut children = Vec::new();
    let mut cursor_y = 0.0f32;
    let child_ids = document.children(node).to_vec();
    let mut index = 0usize;
    while index < child_ids.len() {
        let child = child_ids[index];
        if is_hidden(document, styles, child) {
            index += 1;
            continue;
        }
        if is_block_level(document, styles, child) {
            let fallback = block_style();
            let child_style = styles.get(&child).unwrap_or(&fallback);
            let child_box = build_block(
                document,
                styles,
                child,
                child_style,
                content_x,
                content_y + cursor_y,
                content_width,
                false,
                metrics,
            );
            cursor_y += child_box.margin.top + child_box.rect.height + child_box.margin.bottom;
            children.push(child_box);
            index += 1;
            continue;
        }

        let mut fragments = Vec::new();
        while index < child_ids.len() {
            let inline_child = child_ids[index];
            if is_hidden(document, styles, inline_child)
                || is_block_level(document, styles, inline_child)
            {
                break;
            }
            collect_inline(
                document,
                styles,
                inline_child,
                style,
                content_width,
                &mut fragments,
                metrics,
            );
            index += 1;
        }
        if !fragments.is_empty() {
            let (inline_boxes, height) = layout_inline(
                &fragments,
                content_x,
                content_y + cursor_y,
                content_width,
                metrics,
            );
            cursor_y += height;
            children.extend(inline_boxes);
        }
    }

    let content_height = explicit_height.unwrap_or(cursor_y);
    let content_rect = Rect {
        x: content_x,
        y: content_y,
        width: content_width,
        height: content_height,
    };
    let border_box = Rect {
        x: border_x,
        y: border_y,
        width: content_width + padding.horizontal() + border.horizontal(),
        height: content_height + padding.vertical() + border.vertical(),
    };

    LayoutBox {
        node: Some(node),
        kind: if is_document {
            BoxKind::Document
        } else {
            BoxKind::Block
        },
        rect: border_box,
        content_rect,
        margin,
        border,
        padding,
        style: style.clone(),
        children,
        shaped: None,
    }
}

fn is_hidden(document: &Document, styles: &HashMap<NodeId, ComputedStyle>, node: NodeId) -> bool {
    if document.input_type(node).as_deref() == Some("hidden") {
        return true;
    }
    let display = styles
        .get(&node)
        .map(ComputedStyle::display)
        .unwrap_or_else(|| match &document.node(node).kind {
            NodeKind::Element { name, .. }
                if name == "head" || name == "script" || name == "style" =>
            {
                "none"
            }
            _ => "inline",
        });
    display == "none"
}

fn is_block_level(
    document: &Document,
    styles: &HashMap<NodeId, ComputedStyle>,
    node: NodeId,
) -> bool {
    match &document.node(node).kind {
        NodeKind::Text(_) | NodeKind::Comment(_) | NodeKind::Doctype(_) => false,
        NodeKind::Document => true,
        NodeKind::Element { .. } => {
            if is_hidden(document, styles, node) {
                return false;
            }
            let display = styles
                .get(&node)
                .map(ComputedStyle::display)
                .unwrap_or("inline");
            !matches!(display, "inline" | "inline-block")
        }
    }
}

fn collect_inline(
    document: &Document,
    styles: &HashMap<NodeId, ComputedStyle>,
    node: NodeId,
    inherited_style: &ComputedStyle,
    available_width: f32,
    fragments: &mut Vec<InlineFragment>,
    metrics: &TextMetrics<'_>,
) {
    match &document.node(node).kind {
        NodeKind::Text(text) => {
            if !text.is_empty() {
                fragments.push(InlineFragment::Text {
                    node: Some(node),
                    text: text.clone(),
                    style: inherited_style.clone(),
                });
            }
        }
        NodeKind::Element { name, .. } => {
            if is_hidden(document, styles, node) {
                return;
            }
            let style = styles.get(&node).unwrap_or(inherited_style);
            if is_control_element(document, node) {
                let margin = resolve_edges(
                    style,
                    "margin",
                    &["margin-top", "margin-right", "margin-bottom", "margin-left"],
                    available_width,
                    true,
                );
                let padding = resolve_edges(
                    style,
                    "padding",
                    &[
                        "padding-top",
                        "padding-right",
                        "padding-bottom",
                        "padding-left",
                    ],
                    available_width,
                    false,
                );
                let border = resolve_border(style, available_width);
                let control = layout_control(
                    document,
                    node,
                    style,
                    available_width,
                    margin,
                    padding,
                    border,
                    metrics,
                );
                fragments.push(InlineFragment::Control {
                    node,
                    control,
                    style: style.clone(),
                });
                return;
            }
            if name == "img" {
                let margin = resolve_edges(
                    style,
                    "margin",
                    &["margin-top", "margin-right", "margin-bottom", "margin-left"],
                    available_width,
                    true,
                );
                let padding = resolve_edges(
                    style,
                    "padding",
                    &[
                        "padding-top",
                        "padding-right",
                        "padding-bottom",
                        "padding-left",
                    ],
                    available_width,
                    false,
                );
                let border = resolve_border(style, available_width);
                let image = layout_image(
                    document,
                    node,
                    style,
                    available_width,
                    margin,
                    padding,
                    border,
                    metrics,
                );
                fragments.push(InlineFragment::Image {
                    node,
                    image,
                    style: style.clone(),
                });
                return;
            }
            for &child in document.children(node) {
                collect_inline(
                    document,
                    styles,
                    child,
                    style,
                    available_width,
                    fragments,
                    metrics,
                );
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
enum InlineFragment {
    Text {
        node: Option<NodeId>,
        text: String,
        style: ComputedStyle,
    },
    Image {
        node: NodeId,
        image: ImageLaid,
        style: ComputedStyle,
    },
    Control {
        node: NodeId,
        control: ControlLaid,
        style: ComputedStyle,
    },
}

/// An image's laid-out content size plus box edges, before positioning.
#[derive(Debug, Clone)]
struct ImageLaid {
    src: Option<String>,
    alt: String,
    resource: Option<Arc<ImageResource>>,
    content_width: f32,
    content_height: f32,
    margin: Edges,
    border: Edges,
    padding: Edges,
}

impl ImageLaid {
    fn border_width(&self) -> f32 {
        self.content_width + self.padding.horizontal() + self.border.horizontal()
    }

    fn border_height(&self) -> f32 {
        self.content_height + self.padding.vertical() + self.border.vertical()
    }

    fn outer_width(&self) -> f32 {
        self.border_width() + self.margin.horizontal()
    }

    fn outer_height(&self) -> f32 {
        self.border_height() + self.margin.vertical()
    }

    /// Build the image layout box. `(x, y)` is the top-left of its margin box.
    fn to_layout_box(&self, node: NodeId, style: ComputedStyle, x: f32, y: f32) -> LayoutBox {
        let rect = Rect {
            x: x + self.margin.left,
            y: y + self.margin.top,
            width: self.border_width(),
            height: self.border_height(),
        };
        let content_rect = Rect {
            x: rect.x + self.border.left + self.padding.left,
            y: rect.y + self.border.top + self.padding.top,
            width: self.content_width,
            height: self.content_height,
        };
        LayoutBox {
            node: Some(node),
            kind: BoxKind::Image {
                src: self.src.clone(),
                alt: self.alt.clone(),
                resource: self.resource.clone(),
            },
            rect,
            content_rect,
            margin: self.margin,
            border: self.border,
            padding: self.padding,
            style,
            children: Vec::new(),
            shaped: None,
        }
    }
}

/// A form control's laid-out content size plus box edges, before positioning.
#[derive(Debug, Clone)]
struct ControlLaid {
    kind: ControlKind,
    text: String,
    checked: bool,
    disabled: bool,
    content_width: f32,
    content_height: f32,
    margin: Edges,
    border: Edges,
    padding: Edges,
}

impl ControlLaid {
    fn border_width(&self) -> f32 {
        self.content_width + self.padding.horizontal() + self.border.horizontal()
    }

    fn border_height(&self) -> f32 {
        self.content_height + self.padding.vertical() + self.border.vertical()
    }

    fn outer_width(&self) -> f32 {
        self.border_width() + self.margin.horizontal()
    }

    fn outer_height(&self) -> f32 {
        self.border_height() + self.margin.vertical()
    }

    fn to_layout_box(&self, node: NodeId, style: ComputedStyle, x: f32, y: f32) -> LayoutBox {
        let rect = Rect {
            x: x + self.margin.left,
            y: y + self.margin.top,
            width: self.border_width(),
            height: self.border_height(),
        };
        let content_rect = Rect {
            x: rect.x + self.border.left + self.padding.left,
            y: rect.y + self.border.top + self.padding.top,
            width: self.content_width,
            height: self.content_height,
        };
        LayoutBox {
            node: Some(node),
            kind: BoxKind::Control {
                kind: self.kind,
                text: self.text.clone(),
                checked: self.checked,
                disabled: self.disabled,
            },
            rect,
            content_rect,
            margin: self.margin,
            border: self.border,
            padding: self.padding,
            style,
            children: Vec::new(),
            shaped: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum InlineItem {
    Char { ch: char, fragment: usize },
    Image { fragment: usize },
    Control { fragment: usize },
}

fn layout_inline(
    fragments: &[InlineFragment],
    start_x: f32,
    start_y: f32,
    max_width: f32,
    metrics: &TextMetrics<'_>,
) -> (Vec<LayoutBox>, f32) {
    let mut items = Vec::new();
    for (fragment_index, fragment) in fragments.iter().enumerate() {
        match fragment {
            InlineFragment::Text { text, .. } => {
                for ch in text.chars() {
                    let ch = if ch == '\n' || ch == '\r' { ' ' } else { ch };
                    items.push(InlineItem::Char {
                        ch,
                        fragment: fragment_index,
                    });
                }
            }
            InlineFragment::Image { .. } => items.push(InlineItem::Image {
                fragment: fragment_index,
            }),
            InlineFragment::Control { .. } => items.push(InlineItem::Control {
                fragment: fragment_index,
            }),
        }
    }
    if items.is_empty() {
        return (Vec::new(), 0.0);
    }

    let mut lines: Vec<Vec<InlineItem>> = Vec::new();
    let mut current: Vec<InlineItem> = Vec::new();
    let mut line_width = 0.0f32;

    for item in items {
        let width = measure_item(&item, fragments, metrics);
        if !current.is_empty() && line_width + width > max_width {
            lines.push(std::mem::take(&mut current));
            line_width = 0.0;
            if let InlineItem::Char { ch, .. } = item {
                if ch.is_ascii_whitespace() {
                    continue;
                }
            }
        }
        line_width += width;
        current.push(item);
    }
    if !current.is_empty() {
        lines.push(current);
    }

    let mut boxes = Vec::new();
    let mut y = start_y;
    for line in lines {
        let line_height = line
            .iter()
            .map(|item| line_item_height(item, fragments))
            .fold(0.0f32, f32::max)
            .max(1.0);
        let mut cursor_x = start_x;
        let mut index = 0usize;
        while index < line.len() {
            match line[index] {
                InlineItem::Image { fragment } => {
                    if let InlineFragment::Image {
                        node, image, style, ..
                    } = &fragments[fragment]
                    {
                        boxes.push(image.to_layout_box(*node, style.clone(), cursor_x, y));
                        cursor_x += image.outer_width();
                    }
                    index += 1;
                }
                InlineItem::Control { fragment } => {
                    if let InlineFragment::Control {
                        node,
                        control,
                        style,
                    } = &fragments[fragment]
                    {
                        boxes.push(control.to_layout_box(*node, style.clone(), cursor_x, y));
                        cursor_x += control.outer_width();
                    }
                    index += 1;
                }
                InlineItem::Char { fragment, .. } => {
                    let mut group_end = index + 1;
                    while group_end < line.len() {
                        match line[group_end] {
                            InlineItem::Char {
                                fragment: other, ..
                            } if other == fragment => group_end += 1,
                            _ => break,
                        }
                    }
                    let InlineFragment::Text { node, style, .. } = &fragments[fragment] else {
                        index = group_end;
                        continue;
                    };
                    let mut text = String::new();
                    let mut placeholder_width = 0.0f32;
                    for item in &line[index..group_end] {
                        if let InlineItem::Char { ch, .. } = item {
                            text.push(*ch);
                            placeholder_width += metrics.char_advance(*ch, style);
                        }
                    }
                    // Shape the final line run with real metrics when a font
                    // context is active. Kerning/ligatures may make the shaped
                    // width differ from the per-character sum used to break
                    // lines; the shaped width is authoritative for the box.
                    let shaped = metrics.shape(&text, style, line_height);
                    let width = shaped
                        .as_ref()
                        .map(|run| run.width)
                        .unwrap_or(placeholder_width);
                    let rect = Rect {
                        x: cursor_x,
                        y,
                        width,
                        height: line_height,
                    };
                    boxes.push(LayoutBox {
                        node: *node,
                        kind: BoxKind::Text { text },
                        rect,
                        content_rect: rect,
                        margin: Edges::default(),
                        border: Edges::default(),
                        padding: Edges::default(),
                        style: style.clone(),
                        children: Vec::new(),
                        shaped,
                    });
                    cursor_x += width;
                    index = group_end;
                }
            }
        }
        y += line_height;
    }

    (boxes, y - start_y)
}

fn measure_item(item: &InlineItem, fragments: &[InlineFragment], metrics: &TextMetrics<'_>) -> f32 {
    match item {
        InlineItem::Char { ch, fragment } => match &fragments[*fragment] {
            InlineFragment::Text { style, .. } => metrics.char_advance(*ch, style),
            InlineFragment::Image { .. } => 0.0,
            InlineFragment::Control { .. } => 0.0,
        },
        InlineItem::Image { fragment } => match &fragments[*fragment] {
            InlineFragment::Image { image, .. } => image.outer_width(),
            InlineFragment::Text { .. } => 0.0,
            InlineFragment::Control { .. } => 0.0,
        },
        InlineItem::Control { fragment } => match &fragments[*fragment] {
            InlineFragment::Control { control, .. } => control.outer_width(),
            _ => 0.0,
        },
    }
}

fn line_item_height(item: &InlineItem, fragments: &[InlineFragment]) -> f32 {
    match item {
        InlineItem::Char { fragment, .. } => match &fragments[*fragment] {
            InlineFragment::Text { style, .. } => line_height_for(style),
            InlineFragment::Image { .. } => 0.0,
            InlineFragment::Control { .. } => 0.0,
        },
        InlineItem::Image { fragment } => match &fragments[*fragment] {
            InlineFragment::Image { image, .. } => image.outer_height(),
            InlineFragment::Text { .. } => 0.0,
            InlineFragment::Control { .. } => 0.0,
        },
        InlineItem::Control { fragment } => match &fragments[*fragment] {
            InlineFragment::Control { control, .. } => control.outer_height(),
            _ => 0.0,
        },
    }
}

fn is_image_element(document: &Document, node: NodeId) -> bool {
    matches!(&document.node(node).kind, NodeKind::Element { name, .. } if name == "img")
}

fn is_control_element(document: &Document, node: NodeId) -> bool {
    matches!(
        document.element_name(node),
        Some("input" | "button" | "textarea" | "select")
    ) && document.input_type(node).as_deref() != Some("hidden")
}

#[allow(clippy::too_many_arguments)]
fn layout_control(
    document: &Document,
    node: NodeId,
    style: &ComputedStyle,
    available_width: f32,
    margin: Edges,
    padding: Edges,
    border: Edges,
    metrics: &TextMetrics<'_>,
) -> ControlLaid {
    let line_height = line_height_for(style);
    let text_width = |text: &str| -> f32 { metrics.text_width(text, style) };
    let disabled = document.has_attribute(node, "disabled");
    let name = document.element_name(node).unwrap_or("");
    let (kind, text, checked, mut width, mut height);

    match name {
        "input" => {
            let input_type = document.input_type(node).unwrap_or_default();
            match input_type.as_str() {
                "checkbox" | "radio" => {
                    kind = if input_type == "checkbox" {
                        ControlKind::Checkbox
                    } else {
                        ControlKind::Radio
                    };
                    text = String::new();
                    checked = document.input_checked(node).unwrap_or(false);
                    width = 13.0;
                    height = 13.0;
                }
                "submit" | "reset" | "button" | "image" => {
                    kind = if input_type == "submit" {
                        ControlKind::SubmitButton
                    } else {
                        ControlKind::Button
                    };
                    let label = match document.attribute(node, "value") {
                        Some(value) => value.to_string(),
                        None if input_type == "submit" => "Submit".to_string(),
                        None if input_type == "reset" => "Reset".to_string(),
                        None => String::new(),
                    };
                    width = (text_width(&label) + 16.0).max(24.0);
                    height = line_height + 6.0;
                    text = label;
                    checked = false;
                }
                _ => {
                    let password = input_type == "password";
                    kind = if password {
                        ControlKind::PasswordInput
                    } else {
                        ControlKind::TextInput
                    };
                    let value = document.control_value(node).unwrap_or_default();
                    text = if value.is_empty() {
                        document
                            .attribute(node, "placeholder")
                            .unwrap_or("")
                            .to_string()
                    } else if password {
                        "*".repeat(value.chars().count())
                    } else {
                        value
                    };
                    width = 160.0;
                    height = line_height + 6.0;
                    checked = false;
                }
            }
        }
        "button" => {
            kind = match document.control_type(node).as_deref() {
                Some("submit") => ControlKind::SubmitButton,
                _ => ControlKind::Button,
            };
            text = document.text_content(node).trim().to_string();
            checked = false;
            width = (text_width(&text) + 16.0).max(24.0);
            height = line_height + 6.0;
        }
        "textarea" => {
            kind = ControlKind::Textarea;
            text = document
                .control_value(node)
                .unwrap_or_default()
                .replace(['\n', '\r'], " ");
            checked = false;
            width = 160.0;
            height = (line_height * 3.0 + 6.0).max(24.0);
        }
        "select" => {
            kind = ControlKind::Select;
            text = document
                .option_nodes(node)
                .into_iter()
                .find(|&option| document.option_selected(option).unwrap_or(false))
                .map(|option| document.text_content(option).trim().to_string())
                .unwrap_or_default();
            checked = false;
            width = 120.0;
            height = line_height + 6.0;
        }
        _ => {
            kind = ControlKind::Button;
            text = String::new();
            checked = false;
            width = 0.0;
            height = 0.0;
        }
    }

    // Explicit CSS width/height override the intrinsic control size.
    if let Some(explicit) = style
        .get("width")
        .and_then(|value| parse_css_size(value, Some(available_width)))
    {
        width = explicit.max(0.0);
    }
    if let Some(explicit) = style
        .get("height")
        .and_then(|value| parse_css_size(value, None))
    {
        height = explicit.max(0.0);
    }

    ControlLaid {
        kind,
        text,
        checked,
        disabled,
        content_width: width,
        content_height: height,
        margin,
        border,
        padding,
    }
}

/// Resolve an image's content dimensions and resource from the document's
/// recorded [`ImageStatus`], explicit CSS/HTML dimensions and its alt text.
#[allow(clippy::too_many_arguments)]
fn layout_image(
    document: &Document,
    node: NodeId,
    style: &ComputedStyle,
    available_width: f32,
    margin: Edges,
    padding: Edges,
    border: Edges,
    metrics: &TextMetrics<'_>,
) -> ImageLaid {
    let alt = document.attribute(node, "alt").unwrap_or("").to_string();
    let attribute_src = document
        .attribute(node, "src")
        .map(str::trim)
        .filter(|src| !src.is_empty())
        .map(str::to_string);
    let (src, resource) = match document.image(node) {
        Some(ImageStatus::Loaded { url, resource }) => {
            (Some(url.clone()), Some(Arc::clone(resource)))
        }
        Some(ImageStatus::Failed(failure)) => (failure.url.clone().or(attribute_src), None),
        None => (attribute_src, None),
    };

    let intrinsic = resource
        .as_ref()
        .map(|resource| (resource.width() as f32, resource.height() as f32))
        .filter(|(width, height)| *width > 0.0 && *height > 0.0);

    // CSS `width`/`height` win; the HTML width/height attributes act as
    // presentational hints only when the property was not specified at all
    // (an explicit `width: auto` suppresses the hint, as in CSS).
    let explicit_width = match style.get("width") {
        Some(value) => parse_css_size(value, Some(available_width)).map(|width| width.max(0.0)),
        None => document
            .attribute(node, "width")
            .and_then(|value| parse_html_dimension(value, Some(available_width))),
    };
    let explicit_height = match style.get("height") {
        Some(value) => parse_css_size(value, None).map(|height| height.max(0.0)),
        None => document
            .attribute(node, "height")
            .and_then(|value| parse_html_dimension(value, None)),
    };

    // Broken/unloaded images without explicit dimensions take the size of
    // their alt text (or a small placeholder when there is no alt text).
    let alt_width: f32 = metrics.text_width(&alt, style);
    let fallback_width = if alt.is_empty() {
        16.0
    } else {
        alt_width.max(1.0)
    };
    let fallback_height = if alt.is_empty() {
        16.0
    } else {
        line_height_for(style).max(1.0)
    };

    let (mut width, mut height) = match (explicit_width, explicit_height, intrinsic) {
        (Some(width), Some(height), _) => (width, height),
        (Some(width), None, Some((intrinsic_width, intrinsic_height))) => {
            (width, width * intrinsic_height / intrinsic_width)
        }
        (Some(width), None, None) => (width, fallback_height),
        (None, Some(height), Some((intrinsic_width, intrinsic_height))) => {
            (height * intrinsic_width / intrinsic_height, height)
        }
        (None, Some(height), None) => (fallback_width, height),
        (None, None, Some((intrinsic_width, intrinsic_height))) => {
            (intrinsic_width, intrinsic_height)
        }
        (None, None, None) => (fallback_width, fallback_height),
    };
    if !width.is_finite() || width < 0.0 {
        width = fallback_width;
    }
    if !height.is_finite() || height < 0.0 {
        height = fallback_height;
    }

    ImageLaid {
        src,
        alt,
        resource,
        content_width: width,
        content_height: height,
        margin,
        border,
        padding,
    }
}

fn build_image_box(
    node: NodeId,
    style: ComputedStyle,
    image: &ImageLaid,
    x: f32,
    y: f32,
) -> LayoutBox {
    image.to_layout_box(node, style, x, y)
}

/// Parse a CSS length for image sizing. Percentages resolve against
/// `percent_base` when known and behave like `auto` otherwise.
fn parse_css_size(value: &str, percent_base: Option<f32>) -> Option<f32> {
    let value = value.trim();
    if value.ends_with('%') {
        let base = percent_base?;
        return parse_length(value, base);
    }
    parse_length(value, 0.0)
}

/// Parse an HTML `width`/`height` attribute (a non-negative number of pixels,
/// optionally with a `px` suffix or a percentage).
fn parse_html_dimension(value: &str, percent_base: Option<f32>) -> Option<f32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(percent) = value.strip_suffix('%') {
        let base = percent_base?;
        return percent
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|percent| percent.is_finite() && *percent >= 0.0)
            .map(|percent| base * percent / 100.0);
    }
    let numeric = value.strip_suffix("px").map(str::trim).unwrap_or(value);
    numeric
        .parse::<f32>()
        .ok()
        .filter(|parsed| parsed.is_finite() && *parsed >= 0.0)
}

fn font_size(style: &ComputedStyle) -> f32 {
    crate::font::font_size_for(style)
}

fn line_height_for(style: &ComputedStyle) -> f32 {
    crate::font::line_height_for(style)
}

fn measure_char(ch: char, style: &ComputedStyle) -> f32 {
    let size = font_size(style);
    if ch.is_ascii_whitespace() {
        size * 0.25
    } else if ch.is_ascii() {
        size * 0.5
    } else {
        size * 0.8
    }
}

fn resolve_edges(
    style: &ComputedStyle,
    shorthand: &str,
    longhands: &[&str; 4],
    percent_base: f32,
    allow_negative: bool,
) -> Edges {
    if let Some(value) = style.get(shorthand) {
        let values: Vec<f32> = value
            .split_ascii_whitespace()
            .filter_map(|part| parse_length(part, percent_base))
            .map(|value| {
                if allow_negative {
                    value
                } else {
                    value.max(0.0)
                }
            })
            .collect();
        return match values.as_slice() {
            [one] => Edges {
                top: *one,
                right: *one,
                bottom: *one,
                left: *one,
            },
            [vertical, horizontal] => Edges {
                top: *vertical,
                right: *horizontal,
                bottom: *vertical,
                left: *horizontal,
            },
            [top, horizontal, bottom] => Edges {
                top: *top,
                right: *horizontal,
                bottom: *bottom,
                left: *horizontal,
            },
            [top, right, bottom, left] => Edges {
                top: *top,
                right: *right,
                bottom: *bottom,
                left: *left,
            },
            _ => Edges::default(),
        };
    }

    let side = |name: &str| {
        style
            .get(name)
            .and_then(|value| parse_length(value, percent_base))
            .map(|value| {
                if allow_negative {
                    value
                } else {
                    value.max(0.0)
                }
            })
            .unwrap_or(0.0)
    };
    Edges {
        top: side(longhands[0]),
        right: side(longhands[1]),
        bottom: side(longhands[2]),
        left: side(longhands[3]),
    }
}

fn resolve_border(style: &ComputedStyle, percent_base: f32) -> Edges {
    let side = |longhand: &str| -> f32 {
        if let Some(value) = style
            .get(longhand)
            .and_then(|value| parse_length(value, percent_base))
        {
            return value.max(0.0);
        }
        if let Some(value) = style
            .get("border-width")
            .and_then(|value| parse_length(value, percent_base))
        {
            return value.max(0.0);
        }
        if let Some(value) = style.get("border") {
            if let Some(first) = value.split_ascii_whitespace().next() {
                if let Some(parsed) = parse_length(first, percent_base) {
                    return parsed.max(0.0);
                }
            }
        }
        0.0
    };

    Edges {
        top: side("border-top-width"),
        right: side("border-right-width"),
        bottom: side("border-bottom-width"),
        left: side("border-left-width"),
    }
}

fn parse_length(value: &str, percent_base: f32) -> Option<f32> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("auto") || value.eq_ignore_ascii_case("none")
    {
        return None;
    }
    if let Some(percent) = value.strip_suffix('%') {
        return percent
            .trim()
            .parse::<f32>()
            .ok()
            .map(|v| percent_base * v / 100.0);
    }
    if let Some(px) = value.strip_suffix("px") {
        return px.trim().parse::<f32>().ok();
    }
    if value == "0" {
        return Some(0.0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::dom::Document;
    use crate::font::{FontContext, TextStyle};
    use crate::image::{ImageResource, ImageStatus};
    use crate::style::StyleResolver;

    fn layout(html: &str, css: &str, viewport_width: f32) -> (Document, LayoutResult) {
        let document = Document::parse(html).unwrap();
        let styles = StyleResolver::from_css(css).compute(&document);
        let result = LayoutEngine::layout(&document, &styles, viewport_width);
        (document, result)
    }

    fn bundled_fonts() -> FontContext {
        FontContext::from_font_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("fonts")
                .join("NotoSans-Regular.ttf"),
        )
        .expect("bundled OFL font loads")
    }

    fn solid_image(width: u32, height: u32, color: Color) -> ImageResource {
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            pixels.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }
        ImageResource::from_rgba(width, height, pixels).unwrap()
    }

    fn attach_image(document: &mut Document, id: &str, width: u32, height: u32) {
        let node = document.find_by_id(id).unwrap();
        document.set_image(
            node,
            ImageStatus::loaded(
                "https://example.com/image.png",
                solid_image(width, height, Color::rgb(255, 0, 0)),
            ),
        );
    }

    #[test]
    fn block_box_model_applies_width_margin_padding_and_flow() {
        let (document, result) = layout(
            "<body><div class=\"box\">Hello</div><div>World</div></body>",
            "html, body { margin: 0; } .box { margin: 10px; padding: 5px; width: 100px; font-size: 10px; } div { font-size: 10px; }",
            300.0,
        );
        let div = document.find_first("div").unwrap();
        let boxed = result.root.find_node(div).unwrap();
        assert_eq!(boxed.rect.x, 10.0);
        assert_eq!(boxed.rect.y, 10.0);
        assert_eq!(boxed.rect.width, 110.0);
        assert_eq!(boxed.content_rect.width, 100.0);
        // "Hello" at 10px => 5 * 5px, default line-height 1.2 => 12px
        assert_eq!(boxed.rect.height, 22.0);
        assert_eq!(boxed.content_rect.height, 12.0);

        let divs: Vec<NodeId> = document
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(id, node)| match &node.kind {
                NodeKind::Element { name, .. } if name == "div" => Some(id),
                _ => None,
            })
            .collect();
        let second = result.root.find_node(divs[1]).unwrap();
        // first margin box is 10 + 22 + 10 = 42
        assert_eq!(second.rect.y, 42.0);
    }

    #[test]
    fn text_wraps_at_available_width() {
        let (document, result) = layout(
            "<p>abcdefgh</p>",
            "html, body, p { margin: 0; } p { font-size: 10px; }",
            20.0,
        );
        let p = document.find_first("p").unwrap();
        let p_box = result.root.find_node(p).unwrap();
        assert_eq!(p_box.children.len(), 2);
        let lines: Vec<String> = p_box
            .children
            .iter()
            .filter_map(|child| match &child.kind {
                BoxKind::Text { text } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(lines, vec!["abcd".to_string(), "efgh".to_string()]);
        assert_eq!(p_box.children[0].rect.width, 20.0);
        assert_eq!(p_box.children[0].rect.y, p_box.content_rect.y);
        assert_eq!(p_box.children[1].rect.y, p_box.content_rect.y + 12.0);
    }

    #[test]
    fn inline_content_is_flattened_with_styles_and_positions() {
        let (document, result) = layout(
            "<p>Hello <b>world</b></p>",
            "html, body, p { margin: 0; } p { font-size: 10px; }",
            300.0,
        );
        let p = document.find_first("p").unwrap();
        let p_box = result.root.find_node(p).unwrap();
        let text_boxes: Vec<&LayoutBox> = p_box
            .children
            .iter()
            .filter(|child| matches!(child.kind, BoxKind::Text { .. }))
            .collect();
        assert_eq!(text_boxes.len(), 2);
        let texts: Vec<String> = text_boxes
            .iter()
            .map(|child| match &child.kind {
                BoxKind::Text { text } => text.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(texts, vec!["Hello ".to_string(), "world".to_string()]);
        assert_eq!(text_boxes[0].rect.x, 0.0);
        assert_eq!(text_boxes[1].rect.x, 27.5);
    }

    #[test]
    fn image_uses_intrinsic_dimensions_as_replaced_inline_box() {
        let mut document = Document::parse(
            "<body><p><img id=\"pic\" src=\"pic.png\" alt=\"Alt text\"></p></body>",
        )
        .unwrap();
        attach_image(&mut document, "pic", 4, 2);
        let styles = StyleResolver::from_css("html, body, p { margin: 0; }").compute(&document);
        let result = LayoutEngine::layout(&document, &styles, 200.0);

        let pic = document.find_by_id("pic").unwrap();
        let image_box = result.root.find_node(pic).unwrap();
        assert_eq!(
            image_box.rect,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 2.0
            }
        );
        assert_eq!(image_box.content_rect, image_box.rect);
        match &image_box.kind {
            BoxKind::Image { src, alt, resource } => {
                assert_eq!(src.as_deref(), Some("https://example.com/image.png"));
                assert_eq!(alt, "Alt text");
                let resource = resource.as_ref().expect("decoded resource attached");
                assert_eq!(resource.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
            }
            other => panic!("expected an image box, got {other:?}"),
        }
        assert!(image_box.children.is_empty());

        let p = document.find_first("p").unwrap();
        let p_box = result.root.find_node(p).unwrap();
        assert_eq!(p_box.children.len(), 1);
        assert!(matches!(p_box.children[0].kind, BoxKind::Image { .. }));
        assert_eq!(p_box.content_rect.height, 2.0);
        assert_eq!(result.viewport.height, 2.0);
    }

    #[test]
    fn image_dimensions_follow_attributes_css_and_intrinsic_ratio() {
        let mut document = Document::parse(
            "<body>\
             <img id=\"attr\" width=\"20\" src=\"pic.png\">\
             <img id=\"css\" width=\"20\" src=\"pic.png\" style=\"width: 40px\">\
             <img id=\"both\" src=\"pic.png\" style=\"width: 30px; height: 12px\">\
             <img id=\"height\" src=\"pic.png\" style=\"height: 8px\">\
             <img id=\"auto\" width=\"20\" src=\"pic.png\" style=\"width: auto\">\
             </body>",
        )
        .unwrap();
        for node in document.image_elements() {
            document.set_image(
                node,
                ImageStatus::loaded(
                    "https://example.com/pic.png",
                    solid_image(4, 2, Color::rgb(0, 128, 255)),
                ),
            );
        }
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let result = LayoutEngine::layout(&document, &styles, 500.0);
        let size = |id: &str| -> (f32, f32) {
            let node = document.find_by_id(id).unwrap();
            let image = result.root.find_node(node).unwrap();
            (image.content_rect.width, image.content_rect.height)
        };

        // width attribute 20, intrinsic 4x2 -> height scales to 10.
        assert_eq!(size("attr"), (20.0, 10.0));
        // CSS width overrides the attribute hint; height still follows ratio.
        assert_eq!(size("css"), (40.0, 20.0));
        // Explicit CSS width and height are used as-is (aspect may distort).
        assert_eq!(size("both"), (30.0, 12.0));
        // CSS height only -> width scales from the intrinsic ratio.
        assert_eq!(size("height"), (16.0, 8.0));
        // `width: auto` suppresses the width attribute hint -> intrinsic size.
        assert_eq!(size("auto"), (4.0, 2.0));
    }

    #[test]
    fn broken_image_falls_back_to_alt_text_or_placeholder() {
        let mut document = Document::parse(
            "<body>\
             <img id=\"alt\" src=\"missing.png\" alt=\"Missing\">\
             <img id=\"none\" src=\"missing.png\">\
             <img id=\"unloaded\" src=\"never.png\">\
             <img id=\"fixed\" src=\"missing.png\" alt=\"Hi\" width=\"40\" height=\"20\">\
             <img id=\"css\" src=\"missing.png\" alt=\"Hi\" style=\"width: 30px\">\
             </body>",
        )
        .unwrap();
        for id in ["alt", "none", "fixed", "css"] {
            let node = document.find_by_id(id).unwrap();
            document.set_image(
                node,
                ImageStatus::failed(
                    Some("https://example.com/missing.png".to_string()),
                    "HTTP 404",
                ),
            );
        }
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let result = LayoutEngine::layout(&document, &styles, 500.0);
        let size = |id: &str| -> (f32, f32) {
            let node = document.find_by_id(id).unwrap();
            let image = result.root.find_node(node).unwrap();
            (image.content_rect.width, image.content_rect.height)
        };
        let close = |left: f32, right: f32| (left - right).abs() < 0.01;

        // "Missing" at the default 16px font: 7 glyphs * 8px = 56px wide,
        // one 1.2 line-height tall.
        let (width, height) = size("alt");
        assert!(close(width, 56.0), "alt width was {width}");
        assert!(close(height, 19.2), "alt height was {height}");
        // No alt text -> small placeholder.
        assert_eq!(size("none"), (16.0, 16.0));
        // Never requested (plain Document::parse) behaves like a broken image.
        assert_eq!(size("unloaded"), (16.0, 16.0));
        // Explicit dimensions are preserved even while broken.
        assert_eq!(size("fixed"), (40.0, 20.0));
        // Explicit width only: height falls back to the alt-text line height.
        let (width, height) = size("css");
        assert_eq!(width, 30.0);
        assert!(close(height, 19.2), "css height was {height}");

        let node = document.find_by_id("alt").unwrap();
        let image_box = result.root.find_node(node).unwrap();
        match &image_box.kind {
            BoxKind::Image {
                alt, resource, src, ..
            } => {
                assert_eq!(alt, "Missing");
                assert!(resource.is_none(), "broken image must not carry pixels");
                assert_eq!(src.as_deref(), Some("https://example.com/missing.png"));
            }
            other => panic!("expected an image box, got {other:?}"),
        }
    }

    #[test]
    fn inline_images_participate_in_line_flow_and_wrapping() {
        let mut document = Document::parse(
            "<body><p><img id=\"pic\" src=\"pic.png\" width=\"20\" height=\"10\">After</p></body>",
        )
        .unwrap();
        attach_image(&mut document, "pic", 2, 1);
        let styles = StyleResolver::from_css("html, body, p { margin: 0; } p { font-size: 10px; }")
            .compute(&document);
        let result = LayoutEngine::layout(&document, &styles, 30.0);

        let pic = document.find_by_id("pic").unwrap();
        let image_box = result.root.find_node(pic).unwrap();
        assert_eq!(
            image_box.rect,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 10.0
            }
        );

        let p = document.find_first("p").unwrap();
        let p_box = result.root.find_node(p).unwrap();
        assert_eq!(p_box.children.len(), 3);
        let texts: Vec<(String, f32, f32)> = p_box
            .children
            .iter()
            .filter_map(|child| match &child.kind {
                BoxKind::Text { text } => Some((text.clone(), child.rect.x, child.rect.y)),
                _ => None,
            })
            .collect();
        // "A" and "f" (2 * 5px at 10px font) fit after the image; "ter" wraps.
        assert_eq!(
            texts,
            vec![
                ("Af".to_string(), 20.0, 0.0),
                ("ter".to_string(), 0.0, 12.0)
            ]
        );
        assert_eq!(p_box.content_rect.height, 24.0);
    }

    #[test]
    fn block_image_flows_like_a_block_box() {
        let mut document = Document::parse(
            "<body><img id=\"block\" src=\"pic.png\" alt=\"Pic\"><div>After</div></body>",
        )
        .unwrap();
        attach_image(&mut document, "block", 4, 2);
        let styles = StyleResolver::from_css(
            "html, body { margin: 0; } img { display: block; margin: 4px; width: 20px; } div { font-size: 10px; }",
        )
        .compute(&document);
        let result = LayoutEngine::layout(&document, &styles, 200.0);

        let block = document.find_by_id("block").unwrap();
        let block_box = result.root.find_node(block).unwrap();
        assert_eq!(
            block_box.rect,
            Rect {
                x: 4.0,
                y: 4.0,
                width: 20.0,
                height: 10.0
            }
        );
        assert_eq!(block_box.content_rect.width, 20.0);
        assert_eq!(block_box.content_rect.height, 10.0);
        assert!(matches!(block_box.kind, BoxKind::Image { .. }));

        let div = document.find_first("div").unwrap();
        let div_box = result.root.find_node(div).unwrap();
        // 4px top margin + 10px image + 4px bottom margin = 18px.
        assert_eq!(div_box.rect.y, 18.0);
        assert_eq!(div_box.rect.height, 12.0);
    }

    #[test]
    fn shaped_layout_uses_real_widths_and_records_shaped_runs() {
        let fonts = bundled_fonts();
        let html = "<p>mmmm mmmm</p>";
        let css = "html, body, p { margin: 0; } p { font-size: 16px; }";
        let document = Document::parse(html).unwrap();
        let styles = StyleResolver::from_css(css).compute(&document);
        let placeholder = LayoutEngine::layout(&document, &styles, 400.0);
        let shaped = LayoutEngine::layout_with_fonts(&document, &styles, 400.0, &fonts);
        let p = document.find_first("p").unwrap();
        let placeholder_text = &placeholder.root.find_node(p).unwrap().children[0];
        let shaped_text = &shaped.root.find_node(p).unwrap().children[0];

        // The default API keeps placeholder metrics and records no shaped run.
        assert!(placeholder_text.shaped.is_none());
        assert_eq!(placeholder_text.rect.width, 68.0, "8 * 8px + 4px space");

        assert!(matches!(shaped_text.kind, BoxKind::Text { .. }));
        let run = shaped_text.shaped.as_ref().expect("shaped run recorded");
        assert!(!run.is_bitmap_fallback());
        assert_eq!(run.text, "mmmm mmmm");
        assert!(run.glyph_count() >= 8);
        assert_eq!(run.missing_glyph_count(), 0);
        // Noto Sans' 'm' is wider than the 0.5em placeholder: the shaped run
        // is wider than the 68px the placeholder layout produced.
        assert!(run.width > 68.0, "shaped width was {}", run.width);
        assert_eq!(
            shaped_text.rect.width, run.width,
            "box width is the shaped width"
        );
        assert_eq!(shaped_text.rect.height, 19.2, "line height unchanged");
        assert!(run.ascent > 0.0 && run.descent > 0.0);
        assert!(run.baseline > 0.0 && run.baseline < run.line_height);
    }

    #[test]
    fn shaped_layout_wraps_with_real_advances_and_keeps_wrapping_rules() {
        let fonts = bundled_fonts();
        let document = Document::parse("<p>mmm mmm</p>").unwrap();
        let styles = StyleResolver::from_css("html, body, p { margin: 0; } p { font-size: 16px; }")
            .compute(&document);
        let text_style = TextStyle::new(16.0);
        let m = fonts.char_advance('m', &text_style);
        let space = fonts.char_advance(' ', &text_style);
        assert_ne!(
            m, 8.0,
            "real 'm' advance differs from the 0.5em placeholder"
        );

        // Width that fits "mmm" but not the following space: the legacy rule
        // breaks before the overflowing character and drops leading whitespace
        // on the new line, so we get two "mmm" lines.
        let max_width = 3.0 * m + 0.5 * space;
        let result = LayoutEngine::layout_with_fonts(&document, &styles, max_width, &fonts);
        let p = document.find_first("p").unwrap();
        let p_box = result.root.find_node(p).unwrap();
        let lines: Vec<&LayoutBox> = p_box
            .children
            .iter()
            .filter(|child| matches!(child.kind, BoxKind::Text { .. }))
            .collect();
        let texts: Vec<&str> = lines
            .iter()
            .map(|line| match &line.kind {
                BoxKind::Text { text } => text.as_str(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(texts, vec!["mmm", "mmm"]);
        for line in &lines {
            let run = line.shaped.as_ref().expect("line has a shaped run");
            assert!(!run.is_bitmap_fallback());
            assert_eq!(line.rect.width, run.width);
            assert!(line.rect.width <= max_width + 0.01);
        }
        assert!((lines[1].rect.y - lines[0].rect.y - 19.2).abs() < 0.01);
        assert_eq!(p_box.content_rect.height, 38.4);

        // With enough room the same text stays on one line.
        let wide = LayoutEngine::layout_with_fonts(&document, &styles, 400.0, &fonts);
        let wide_box = wide.root.find_node(p).unwrap();
        assert_eq!(wide_box.children.len(), 1);
        let wide_run = wide_box.children[0]
            .shaped
            .as_ref()
            .expect("one shaped run");
        assert_eq!(wide_run.text, "mmm mmm");
        assert_eq!(wide_box.children[0].rect.width, wide_run.width);
        assert_eq!(wide_box.content_rect.height, 19.2);
    }

    #[test]
    fn layout_with_empty_font_context_matches_placeholder_layout() {
        let document = Document::parse(
            "<body><p>Hello <b>world</b></p><button>Go</button><img src=\"missing.png\" alt=\"Missing\"></body>",
        )
        .unwrap();
        let styles = StyleResolver::from_css("html, body, p { margin: 0; } p { font-size: 13px; }")
            .compute(&document);
        let empty = FontContext::empty();
        let default = LayoutEngine::layout(&document, &styles, 200.0);
        let with_empty = LayoutEngine::layout_with_fonts(&document, &styles, 200.0, &empty);
        assert_eq!(
            default, with_empty,
            "no-font context must not change layout"
        );

        fn any_shaped(layout: &LayoutBox) -> bool {
            layout.shaped.is_some() || layout.children.iter().any(any_shaped)
        }
        assert!(!any_shaped(&with_empty.root));
    }

    #[test]
    fn shaped_control_buttons_and_alt_text_use_shaped_widths() {
        let fonts = bundled_fonts();
        let document = Document::parse(
            "<body><button>Go</button><img src=\"missing.png\" alt=\"Missing\"></body>",
        )
        .unwrap();
        let styles = StyleResolver::from_css("html, body { margin: 0; }").compute(&document);
        let result = LayoutEngine::layout_with_fonts(&document, &styles, 500.0, &fonts);
        let default = LayoutEngine::layout(&document, &styles, 500.0);
        let text_style = TextStyle::new(16.0);

        let button = document.find_first("button").unwrap();
        let button_box = result.root.find_node(button).unwrap();
        let placeholder_button = default.root.find_node(button).unwrap();
        let expected_button = fonts.measure("Go", &text_style) + 16.0;
        assert!(
            (button_box.rect.width - expected_button).abs() < 0.01,
            "button width {} vs shaped {}",
            button_box.rect.width,
            expected_button
        );
        assert_eq!(
            placeholder_button.rect.width, 32.0,
            "placeholder: 2 * 8px + 16px"
        );
        assert!(button_box.rect.width > placeholder_button.rect.width);

        let img = document.find_first("img").unwrap();
        let image_box = result.root.find_node(img).unwrap();
        let expected_alt = fonts.measure("Missing", &text_style);
        assert!(
            (image_box.content_rect.width - expected_alt).abs() < 0.01,
            "alt fallback width {} vs shaped {}",
            image_box.content_rect.width,
            expected_alt
        );
        assert!((image_box.content_rect.height - 19.2).abs() < 0.01);
    }
}
