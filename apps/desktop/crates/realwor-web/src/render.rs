//! Headless software rasterizer and PNG snapshot writer.
//!
//! The renderer consumes [`DisplayList`] commands. It is intentionally
//! headless: it can be run by tests, agents and CI without a window or GPU,
//! while the same display list can later be fed to the wgpu backend.
//!
//! Plain [`DisplayItem::Text`] still uses the deterministic `font8x8` bitmap
//! font (the default when layout has no font context). [`DisplayItem::ShapedText`]
//! is drawn as anti-aliased coverage bitmaps produced by the pure-Rust font
//! stack in [`crate::font`], with baseline placement, clipping to the text
//! rect and the frame, and a per-glyph `font8x8` fallback for missing
//! glyphs. Images are decoded RGBA buffers blitted by [`Frame::draw_image`]
//! with nearest-neighbor scaling, frame clipping and per-pixel source-over
//! alpha blending.

use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::color::Color;
use crate::font::ShapedText;
use crate::image::ImageResource;
use crate::layout::Rect;
use crate::paint::{DisplayItem, DisplayList};

/// An RGBA render target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32) -> Self {
        let mut frame = Self {
            width,
            height,
            pixels: vec![255; (width as usize) * (height as usize) * 4],
        };
        frame.fill_rect(
            Rect {
                x: 0.0,
                y: 0.0,
                width: width as f32,
                height: height as f32,
            },
            Color::WHITE,
        );
        frame
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = ((y as usize) * self.width as usize + x as usize) * 4;
        Some(Color::rgba(
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ))
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        if rect.width <= 0.0 || rect.height <= 0.0 || color.a == 0 {
            return;
        }
        let x0 = rect.x.floor().max(0.0) as i32;
        let y0 = rect.y.floor().max(0.0) as i32;
        let x1 = (rect.x + rect.width).ceil().min(self.width as f32) as i32;
        let y1 = (rect.y + rect.height).ceil().min(self.height as f32) as i32;
        for y in y0..y1 {
            for x in x0..x1 {
                let center_x = x as f32 + 0.5;
                let center_y = y as f32 + 0.5;
                if center_x >= rect.x
                    && center_x < rect.x + rect.width
                    && center_y >= rect.y
                    && center_y < rect.y + rect.height
                {
                    self.blend_pixel(x as u32, y as u32, color);
                }
            }
        }
    }

    fn blend_pixel(&mut self, x: u32, y: u32, color: Color) {
        if x >= self.width || y >= self.height {
            return;
        }
        let index = ((y as usize) * self.width as usize + x as usize) * 4;
        if color.a == 255 {
            self.pixels[index] = color.r;
            self.pixels[index + 1] = color.g;
            self.pixels[index + 2] = color.b;
            self.pixels[index + 3] = 255;
            return;
        }
        let alpha = color.a as u32;
        let inverse = 255 - alpha;
        for (offset, source) in [color.r, color.g, color.b].into_iter().enumerate() {
            let destination = self.pixels[index + offset] as u32;
            self.pixels[index + offset] =
                ((source as u32 * alpha + destination * inverse + 127) / 255) as u8;
        }
        self.pixels[index + 3] = 255;
    }

    /// Blit a decoded RGBA image into `rect` using nearest-neighbor sampling.
    ///
    /// Destination pixels whose centers fall inside `rect` and inside the
    /// frame are painted; pixels outside the frame are clipped. Each source
    /// pixel is source-over alpha blended onto the existing frame. Zero-sized
    /// rectangles and images are ignored.
    pub fn draw_image(&mut self, rect: Rect, image: &ImageResource) {
        if rect.width <= 0.0
            || rect.height <= 0.0
            || image.width() == 0
            || image.height() == 0
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            return;
        }
        let x0 = rect.x.floor().max(0.0) as i32;
        let y0 = rect.y.floor().max(0.0) as i32;
        let x1 = (rect.x + rect.width).ceil().min(self.width as f32) as i32;
        let y1 = (rect.y + rect.height).ceil().min(self.height as f32) as i32;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let source_width = image.width() as f32;
        let source_height = image.height() as f32;
        for y in y0..y1 {
            let center_y = y as f32 + 0.5;
            if center_y < rect.y || center_y >= rect.y + rect.height {
                continue;
            }
            let source_y = (((center_y - rect.y) / rect.height) * source_height)
                .floor()
                .clamp(0.0, source_height - 1.0) as u32;
            for x in x0..x1 {
                let center_x = x as f32 + 0.5;
                if center_x < rect.x || center_x >= rect.x + rect.width {
                    continue;
                }
                let source_x = (((center_x - rect.x) / rect.width) * source_width)
                    .floor()
                    .clamp(0.0, source_width - 1.0) as u32;
                if let Some(color) = image.pixel(source_x, source_y) {
                    self.blend_pixel(x as u32, y as u32, color);
                }
            }
        }
    }

    pub fn draw_text(&mut self, rect: Rect, text: &str, color: Color, font_size: f32) {
        if color.a == 0 || text.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let x_scale = font_size * 0.5 / 8.0;
        let y_scale = font_size / 8.0;
        let right = rect.x + rect.width;
        let mut cursor_x = rect.x;
        for ch in text.chars() {
            let advance = if ch.is_ascii_whitespace() {
                font_size * 0.25
            } else if ch.is_ascii() {
                font_size * 0.5
            } else {
                font_size * 0.8
            };
            if cursor_x + advance > right + 0.01 {
                break;
            }
            let Some(glyph) = BASIC_FONTS.get(ch) else {
                cursor_x += advance;
                continue;
            };
            if !ch.is_ascii_whitespace() {
                for (row, bits) in glyph.iter().enumerate() {
                    for column in 0..8 {
                        if bits & (1 << column) != 0 {
                            // Clip each glyph cell to the text rect vertically
                            // (alt text in short image boxes must not leak).
                            let glyph_y = rect.y + row as f32 * y_scale;
                            let top = glyph_y.max(rect.y);
                            let bottom = (glyph_y + y_scale).min(rect.y + rect.height);
                            if bottom <= top {
                                continue;
                            }
                            self.fill_rect(
                                Rect {
                                    x: cursor_x + column as f32 * x_scale,
                                    y: top,
                                    width: x_scale,
                                    height: bottom - top,
                                },
                                color,
                            );
                        }
                    }
                }
            }
            cursor_x += advance;
        }
    }

    /// Draw a shaped text run produced by [`crate::font::FontContext`].
    ///
    /// Each glyph is a pre-rasterized anti-aliased coverage bitmap (the
    /// vector outline was rasterized at `shaped.font_size`, so no bitmap
    /// scaling is needed). `rect` is the line box: glyphs are placed relative
    /// to `(rect.x, rect.y + shaped.baseline)` and every pixel is clipped to
    /// both `rect` and the frame. Pixels are source-over alpha blended with
    /// the glyph coverage multiplied into the text color's alpha.
    ///
    /// Glyphs that no loaded font could supply were marked with a fallback
    /// character during shaping; they are drawn with the legacy `font8x8`
    /// bitmap scaled to the font size, baseline-aligned and clipped to
    /// `rect`. A run with no glyphs at all (no fonts) delegates to
    /// [`Frame::draw_text`].
    pub fn draw_shaped_text(
        &mut self,
        rect: Rect,
        shaped: &ShapedText,
        color: Color,
        font_size: f32,
    ) {
        if color.a == 0
            || rect.width <= 0.0
            || rect.height <= 0.0
            || !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            return;
        }
        if shaped.is_bitmap_fallback() {
            self.draw_text(rect, &shaped.text, color, font_size);
            return;
        }
        let origin_x = rect.x;
        let baseline_y = rect.y + shaped.baseline;
        let fallback_size = if font_size.is_finite() && font_size > 0.0 {
            font_size
        } else {
            shaped.font_size.max(1.0)
        };
        for glyph in &shaped.glyphs {
            if let Some(raster) = &glyph.raster {
                let base_x = (origin_x + raster.x as f32).floor() as i32;
                let base_y = (baseline_y + raster.y as f32).floor() as i32;
                let width = raster.width as i32;
                let height = raster.height as i32;
                for row in 0..height {
                    for column in 0..width {
                        let coverage = raster.alpha[(row * width + column) as usize];
                        if coverage == 0 {
                            continue;
                        }
                        let x = base_x + column;
                        let y = base_y + row;
                        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
                            continue;
                        }
                        // Clip at pixel centers, like fill_rect/draw_image.
                        let center_x = x as f32 + 0.5;
                        let center_y = y as f32 + 0.5;
                        if center_x < rect.x
                            || center_x >= rect.x + rect.width
                            || center_y < rect.y
                            || center_y >= rect.y + rect.height
                        {
                            continue;
                        }
                        let alpha = ((color.a as u32 * coverage as u32 + 127) / 255) as u8;
                        if alpha == 0 {
                            continue;
                        }
                        self.blend_pixel(
                            x as u32,
                            y as u32,
                            Color::rgba(color.r, color.g, color.b, alpha),
                        );
                    }
                }
            } else if let Some(ch) = glyph.fallback_char {
                if ch.is_ascii_whitespace() {
                    continue;
                }
                // 8x8 bitmap cell: the bitmap font's baseline sits at the
                // bottom of its em cell, so align the cell bottom with the
                // shaped baseline.
                let cell_x = origin_x + glyph.x;
                let cell_top = baseline_y - fallback_size;
                let cell_width = if glyph.advance > 0.0 {
                    glyph.advance
                } else {
                    fallback_size * 0.5
                };
                self.draw_bitmap_glyph(
                    rect,
                    ch,
                    cell_x,
                    cell_top,
                    cell_width,
                    fallback_size,
                    color,
                );
            }
        }
    }

    /// Draw one `font8x8` glyph in an 8x8 cell scaled to `cell_width` x
    /// `cell_height`, clipped to `clip`. Columns/rows are filled as blocks
    /// like [`Frame::draw_text`] so the bitmap path stays deterministic.
    #[allow(clippy::too_many_arguments)]
    fn draw_bitmap_glyph(
        &mut self,
        clip: Rect,
        ch: char,
        cell_x: f32,
        cell_top: f32,
        cell_width: f32,
        cell_height: f32,
        color: Color,
    ) {
        let Some(glyph) = BASIC_FONTS.get(ch) else {
            return;
        };
        let x_scale = cell_width / 8.0;
        let y_scale = cell_height / 8.0;
        if x_scale <= 0.0 || y_scale <= 0.0 {
            return;
        }
        let clip_right = clip.x + clip.width;
        let clip_bottom = clip.y + clip.height;
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..8 {
                if bits & (1 << column) == 0 {
                    continue;
                }
                let glyph_x = cell_x + column as f32 * x_scale;
                let glyph_y = cell_top + row as f32 * y_scale;
                let left = glyph_x.max(clip.x);
                let right = (glyph_x + x_scale).min(clip_right);
                let top = glyph_y.max(clip.y);
                let bottom = (glyph_y + y_scale).min(clip_bottom);
                if right > left && bottom > top {
                    self.fill_rect(
                        Rect {
                            x: left,
                            y: top,
                            width: right - left,
                            height: bottom - top,
                        },
                        color,
                    );
                }
            }
        }
    }

    /// Write the frame as an RGBA PNG file.
    pub fn write_png(&self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let file = std::fs::File::create(path.as_ref()).map_err(|error| error.to_string())?;
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer
            .write_image_data(&self.pixels)
            .map_err(|error| error.to_string())
    }
}

