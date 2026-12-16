//! Pure-Rust text shaping and vector font rasterization.
//!
//! The subsystem is built on three pure-Rust crates:
//!
//! - `cosmic-text` (rustybuzz/HarfBuzz port + fontdb + swash) shapes a text
//!   run into positioned glyphs, applies GPOS kerning/ligatures, performs
//!   script/bidi handling and falls back across loaded fonts for missing
//!   glyphs;
//! - `fontdb` discovers system fonts and stores explicitly loaded font files
//!   or byte buffers;
//! - `swash` turns the shaped glyph outlines into anti-aliased 8-bit alpha
//!   coverage bitmaps at the requested pixel size.
//!
//! No C/C++/system font library is involved. System font discovery is the
//! preferred default ([`FontContext::with_system_fonts`] /
//! [`FontContext::default`]); a host can instead load an explicit font file or
//! byte buffer ([`FontContext::from_font_file`], [`FontContext::from_font_data`])
//! and get a deterministic, isolated font set.
//!
//! Shaping is single-line: the caller breaks lines (the layout engine keeps
//! its existing wrapping rules) and then shapes the final run. `\r`/`\n` are
//! normalized to spaces so a stray control character cannot corrupt glyph
//! clusters.
//!
//! Missing glyphs: a cluster for which no loaded font has a glyph is recorded
//! with `glyph_id == 0` and [`ShapedGlyph::fallback_char`]. The renderer draws
//! those clusters with the legacy `font8x8` bitmap font (scaled to the run's
//! font size), so text never silently disappears. When a [`FontContext`] has
//! no fonts at all, shaping returns a [`ShapedText`] with no glyphs and
//! placeholder metrics; layout and rendering then use the legacy placeholder
//! metrics and bitmap path unchanged.
//!
//! This is intentionally *opt in* for layout/rendering so existing callers
//! (and 169 pre-existing unit tests) keep their current deterministic
//! behavior:
//!
//! ```text
//! let fonts = FontContext::with_system_fonts(); // or from_font_file(...)
//! let layout = LayoutEngine::layout_with_fonts(&document, &styles, 800.0, &fonts);
//! let display = DisplayList::build(&layout); // shaped runs travel in the display list
//! let frame = SoftwareRenderer::render(&display); // anti-aliased vector glyphs
//! ```
//!
//! Controls/alt text that are not laid out as text boxes are shaped by
//! [`DisplayList::build_with_fonts`].

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, PlatformFallback, Shaping, Style as CosmicStyle,
    SwashCache, SwashContent, Weight,
};
use fontdb::{Database, Source};

use crate::style::ComputedStyle;

/// An owned, resolved text style used for shaping.
///
/// This is deliberately separate from [`ComputedStyle`] so hosts can shape
/// text without constructing a CSS cascade. [`TextStyle::from_computed`]
/// reads the subset of CSS the engine currently understands.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// Font size in CSS pixels (already resolved; at least 1px).
    pub font_size: f32,
    /// Requested font family: the first `font-family` entry after unquoting,
    /// or `None` for the context default (generic sans-serif).
    pub font_family: Option<String>,
    /// CSS numeric font weight (100..=900, default 400).
    pub weight: u16,
    /// Italic/oblique request. The shaper selects an italic face when one is
    /// loaded; with a single regular face the text is drawn upright (no
    /// synthetic oblique is applied).
    pub italic: bool,
    /// Line box height in CSS pixels. Used only to place the baseline within
    /// the line box (half-leading); layout may override it per line.
    pub line_height: f32,
}

impl TextStyle {
    /// Default style at `font_size` with a 1.2 line-height.
    pub fn new(font_size: f32) -> Self {
        let font_size = sanitize_font_size(font_size);
        Self {
            font_size,
            font_family: None,
            weight: 400,
            italic: false,
            line_height: font_size * 1.2,
        }
    }

    /// Resolve the shaping-relevant properties from a computed style.
    pub fn from_computed(style: &ComputedStyle) -> Self {
        let font_size = font_size_for(style);
        let line_height = line_height_for(style);
        let font_family = style.get("font-family").and_then(|value| {
            value
                .split(',')
                .next()
                .map(|part| {
                    part.trim()
                        .trim_matches('"')
                        .trim_matches('\'')
                        .trim()
                        .to_string()
                })
                .filter(|name| !name.is_empty())
        });
        let weight = match style.get("font-weight").map(str::trim).unwrap_or("") {
            "bold" | "bolder" => 700,
            "normal" | "lighter" | "" => 400,
            other => other
                .parse::<u16>()
                .ok()
                .map(|weight| weight.clamp(100, 900))
                .unwrap_or(400),
        };
        let italic = matches!(
            style.get("font-style").map(str::trim).unwrap_or("normal"),
            "italic" | "oblique"
        );
        Self {
            font_size,
            font_family,
            weight,
            italic,
            line_height,
        }
    }