/// Software display-list renderer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoftwareRenderer;

impl SoftwareRenderer {
    pub fn render(display: &DisplayList) -> Frame {
        let mut frame = Frame::new(display.width, display.height);
        for item in &display.items {
            match item {
                DisplayItem::Rect { rect, color } => frame.fill_rect(*rect, *color),
                DisplayItem::Text {
                    rect,
                    text,
                    color,
                    font_size,
                } => frame.draw_text(*rect, text, *color, *font_size),
                DisplayItem::ShapedText {
                    rect,
                    text,
                    color,
                    font_size,
                    shaped,
                } => {
                    if shaped.is_bitmap_fallback() {
                        frame.draw_text(*rect, text, *color, *font_size);
                    } else {
                        frame.draw_shaped_text(*rect, shaped, *color, *font_size);
                    }
                }
                DisplayItem::Image { rect, image } => frame.draw_image(*rect, image),
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::Document;
    use crate::font::{FontContext, ShapedGlyph, ShapedText, TextStyle};
    use crate::image::{ImageResource, ImageStatus};
    use crate::layout::LayoutEngine;
    use crate::paint::DisplayList;
    use crate::style::StyleResolver;
    use std::sync::Arc;

    fn bundled_fonts() -> FontContext {
        FontContext::from_font_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("fonts")
                .join("NotoSans-Regular.ttf"),
        )
        .expect("bundled OFL font loads")
    }

    fn render(html: &str, css: &str, width: f32) -> (Frame, DisplayList) {
        let document = Document::parse(html).unwrap();
        let styles = StyleResolver::from_css(css).compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, width);
        let display = DisplayList::build(&layout);
        let frame = SoftwareRenderer::render(&display);
        (frame, display)
    }

    fn four_color_image() -> ImageResource {
        ImageResource::from_rgba(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap()
    }

    fn image_document(html: &str, image: ImageResource) -> Document {
        let mut document = Document::parse(html).unwrap();
        let pic = document.find_first("img").unwrap();
        document.set_image(
            pic,
            ImageStatus::loaded("https://example.com/pic.png", image),
        );
        document
    }

    #[test]
    fn rasterizes_background_border_and_white_outside() {
        let (frame, display) = render(
            "<body><div class=\"box\">Hi</div></body>",
            "html, body { margin: 0; } .box { width: 100px; height: 50px; margin: 10px; background-color: red; border: 2px solid blue; color: white; font-size: 8px; }",
            200.0,
        );
        assert!(display.height >= 50);
        assert_eq!(frame.pixel(50, 30), Some(Color::RED));
        assert_eq!(frame.pixel(10, 10), Some(Color::BLUE));
        assert_eq!(frame.pixel(5, 5), Some(Color::WHITE));
    }

    #[test]
    fn rasterizes_text_pixels() {
        let (frame, _) = render(
            "<p>Hello</p>",
            "html, body, p { margin: 0; } p { font-size: 16px; color: black; background-color: white; }",
            200.0,
        );
        let black_pixels = frame
            .pixels
            .chunks_exact(4)
            .filter(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0)
            .count();
        assert!(black_pixels > 0, "text should paint black pixels");
    }

    #[test]
    fn png_snapshot_has_png_signature() {
        let (frame, _) = render(
            "<body><div style=\"width: 20px; height: 10px; background-color: red\"></div></body>",
            "html, body { margin: 0; }",
            30.0,
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("realwor-web-snapshot-test.png");
        frame.write_png(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
    }

    #[test]
    fn rasterizes_loaded_image_pixels_with_scaling() {
        let document = image_document(
            "<body><img id=\"pic\" src=\"pic.png\"></body>",
            four_color_image(),
        );
        let styles =
            StyleResolver::from_css("html, body { margin: 0; } img { width: 20px; height: 20px; }")
                .compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 20.0);
        let display = DisplayList::build(&layout);
        let frame = SoftwareRenderer::render(&display);

        assert_eq!((frame.width, frame.height), (20, 20));
        // Nearest-neighbor scaling of a 2x2 source into a 20x20 box:
        // each source pixel becomes a 10x10 destination block.
        assert_eq!(frame.pixel(5, 5), Some(Color::rgb(255, 0, 0)));
        assert_eq!(frame.pixel(15, 5), Some(Color::rgb(0, 255, 0)));
        assert_eq!(frame.pixel(5, 15), Some(Color::rgb(0, 0, 255)));
        assert_eq!(frame.pixel(15, 15), Some(Color::rgb(255, 255, 255)));
        assert_eq!(frame.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
        assert_eq!(frame.pixel(19, 19), Some(Color::rgb(255, 255, 255)));
    }

    #[test]
    fn rasterizes_image_with_source_over_alpha_blending() {
        // A half-transparent red pixel over the white frame.
        let document = image_document(
            "<body><img id=\"pic\" src=\"pic.png\"></body>",
            ImageResource::from_rgba(1, 1, vec![255, 0, 0, 128]).unwrap(),
        );
        let styles =
            StyleResolver::from_css("html, body { margin: 0; } img { width: 10px; height: 10px; }")
                .compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 100.0);
        let display = DisplayList::build(&layout);
        let frame = SoftwareRenderer::render(&display);

        // (255*128 + 255*127 + 127) / 255 = 255 for red, 127 for green/blue.
        assert_eq!(frame.pixel(5, 5), Some(Color::rgb(255, 127, 127)));
        assert_eq!(frame.pixel(0, 0), Some(Color::rgb(255, 127, 127)));
        assert_eq!(frame.pixel(99, 0), Some(Color::WHITE));
        assert_eq!(frame.pixel(9, 9), Some(Color::rgb(255, 127, 127)));
    }

    #[test]
    fn image_blit_is_clipped_to_the_frame() {
        let document = image_document(
            "<body><img id=\"pic\" src=\"pic.png\"></body>",
            four_color_image(),
        );
        let styles =
            StyleResolver::from_css("html, body { margin: 0; } img { width: 40px; height: 20px; }")
                .compute(&document);
        let layout = LayoutEngine::layout(&document, &styles, 10.0);
        let display = DisplayList::build(&layout);
        let frame = SoftwareRenderer::render(&display);

        assert_eq!((display.width, display.height), (10, 20));
        assert_eq!((frame.width, frame.height), (10, 20));
        // Only the left source column (red over blue) is inside the frame.
        assert_eq!(frame.pixel(0, 5), Some(Color::rgb(255, 0, 0)));
        assert_eq!(frame.pixel(9, 5), Some(Color::rgb(255, 0, 0)));
        assert_eq!(frame.pixel(5, 15), Some(Color::rgb(0, 0, 255)));
    }

    #[test]
    fn rasterizes_broken_image_indicator_and_alt_text() {
        let (frame, display) = render(
            "<body><img src=\"missing.png\" alt=\"Hi\"></body>",
            "html, body { margin: 0; }",
            200.0,
        );
        assert_eq!(display.images().count(), 0);
        assert_eq!(frame.pixel(0, 0), Some(Color::rgb(0x94, 0xA3, 0xB8)));
        assert_eq!(frame.pixel(1, 1), Some(Color::rgb(0xE8, 0xEC, 0xF2)));
        let black_pixels = frame
            .pixels
            .chunks_exact(4)
            .filter(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0)
            .count();
        assert!(black_pixels > 0, "alt text should paint dark pixels");
    }

    #[test]
    fn renders_shaped_glyphs_with_antialiasing_baseline_and_clipping() {
        let fonts = bundled_fonts();
        let document = Document::parse("<body><p>Hgy</p></body>").unwrap();
        let styles = StyleResolver::from_css(
            "html, body, p { margin: 0; } p { font-size: 48px; color: black; background-color: white; }",
        )
        .compute(&document);
        let layout = LayoutEngine::layout_with_fonts(&document, &styles, 300.0, &fonts);
        let display = DisplayList::build(&layout);
        let frame = SoftwareRenderer::render(&display);
        let (rect, shaped) = display
            .texts()
            .find_map(|item| match item {
                DisplayItem::ShapedText {
                    rect, shaped, text, ..
                } if text == "Hgy" => Some((*rect, Arc::clone(shaped))),
                _ => None,
            })
            .expect("shaped text item for <p>Hgy</p>");
        assert_eq!(shaped.glyph_count(), 3);

        // Every glyph was rasterized from its vector outline with coverage.
        assert!(shaped
            .glyphs
            .iter()
            .all(|glyph| glyph.raster.as_ref().is_some_and(|raster| raster.has_ink())));
        assert!(shaped.glyphs.iter().any(|glyph| glyph
            .raster
            .as_ref()
            .is_some_and(|raster| raster.has_antialiasing())));

        let baseline = rect.y + shaped.baseline;
        assert!(baseline > rect.y && baseline < rect.y + rect.height);
        let mut ink = 0usize;
        let mut fully_covered = 0usize;
        let mut antialiased = 0usize;
        let mut above_baseline = 0usize;
        let mut below_baseline = 0usize;
        let mut outside = 0usize;
        for y in 0..frame.height {
            for x in 0..frame.width {
                let pixel = frame.pixel(x, y).unwrap();
                if pixel == Color::WHITE {
                    continue;
                }
                let center_x = x as f32 + 0.5;
                let center_y = y as f32 + 0.5;
                let inside = center_x >= rect.x
                    && center_x < rect.x + rect.width
                    && center_y >= rect.y
                    && center_y < rect.y + rect.height;
                if !inside {
                    outside += 1;
                    continue;
                }
                ink += 1;
                if pixel.r == 0 && pixel.g == 0 && pixel.b == 0 {
                    fully_covered += 1;
                } else if pixel.r == pixel.g && pixel.g == pixel.b {
                    antialiased += 1;
                }
                if center_y < baseline {
                    above_baseline += 1;
                } else if center_y > baseline {
                    below_baseline += 1;
                }
            }
        }
        assert_eq!(outside, 0, "glyph ink must stay inside the text clip rect");
        assert!(ink > 0, "shaped text should paint pixels");
        assert!(fully_covered > 0, "glyph interiors should be fully covered");
        assert!(
            antialiased > 0,
            "glyph edges should be anti-aliased gray pixels"
        );
        assert!(
            above_baseline > 0,
            "ascender/cap ink should be above the baseline"
        );
        assert!(
            below_baseline > 0,
            "the descenders of g/y should be below the baseline"
        );
    }

    #[test]
    fn shaped_text_is_clipped_to_its_rect_and_frame() {
        let fonts = bundled_fonts();
        let shaped = Arc::new(fonts.shape("Hamburgefonstiv", &TextStyle::new(32.0)));
        assert!(shaped.width > 120.0);
        let clip = Rect {
            x: 4.0,
            y: 4.0,
            width: 60.0,
            height: shaped.line_height + 5.0,
        };
        let item = |rect: Rect| DisplayItem::ShapedText {
            rect,
            text: shaped.text.clone(),
            color: Color::BLACK,
            font_size: 32.0,
            shaped: Arc::clone(&shaped),
        };
        let clipped_display = DisplayList {
            width: 400,
            height: 80,
            items: vec![item(clip)],
        };
        let frame = SoftwareRenderer::render(&clipped_display);
        let count_ink = |frame: &Frame, rect: Rect| -> (usize, usize) {
            let mut inside = 0usize;
            let mut outside = 0usize;
            for y in 0..frame.height {
                for x in 0..frame.width {
                    if frame.pixel(x, y) == Some(Color::WHITE) {
                        continue;
                    }
                    let center_x = x as f32 + 0.5;
                    let center_y = y as f32 + 0.5;
                    if center_x >= rect.x
                        && center_x < rect.x + rect.width
                        && center_y >= rect.y
                        && center_y < rect.y + rect.height
                    {
                        inside += 1;
                    } else {
                        outside += 1;
                    }
                }
            }
            (inside, outside)
        };
        let (inside, outside) = count_ink(&frame, clip);
        assert!(
            inside > 0,
            "clipped shaped text still draws its visible part"
        );
        assert_eq!(outside, 0, "no glyph ink may escape the clip rect");

        // Without the narrow clip, glyphs continue to the right; the narrow
        // clip drops that ink rather than letting it overflow.
        let wide = Rect {
            width: shaped.width + 4.0,
            ..clip
        };
        let wide_display = DisplayList {
            width: 400,
            height: 80,
            items: vec![item(wide)],
        };
        let wide_frame = SoftwareRenderer::render(&wide_display);
        let (wide_inside, wide_outside) = count_ink(&wide_frame, wide);
        assert_eq!(wide_outside, 0);
        assert!(
            wide_inside > inside,
            "narrow clip should drop ink past its right edge: wide {wide_inside}, clipped {inside}"
        );

        // Frame clipping: a run positioned past the frame edge is cut off.
        let offscreen_display = DisplayList {
            width: 20,
            height: 40,
            items: vec![DisplayItem::ShapedText {
                rect: Rect {
                    x: -30.0,
                    y: 0.0,
                    width: 100.0,
                    height: shaped.line_height + 5.0,
                },
                text: shaped.text.clone(),
                color: Color::BLACK,
                font_size: 32.0,
                shaped: Arc::clone(&shaped),
            }],
        };
        let offscreen = SoftwareRenderer::render(&offscreen_display);
        assert_eq!((offscreen.width, offscreen.height), (20, 40));
        assert!(offscreen.pixels.len() == 20 * 40 * 4);
    }

    #[test]
    fn missing_glyphs_fall_back_to_bitmap_and_clip_to_the_rect() {
        // Synthetic shaped run: no vector raster, only a fallback character.
        let missing = ShapedText {
            text: "H".to_string(),
            font_size: 16.0,
            width: 16.0,
            ascent: 12.8,
            descent: 3.2,
            line_height: 19.2,
            baseline: 16.0,
            glyphs: vec![ShapedGlyph {
                glyph_id: 0,
                cluster: 0,
                cluster_len: 1,
                x: 0.0,
                y: 0.0,
                advance: 16.0,
                raster: None,
                fallback_char: Some('H'),
            }],
        };
        assert_eq!(missing.missing_glyph_count(), 1);
        let rect = Rect {
            x: 2.0,
            y: 2.0,
            width: 10.0,
            height: 20.0,
        };
        let mut frame = Frame::new(40, 30);
        frame.draw_shaped_text(rect, &missing, Color::BLACK, 16.0);
        let mut dark = 0usize;
        let mut outside = 0usize;
        for y in 0..30 {
            for x in 0..40 {
                if frame.pixel(x, y) != Some(Color::BLACK) {
                    continue;
                }
                let center_x = x as f32 + 0.5;
                let center_y = y as f32 + 0.5;
                if center_x >= rect.x
                    && center_x < rect.x + rect.width
                    && center_y >= rect.y
                    && center_y < rect.y + rect.height
                {
                    dark += 1;
                } else {
                    outside += 1;
                }
            }
        }
        assert!(
            dark > 0,
            "missing glyph must draw the font8x8 bitmap fallback"
        );
        assert_eq!(
            outside, 0,
            "the bitmap fallback is clipped to the text rect"
        );

        // A run with no glyphs at all (no font context) delegates to draw_text.
        let empty = ShapedText {
            text: "Hi".to_string(),
            font_size: 16.0,
            width: 16.0,
            ascent: 12.8,
            descent: 3.2,
            line_height: 19.2,
            baseline: 16.0,
            glyphs: Vec::new(),
        };
        assert!(empty.is_bitmap_fallback());
        let rect = Rect {
            x: 2.0,
            y: 2.0,
            width: 60.0,
            height: 20.0,
        };
        let mut via_shaped = Frame::new(80, 30);
        let mut via_bitmap = Frame::new(80, 30);
        via_shaped.draw_shaped_text(rect, &empty, Color::BLACK, 16.0);
        via_bitmap.draw_text(rect, "Hi", Color::BLACK, 16.0);
        assert_eq!(via_shaped.pixels, via_bitmap.pixels);
    }

    #[test]
    fn empty_font_context_keeps_the_legacy_bitmap_pipeline() {
        let document = Document::parse("<p>Hello</p>").unwrap();
        let styles = StyleResolver::from_css(
            "html, body, p { margin: 0; } p { font-size: 16px; color: black; }",
        )
        .compute(&document);
        let fonts = FontContext::empty();
        let legacy_layout = LayoutEngine::layout(&document, &styles, 200.0);
        let empty_layout = LayoutEngine::layout_with_fonts(&document, &styles, 200.0, &fonts);
        assert_eq!(legacy_layout, empty_layout);

        let legacy_display = DisplayList::build(&legacy_layout);
        let display = DisplayList::build_with_fonts(&empty_layout, &fonts);
        assert_eq!(display, legacy_display);
        assert!(display
            .items
            .iter()
            .all(|item| !matches!(item, DisplayItem::ShapedText { .. })));
        let frame = SoftwareRenderer::render(&display);
        assert_eq!(
            frame.pixels,
            SoftwareRenderer::render(&legacy_display).pixels
        );
        let black = frame
            .pixels
            .chunks(4)
            .filter(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0)
            .count();
        assert!(black > 0, "legacy bitmap text still paints black pixels");
    }
}