    /// Override the line box height used for baseline placement.
    pub fn with_line_height(mut self, line_height: f32) -> Self {
        if line_height.is_finite() && line_height > 0.0 {
            self.line_height = line_height;
        }
        self
    }
}

/// Parse a CSS length the way the layout engine did before the font
/// subsystem: `px` lengths, percentages against `percent_base`, bare `0`,
/// while `auto`/`none` are not lengths.
fn parse_css_length(value: &str, percent_base: f32) -> Option<f32> {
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
            .map(|percent| percent_base * percent / 100.0);
    }
    if let Some(px) = value.strip_suffix("px") {
        return px.trim().parse::<f32>().ok();
    }
    if value == "0" {
        return Some(0.0);
    }
    None
}

/// The font size declared by a computed style, resolved exactly like the
/// layout engine (which passes `percent_base = 0` and clamps to at least 1px).
pub fn font_size_for(style: &ComputedStyle) -> f32 {
    style
        .get("font-size")
        .and_then(|value| parse_css_length(value, 0.0))
        .unwrap_or(16.0)
        .max(1.0)
}

/// The line box height declared by a computed style.
///
/// This mirrors the layout engine's CSS `line-height` rules: a `px` length or
/// unitless factor is honored with a floor of half the font size; `normal`
/// (or anything unparseable) is 1.2x the font size.
pub fn line_height_for(style: &ComputedStyle) -> f32 {
    let size = font_size_for(style);
    let Some(value) = style.get("line-height") else {
        return size * 1.2;
    };
    let value = value.trim();
    if let Some(px) = parse_css_length(value, 0.0) {
        return px.max(size * 0.5);
    }
    let factor = value.parse::<f32>().unwrap_or(1.2);
    (size * factor).max(size * 0.5)
}

fn sanitize_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        font_size.max(1.0)
    } else {
        16.0
    }
}

/// An anti-aliased, 8-bit alpha coverage bitmap for one vector glyph.
///
/// `x`/`y` are the bitmap's top-left relative to the run origin and the run's
/// baseline: the baseline point of the glyph is at run origin, and the bitmap
/// starts at `(origin_x + x, baseline_y + y)`. `width * height == alpha.len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphRaster {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Row-major alpha coverage (0 = transparent, 255 = opaque).
    pub alpha: Vec<u8>,
}

impl GlyphRaster {
    /// Whether the bitmap has any non-transparent pixel.
    pub fn has_ink(&self) -> bool {
        self.alpha.iter().any(|&value| value > 0)
    }

    /// Whether the bitmap contains partially covered (anti-aliased) pixels.
    pub fn has_antialiasing(&self) -> bool {
        self.alpha.iter().any(|&value| value > 0 && value < 255)
    }
}

/// One shaped glyph positioned in a run.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedGlyph {
    /// Glyph id within the font that supplied the glyph (0 = `.notdef`,
    /// i.e. no loaded font has this cluster).
    pub glyph_id: u32,
    /// Byte offset of the source cluster in [`ShapedText::text`].
    pub cluster: usize,
    /// Byte length of the source cluster (may cover multiple characters, e.g.
    /// a base plus combining mark, or a ligature).
    pub cluster_len: usize,
    /// Pen position relative to the run origin, after shaping/kerning.
    pub x: f32,
    /// Baseline-relative vertical offset produced by shaping (usually 0).
    pub y: f32,
    /// Advance width in pixels (`advance == next glyph's x` when unkerned).
    pub advance: f32,
    /// Rasterized vector coverage for this glyph, or `None` when the glyph
    /// is blank (space) or was shaped without rasterization (measurement).
    pub raster: Option<GlyphRaster>,
    /// For missing glyphs (`glyph_id == 0`), the first character of the
    /// cluster so the renderer can draw the legacy `font8x8` bitmap glyph.
    pub fallback_char: Option<char>,
}

/// A shaped single-line text run.
///
/// `width` is the pen advance of the run; `ascent`/`descent` come from the
/// fonts that supplied the glyphs; `baseline` is the distance from the top of
/// the line box to the baseline, computed as
/// `(line_height - (ascent + descent)) / 2 + ascent` (CSS half-leading).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedText {
    /// The shaped text (`\r`/`\n` normalized to spaces).
    pub text: String,
    /// Font size in CSS pixels used for shaping.
    pub font_size: f32,
    /// Total pen advance in CSS pixels.
    pub width: f32,
    /// Ascent in CSS pixels (max over the glyphs' fonts).
    pub ascent: f32,
    /// Descent in CSS pixels (positive; max over the glyphs' fonts).
    pub descent: f32,
    /// Height of the line box this run was shaped for.
    pub line_height: f32,
    /// Baseline offset from the top of the line box, in CSS pixels.
    pub baseline: f32,
    /// Shaped glyphs in visual order.
    pub glyphs: Vec<ShapedGlyph>,
}

impl ShapedText {
    /// True when no glyphs could be shaped (no fonts); the caller should use
    /// placeholder metrics and the legacy bitmap renderer.
    pub fn is_bitmap_fallback(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Number of shaped glyphs (including spaces and missing glyphs).
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Number of glyphs that need the legacy `font8x8` fallback.
    pub fn missing_glyph_count(&self) -> usize {
        self.glyphs
            .iter()
            .filter(|glyph| glyph.glyph_id == 0)
            .count()
    }
}

/// Error loading a font file/buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    /// The file could not be read.
    Io(String),
    /// The bytes are not a parseable TrueType/OpenType collection.
    InvalidFont,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::Io(message) => write!(f, "could not read font file: {message}"),
            FontError::InvalidFont => write!(f, "unsupported or invalid font data"),
        }
    }
}

impl std::error::Error for FontError {}

struct FontState {
    font_system: FontSystem,
    swash_cache: SwashCache,
    /// Family used when a style does not name one (isolated fonts set this to
    /// the loaded family; system contexts use the generic sans-serif family).
    default_family: Option<String>,
    char_cache: HashMap<CharMetricKey, f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CharMetricKey {
    ch: char,
    family: Option<String>,
    size_bits: u32,
    weight: u16,
    italic: bool,
}

/// A font database, shaper and rasterizer.
///
/// Cheap to share behind an `Arc`: shaping takes an internal lock. With no
/// fonts loaded ([`FontContext::empty`]) everything degrades to placeholder
/// metrics and the legacy bitmap renderer.
pub struct FontContext {
    state: Mutex<FontState>,
}

impl fmt::Debug for FontContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontContext")
            .field("fonts", &self.font_count())
            .finish()
    }
}

impl Default for FontContext {
    /// System fonts, like [`FontContext::with_system_fonts`].
    fn default() -> Self {
        Self::with_system_fonts()
    }
}

impl FontContext {
    /// An empty context with no fonts: shaping returns no glyphs and layout
    /// falls back to placeholder metrics / bitmap text.
    pub fn empty() -> Self {
        Self::from_database(Database::new(), None)
    }

    /// Discover and load system fonts (the preferred default).
    ///
    /// Generic CSS families are bound to a family that actually exists among
    /// the discovered fonts, so `font-family: sans-serif/serif/monospace` and
    /// the default style resolve to a real face on Windows, macOS and Linux.
    /// If no system fonts are found the context behaves like
    /// [`FontContext::empty`].
    pub fn with_system_fonts() -> Self {
        let mut font_system = FontSystem::new();
        let db = font_system.db_mut();
        let families = default_system_families(db);
        if let Some((sans, serif, mono)) = families {
            db.set_sans_serif_family(sans);
            db.set_serif_family(serif);
            db.set_monospace_family(mono);
        }
        // A concrete default family also lets explicit `font-family` lists
        // start from a known face. `Family::SansSerif` resolves through the
        // database generics we just bound.
        let default_family = None;
        Self {
            state: Mutex::new(FontState {
                font_system,
                swash_cache: SwashCache::new(),
                default_family,
                char_cache: HashMap::new(),
            }),
        }
    }

    /// Load an isolated, deterministic font set from font bytes.
    ///
    /// Only this font is available to shaping; missing glyphs therefore go
    /// through the missing-glyph/bitmap fallback instead of system fonts.
    pub fn from_font_data(data: Vec<u8>) -> Result<Self, FontError> {
        if data.is_empty() {
            return Err(FontError::InvalidFont);
        }
        let mut db = Database::new();
        let id = add_font_bytes(&mut db, data).ok_or(FontError::InvalidFont)?;
        let family = face_family(&db, id);
        if let Some(name) = &family {
            db.set_sans_serif_family(name.clone());
            db.set_serif_family(name.clone());
            db.set_monospace_family(name.clone());
        }
        Ok(Self::from_database(db, family))
    }

    /// Load an isolated, deterministic font set from a font file.
    pub fn from_font_file(path: impl AsRef<Path>) -> Result<Self, FontError> {
        let data =
            std::fs::read(path.as_ref()).map_err(|error| FontError::Io(error.to_string()))?;
        Self::from_font_data(data)
    }

    /// Load system fonts and additionally add font bytes.
    pub fn with_system_and_font_data(data: Vec<u8>) -> Result<Self, FontError> {
        let context = Self::with_system_fonts();
        context.add_font_data(data)?;
        Ok(context)
    }

    /// Add font bytes to this context (in addition to any existing fonts).
    pub fn add_font_data(&self, data: Vec<u8>) -> Result<(), FontError> {
        if data.is_empty() {
            return Err(FontError::InvalidFont);
        }
        let mut state = self.lock();
        let id = add_font_bytes(state.font_system.db_mut(), data).ok_or(FontError::InvalidFont)?;
        let family = face_family(state.font_system.db(), id);
        if state.default_family.is_none() {
            if let Some(name) = family {
                let db = state.font_system.db_mut();
                db.set_sans_serif_family(name.clone());
                db.set_serif_family(name.clone());
                db.set_monospace_family(name.clone());
                state.default_family = Some(name);
            }
        }
        state.char_cache.clear();
        Ok(())
    }

    /// Add a font file to this context (in addition to any existing fonts).
    pub fn add_font_file(&self, path: impl AsRef<Path>) -> Result<(), FontError> {
        let data =
            std::fs::read(path.as_ref()).map_err(|error| FontError::Io(error.to_string()))?;
        self.add_font_data(data)
    }

    fn from_database(db: Database, default_family: Option<String>) -> Self {
        let font_system = FontSystem::new_with_locale_and_db_and_fallback(
            "en-US".to_string(),
            db,
            PlatformFallback,
        );
        Self {
            state: Mutex::new(FontState {
                font_system,
                swash_cache: SwashCache::new(),
                default_family,
                char_cache: HashMap::new(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, FontState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Number of loaded font faces.
    pub fn font_count(&self) -> usize {
        self.lock().font_system.db().faces().count()
    }

    /// Whether at least one font face is loaded.
    pub fn has_fonts(&self) -> bool {
        self.font_count() > 0
    }

    /// The family a style with no `font-family` resolves to, if any.
    pub fn default_family(&self) -> Option<String> {
        let state = self.lock();
        state.default_family.clone().or_else(|| {
            let db = state.font_system.db();
            let name = db.family_name(&Family::SansSerif);
            if db
                .faces()
                .any(|face| face.families.iter().any(|(family, _)| *family == name))
            {
                Some(name.to_string())
            } else {
                None
            }
        })
    }

    /// Shape `text` as one line using `style`'s line height.
    ///
    /// Glyph rasters are included. If the context has no fonts the returned
    /// run has no glyphs and placeholder metrics (see
    /// [`ShapedText::is_bitmap_fallback`]).
    pub fn shape(&self, text: &str, style: &TextStyle) -> ShapedText {
        let mut state = self.lock();
        shape_run(&mut state, text, style, style.line_height, true)
    }

    /// Shape `text` for a line box of `line_height` pixels (shapes, but does
    /// not rasterize glyphs; layout only needs metrics).
    pub fn measure_with_line_height(
        &self,
        text: &str,
        style: &TextStyle,
        line_height: f32,
    ) -> ShapedText {
        let mut state = self.lock();
        shape_run(&mut state, text, style, line_height, false)
    }

    /// Shape `text` and rasterize glyphs for a line box of `line_height`.
    pub fn shape_with_line_height(
        &self,
        text: &str,
        style: &TextStyle,
        line_height: f32,
    ) -> ShapedText {
        let mut state = self.lock();
        shape_run(&mut state, text, style, line_height, true)
    }

    /// Shape text from a computed style for a line box of `line_height`.
    pub fn shape_for_style(
        &self,
        text: &str,
        style: &ComputedStyle,
        line_height: f32,
    ) -> ShapedText {
        self.shape_with_line_height(text, &TextStyle::from_computed(style), line_height)
    }

    /// Advance width of `text` in pixels (shaped, with kerning/ligatures).
    pub fn measure(&self, text: &str, style: &TextStyle) -> f32 {
        let mut state = self.lock();
        shape_run(&mut state, text, style, style.line_height, false).width
    }

    /// Advance width of `text` from a computed style.
    pub fn measure_for_style(&self, text: &str, style: &ComputedStyle) -> f32 {
        self.measure(text, &TextStyle::from_computed(style))
    }

    /// Shaped advance width of a single character in pixels.
    pub fn char_advance(&self, ch: char, style: &TextStyle) -> f32 {
        let mut state = self.lock();
        if state.font_system.db().is_empty() {
            return placeholder_char(ch, style.font_size);
        }
        let key = CharMetricKey {
            ch,
            family: style.font_family.clone(),
            size_bits: style.font_size.to_bits(),
            weight: style.weight,
            italic: style.italic,
        };
        if let Some(width) = state.char_cache.get(&key) {
            return *width;
        }
        let mut buffer = [0u8; 4];
        let width = shape_run(
            &mut state,
            ch.encode_utf8(&mut buffer),
            style,
            style.line_height,
            false,
        )
        .width;
        state.char_cache.insert(key, width);
        width
    }

    /// Shaped advance width of a single character from a computed style.
    pub fn char_advance_for_style(&self, ch: char, style: &ComputedStyle) -> f32 {
        self.char_advance(ch, &TextStyle::from_computed(style))
    }
}

/// Placeholder advance for one character when no fonts are available (kept
/// byte-for-byte in sync with the layout engine's legacy metrics).
fn placeholder_char(ch: char, font_size: f32) -> f32 {
    if ch.is_ascii_whitespace() {
        font_size * 0.25
    } else if ch.is_ascii() {
        font_size * 0.5
    } else {
        font_size * 0.8
    }
}

fn placeholder_shaped(text: &str, font_size: f32, line_height: f32) -> ShapedText {
    let width: f32 = text.chars().map(|ch| placeholder_char(ch, font_size)).sum();
    let ascent = font_size * 0.8;
    let descent = font_size * 0.2;
    let baseline = (line_height - (ascent + descent)) / 2.0 + ascent;
    ShapedText {
        text: text.to_string(),
        font_size,
        width,
        ascent,
        descent,
        line_height,
        baseline,
        glyphs: Vec::new(),
    }
}

fn face_family(db: &Database, id: fontdb::ID) -> Option<String> {
    db.face(id)
        .and_then(|face| face.families.first())
        .map(|(name, _)| name.clone())
}

/// Load font bytes into `db`, returning the newly added face (if the bytes
/// parsed). fontdb's loader silently ignores invalid data, so compare the
/// face set before and after.
fn add_font_bytes(db: &mut Database, data: Vec<u8>) -> Option<fontdb::ID> {
    let before: Vec<fontdb::ID> = db.faces().map(|face| face.id).collect();
    db.load_font_source(Source::Binary(Arc::new(data)));
    db.faces()
        .find(|face| !before.contains(&face.id))
        .map(|face| face.id)
}

/// Bind CSS generic families to concrete families that exist in `db`.
fn default_system_families(db: &Database) -> Option<(String, String, String)> {
    let names: Vec<String> = db
        .faces()
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        .collect();
    if names.is_empty() {
        return None;
    }
    let pick = |preferred: &[&str], fallback_index: usize| -> String {
        for candidate in preferred {
            if let Some(name) = names
                .iter()
                .find(|name| name.eq_ignore_ascii_case(candidate))
            {
                return name.clone();
            }
        }
        names
            .get(fallback_index.min(names.len() - 1))
            .cloned()
            .unwrap_or_default()
    };
    let sans = pick(
        &[
            "Segoe UI",
            "Arial",
            "Helvetica",
            "Helvetica Neue",
            "Noto Sans",
            "DejaVu Sans",
            "Liberation Sans",
            "Roboto",
            "Open Sans",
        ],
        0,
    );
    let serif = pick(
        &[
            "Times New Roman",
            "Georgia",
            "Noto Serif",
            "DejaVu Serif",
            "Liberation Serif",
            "Cambria",
        ],
        names.len() - 1,
    );
    let mono = pick(
        &[
            "Consolas",
            "Courier New",
            "Noto Sans Mono",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Menlo",
            "Monaco",
        ],
        names.len() - 1,
    );
    Some((sans, serif, mono))
}

fn attrs_for<'a>(style: &'a TextStyle, default_family: &'a Option<String>) -> Attrs<'a> {
    let family = match style.font_family.as_deref() {
        Some(name) if name.eq_ignore_ascii_case("serif") => Family::Serif,
        Some(name) if name.eq_ignore_ascii_case("sans-serif") => Family::SansSerif,
        Some(name) if name.eq_ignore_ascii_case("monospace") => Family::Monospace,
        Some(name) if name.eq_ignore_ascii_case("cursive") => Family::Cursive,
        Some(name) if name.eq_ignore_ascii_case("fantasy") => Family::Fantasy,
        Some(name) => Family::Name(name),
        None => match default_family {
            Some(name) => Family::Name(name.as_str()),
            None => Family::SansSerif,
        },
    };
    Attrs::new()
        .family(family)
        .weight(Weight(style.weight.clamp(100, 900)))
        .style(if style.italic {
            CosmicStyle::Italic
        } else {
            CosmicStyle::Normal
        })
}

fn vertical_metrics(db: &Database, id: fontdb::ID, font_size: f32) -> Option<(f32, f32)> {
    db.with_face_data(id, |data, index| {
        let face = cosmic_text::ttf_parser::Face::parse(data, index).ok()?;
        let units_per_em = face.units_per_em() as f32;
        if units_per_em <= 0.0 {
            return None;
        }
        let ascent = face.ascender() as f32 / units_per_em * font_size;
        let descent = (-(face.descender() as f32) / units_per_em * font_size).max(0.0);
        Some((ascent.max(0.0), descent))
    })
    .flatten()
}

/// Shape a single line. When `rasterize` is false only metrics and glyph
/// positions are computed (no coverage bitmaps), which is what layout
/// measurement uses.
fn shape_run(
    state: &mut FontState,
    text: &str,
    style: &TextStyle,
    line_height: f32,
    rasterize: bool,
) -> ShapedText {
    let font_size = sanitize_font_size(style.font_size);
    let line_height = if line_height.is_finite() && line_height > 0.0 {
        line_height
    } else {
        font_size * 1.2
    };
    if text.is_empty() || state.font_system.db().is_empty() {
        return placeholder_shaped(text, font_size, line_height);
    }

    // Newlines would make cosmic-text produce multiple layout lines. The
    // engine's line breaker has already turned them into spaces; direct
    // callers get the same normalization here.
    let text: String = text
        .chars()
        .map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch })
        .collect();

    let attrs = attrs_for(style, &state.default_family);
    let metrics = Metrics::new(font_size, line_height);
    let mut buffer = Buffer::new(&mut state.font_system, metrics);
    buffer.set_size(&mut state.font_system, None, None);
    buffer.set_text(&mut state.font_system, &text, &attrs, Shaping::Advanced);
    buffer.shape_until_scroll(&mut state.font_system, false);

    let mut glyphs: Vec<ShapedGlyph> = Vec::new();
    let mut used_fonts: Vec<fontdb::ID> = Vec::new();
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let start = glyph.start.min(text.len());
            let end = glyph.end.min(text.len()).max(start);
            let cluster_char = text
                .get(start..end)
                .and_then(|cluster| cluster.chars().next());
            let glyph_id = glyph.glyph_id as u32;
            let fallback_char = if glyph_id == 0 { cluster_char } else { None };
            // `.notdef` (glyph 0) is not drawn as tofu: the renderer paints the
            // cluster's character with the legacy font8x8 bitmap instead.
            let raster = if rasterize && glyph_id != 0 {
                state
                    .swash_cache
                    .get_image_uncached(&mut state.font_system, physical.cache_key)
                    .and_then(|image| {
                        let width = image.placement.width;
                        let height = image.placement.height;
                        if width == 0 || height == 0 {
                            return None;
                        }
                        let alpha: Vec<u8> = match image.content {
                            SwashContent::Mask => image.data,
                            SwashContent::Color => {
                                image.data.chunks(4).map(|pixel| pixel[3]).collect()
                            }
                            SwashContent::SubpixelMask => image
                                .data
                                .chunks(3)
                                .map(|pixel| pixel[0].max(pixel[1]).max(pixel[2]))
                                .collect(),
                        };
                        Some(GlyphRaster {
                            x: physical.x + image.placement.left,
                            y: physical.y - image.placement.top,
                            width,
                            height,
                            alpha,
                        })
                    })
            } else {
                None
            };
            glyphs.push(ShapedGlyph {
                glyph_id,
                cluster: start,
                cluster_len: end - start,
                x: glyph.x + glyph.font_size * glyph.x_offset,
                y: glyph.y - glyph.font_size * glyph.y_offset,
                advance: glyph.w,
                raster,
                fallback_char,
            });
            if !used_fonts.contains(&glyph.font_id) {
                used_fonts.push(glyph.font_id);
            }
        }
    }

    // Font ascent/descent: use the vertical metrics of the fonts that supplied
    // glyphs (max so fallback glyphs are not clipped by the primary font's
    // smaller metrics).
    let mut ascent = 0.0f32;
    let mut descent = 0.0f32;
    if !glyphs.is_empty() {
        for id in &used_fonts {
            if let Some((font_ascent, font_descent)) =
                vertical_metrics(state.font_system.db(), *id, font_size)
            {
                ascent = ascent.max(font_ascent);
                descent = descent.max(font_descent);
            }
        }
    }
    if ascent <= 0.0 {
        ascent = font_size * 0.8;
    }
    if descent <= 0.0 {
        descent = font_size * 0.2;
    }

    let shaped_width = glyphs
        .iter()
        .map(|glyph| glyph.x + glyph.advance)
        .fold(0.0f32, f32::max)
        .max(0.0);
    let width = if glyphs.is_empty() {
        placeholder_shaped(&text, font_size, line_height).width
    } else {
        shaped_width
    };
    let baseline = (line_height - (ascent + descent)) / 2.0 + ascent;

    ShapedText {
        text,
        font_size,
        width,
        ascent,
        descent,
        line_height,
        baseline,
        glyphs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled_font_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("fonts")
            .join("NotoSans-Regular.ttf")
    }

    fn bundled_context() -> FontContext {
        FontContext::from_font_file(bundled_font_path()).expect("bundled OFL font loads")
    }

    #[test]
    fn loads_bundled_font_and_shapes_ascii() {
        let fonts = bundled_context();
        assert!(fonts.has_fonts());
        assert_eq!(
            fonts.font_count(),
            1,
            "isolated context loads only the bundled face"
        );
        assert_eq!(fonts.default_family().as_deref(), Some("Noto Sans"));

        let style = TextStyle::new(16.0);
        let run = fonts.shape("Hello", &style);
        assert!(!run.is_bitmap_fallback());
        assert_eq!(run.glyph_count(), 5);
        assert_eq!(run.text, "Hello");
        assert_eq!(run.missing_glyph_count(), 0);
        assert!(run.width > 0.0);
        // Real proportional metrics are not the 0.5em placeholder: "Hello"
        // at 16px is narrower than 5 * 8px.
        assert!(run.width < 40.0, "shaped width was {}", run.width);
        assert_ne!(run.width, placeholder_shaped("Hello", 16.0, 19.2).width);
        // Positions advance left-to-right by the glyph advances.
        let mut pen = 0.0f32;
        for glyph in &run.glyphs {
            assert!(
                (glyph.x - pen).abs() < 0.51,
                "glyph x {} vs pen {}",
                glyph.x,
                pen
            );
            assert!(glyph.advance > 0.0);
            pen = glyph.x + glyph.advance;
        }
        assert!((run.width - pen).abs() < 0.01);
        assert!((run.glyphs[0].x).abs() < 0.01);
        // Vertical metrics come from the font, and the baseline sits inside
        // the 1.2em line box.
        assert!(
            run.ascent > 12.0 && run.ascent < 20.0,
            "ascent {}",
            run.ascent
        );
        assert!(
            run.descent > 1.0 && run.descent < 8.0,
            "descent {}",
            run.descent
        );
        assert!((run.line_height - 19.2).abs() < 0.01);
        assert!(run.baseline > 0.0 && run.baseline < run.line_height);
        // Rasterized glyphs contain coverage.
        assert!(run
            .glyphs
            .iter()
            .all(|glyph| glyph.raster.as_ref().is_some_and(|raster| raster.has_ink())));
    }

    #[test]
    fn shaping_applies_kerning_and_unicode_clusters() {
        let fonts = bundled_context();
        let style = TextStyle::new(32.0);

        // "AV" is the classic kerning pair; shaped width is less than the
        // sum of the isolated advances when the font has a GPOS kern pair.
        let pair = fonts.shape("AV", &style);
        let isolated = fonts.char_advance('A', &style) + fonts.char_advance('V', &style);
        assert!(pair.width <= isolated + 0.01);
        assert!(
            pair.width < isolated - 0.05,
            "expected kerning for AV: pair {} isolated {}",
            pair.width,
            isolated
        );

        // UTF-8 multilingual Latin text shapes with byte-indexed clusters.
        let text = "café Grüße Ångström";
        let run = fonts.shape(text, &style);
        assert!(run.glyph_count() >= text.chars().count());
        assert_eq!(run.missing_glyph_count(), 0);
        for glyph in &run.glyphs {
            let cluster = &run.text[glyph.cluster..glyph.cluster + glyph.cluster_len];
            assert!(!cluster.is_empty(), "cluster must cover at least one byte");
            assert!(glyph.cluster + glyph.cluster_len <= run.text.len());
            assert!(
                glyph.glyph_id != 0,
                "unexpected missing glyph for {cluster:?}"
            );
            if !cluster.chars().all(char::is_whitespace) {
                assert!(glyph.raster.as_ref().is_some_and(|r| r.has_ink()));
            }
        }
    }

    #[test]
    fn shapes_cjk_when_a_system_cjk_font_is_available() {
        let fonts = FontContext::with_system_fonts();
        if !fonts.has_fonts() {
            eprintln!("skipping CJK shaping: no system fonts discovered");
            return;
        }
        let style = TextStyle::new(24.0);
        let run = fonts.shape("中文漢字", &style);
        if run.glyphs.is_empty() || run.glyphs.iter().all(|glyph| glyph.glyph_id == 0) {
            eprintln!("skipping CJK shaping: no system font covers CJK ideographs");
            return;
        }
        assert_eq!(
            run.missing_glyph_count(),
            0,
            "CJK should use fallback fonts"
        );
        assert!(run.glyph_count() >= 4);
        assert!(
            run.width > 24.0 * 2.0,
            "CJK glyphs should be full-width-ish: {}",
            run.width
        );
        for glyph in &run.glyphs {
            assert!(glyph.glyph_id != 0);
            assert!(glyph.advance > 0.0);
            assert!(glyph.raster.as_ref().is_some_and(|raster| raster.has_ink()));
        }
        // The isolated (Latin-only) bundled font treats CJK as missing glyphs
        // instead of pretending the glyphs exist.
        let isolated = bundled_context();
        let missing = isolated.shape("A中B", &style);
        let cjk = missing
            .glyphs
            .iter()
            .find(|glyph| run_text_char(&missing.text, glyph) == Some('中'))
            .expect("CJK cluster present");
        assert_eq!(cjk.glyph_id, 0);
        assert_eq!(cjk.fallback_char, Some('中'));
    }

    fn run_text_char(text: &str, glyph: &ShapedGlyph) -> Option<char> {
        text.get(glyph.cluster..glyph.cluster + glyph.cluster_len)
            .and_then(|cluster| cluster.chars().next())
    }

    #[test]
    fn missing_glyphs_are_marked_for_bitmap_fallback() {
        let fonts = bundled_context();
        let style = TextStyle::new(20.0);
        let run = fonts.shape("A\u{E000}B", &style);
        let missing: Vec<&ShapedGlyph> = run
            .glyphs
            .iter()
            .filter(|glyph| glyph.glyph_id == 0)
            .collect();
        assert_eq!(
            missing.len(),
            1,
            "private-use character has no glyph: {:?}",
            run.glyphs
        );
        assert_eq!(missing[0].fallback_char, Some('\u{E000}'));
        assert!(missing[0].raster.is_none());
        // The surrounding ASCII glyphs still shape normally.
        assert!(run
            .glyphs
            .iter()
            .filter(|glyph| glyph.glyph_id != 0)
            .all(|glyph| glyph.raster.as_ref().is_some_and(|raster| raster.has_ink())));
        assert_eq!(run.missing_glyph_count(), 1);
    }

    #[test]
    fn empty_and_no_font_contexts_fall_back_to_placeholder_metrics() {
        let fonts = FontContext::empty();
        assert!(!fonts.has_fonts());
        let style = TextStyle::new(10.0);
        let run = fonts.shape("Hello", &style);
        assert!(run.is_bitmap_fallback());
        assert!(run.glyphs.is_empty());
        assert_eq!(run.width, placeholder_shaped("Hello", 10.0, 12.0).width);
        assert_eq!(run.width, 25.0);
        assert_eq!(fonts.char_advance('a', &style), 5.0);
        assert_eq!(fonts.char_advance(' ', &style), 2.5);
        assert_eq!(fonts.char_advance('中', &style), 8.0);
        assert_eq!(fonts.measure("Hello", &style), 25.0);
        assert_eq!(run.ascent, 8.0);
        assert_eq!(run.descent, 2.0);
        assert_eq!(run.line_height, 12.0);
    }

    #[test]
    fn invalid_font_data_is_rejected() {
        assert_eq!(
            FontContext::from_font_data(Vec::new()).unwrap_err(),
            FontError::InvalidFont
        );
        assert_eq!(
            FontContext::from_font_data(b"not a font".to_vec()).unwrap_err(),
            FontError::InvalidFont
        );
        let missing = FontContext::from_font_file("definitely/not/a/font.ttf").unwrap_err();
        assert!(matches!(missing, FontError::Io(_)));
        let fonts = bundled_context();
        assert_eq!(
            fonts
                .add_font_data(b"still not a font".to_vec())
                .unwrap_err(),
            FontError::InvalidFont
        );
    }

    #[test]
    fn adding_font_data_to_an_empty_context_enables_shaping() {
        let fonts = FontContext::empty();
        assert!(!fonts.has_fonts());
        let data = std::fs::read(bundled_font_path()).expect("bundled font readable");
        fonts
            .add_font_data(data)
            .expect("valid font bytes are accepted");
        assert!(fonts.has_fonts());
        assert_eq!(fonts.default_family().as_deref(), Some("Noto Sans"));
        let run = fonts.shape("Hello", &TextStyle::new(16.0));
        assert!(!run.is_bitmap_fallback());
        assert!(run.glyph_count() >= 5);
        assert!(run.width > 0.0);

        // `from_font_data` builds the same isolated context in one step.
        let from_data =
            FontContext::from_font_data(std::fs::read(bundled_font_path()).unwrap()).unwrap();
        assert_eq!(from_data.font_count(), 1);
        assert_eq!(from_data.measure("Hello", &TextStyle::new(16.0)), run.width);
    }

    #[test]
    fn computed_styles_map_to_text_styles() {
        let mut style = ComputedStyle::default();
        style.set("font-size", "20px");
        style.set("font-family", "\"Noto Sans\", sans-serif");
        style.set("font-weight", "bold");
        style.set("font-style", "italic");
        style.set("line-height", "1.5");
        let text = TextStyle::from_computed(&style);
        assert_eq!(text.font_size, 20.0);
        assert_eq!(text.font_family.as_deref(), Some("Noto Sans"));
        assert_eq!(text.weight, 700);
        assert!(text.italic);
        assert_eq!(text.line_height, 30.0);
        assert_eq!(font_size_for(&style), 20.0);
        assert_eq!(line_height_for(&style), 30.0);

        let mut defaults = ComputedStyle::default();
        defaults.set("line-height", "24px");
        assert_eq!(TextStyle::from_computed(&defaults).font_size, 16.0);
        assert_eq!(TextStyle::from_computed(&defaults).line_height, 24.0);
    }
}
