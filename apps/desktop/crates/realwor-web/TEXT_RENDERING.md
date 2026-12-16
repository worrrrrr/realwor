# Real text shaping and vector fonts (`realwor-web`)

The engine can shape text with real font metrics and rasterize vector glyphs
with anti-aliasing. The stack is pure Rust:

| Job | Crate | Notes |
| --- | --- | --- |
| Shaping (kerning, ligatures, bidi, script/fallback) | `cosmic-text` 0.14 (rustybuzz) | HarfBuzz port, no C |
| Font discovery / database | `fontdb` 0.16 | sysfont dirs + fontconfig XML parsing on Linux; no native library |
| Glyph rasterization | `swash` 0.2 (via `cosmic-text`'s `swash` feature) | outlines -> 8-bit alpha coverage |
| Vertical metrics | `ttf-parser` (via `cosmic-text`) | ascent/descent from the face used |

No Servo, Blink, WebKit, FreeType, HarfBuzz C, CoreText, DirectWrite or system
webview is used. TTF/OTF/CFF outlines are supported by swash; WOFF/WOFF2 are
not loaded by the engine itself.

## Enabling it in a host

The feature is **opt-in** so the historical placeholder metrics and bitmap
renderer remain the defaults for existing callers (and all pre-existing
tests). To render with real fonts:

```rust
use realwor_web::{
    DisplayList, Document, FontContext, LayoutEngine, SoftwareRenderer, StyleResolver,
};

// System discovery is the default. Use FontContext::from_font_file(path) or
// FontContext::from_font_data(bytes) for an isolated, deterministic font set.
let fonts = FontContext::with_system_fonts();

let document = Document::parse(html)?;
let styles = StyleResolver::from_css(css).compute(&document);

// Real shaped advances drive line breaking and inline box widths; each text
// box records its shaped run in LayoutBox::shaped.
let layout = LayoutEngine::layout_with_fonts(&document, &styles, viewport_width, &fonts);

// Shaped runs travel in the display list as DisplayItem::ShapedText.
// build_with_fonts additionally shapes control labels / alt text / markers.
let display = DisplayList::build_with_fonts(&layout, &fonts);

let frame = SoftwareRenderer::render(&display); // anti-aliased vector glyphs
```

`FontContext` is cheap to share (internally synchronized): create it once and
reuse it. `FontContext::default()` is `with_system_fonts()`.

The old pipeline is unchanged and remains the default:

```rust
let layout = LayoutEngine::layout(&document, &styles, width); // placeholder metrics
let display = DisplayList::build(&layout);                    // DisplayItem::Text
let frame = SoftwareRenderer::render(&display);               // font8x8 bitmap
```

With an **empty** `FontContext` (`FontContext::empty()`), `layout_with_fonts`
produces exactly the same `LayoutResult` as `layout` and
`DisplayList::build_with_fonts` produces the same display list as `build`;
text falls back to the 8x8 bitmap path.

## API summary

- `FontContext`
  - `empty()`, `with_system_fonts()`, `default()`
  - `from_font_data(Vec<u8>)`, `from_font_file(path)` — isolated font set
  - `add_font_data`, `add_font_file`, `with_system_and_font_data` — extend a context
  - `shape(text, &TextStyle)`, `shape_with_line_height(...)`,
    `shape_for_style(text, &ComputedStyle, line_height)`
  - `measure`, `measure_for_style`, `char_advance`, `char_advance_for_style`
  - `has_fonts`, `font_count`, `default_family`
- `TextStyle` — font size, first `font-family` entry, weight, italic, line
  height; `TextStyle::from_computed(&ComputedStyle)` maps the CSS subset.
- `ShapedText` — `text`, `font_size`, `width`, `ascent`, `descent`,
  `line_height`, `baseline`, `glyphs: Vec<ShapedGlyph>`.
  `ShapedGlyph` has `glyph_id`, source `cluster`/`cluster_len`, pen `x`/`y`,
  `advance`, optional `GlyphRaster` (x/y placement relative to baseline,
  width/height, coverage alpha) and `fallback_char` for missing glyphs.
- `LayoutEngine::layout_with_fonts(document, styles, width, &FontContext)`.
- `DisplayItem::ShapedText { rect, text, color, font_size, shaped }`.
- `DisplayList::build_with_fonts(&layout, &FontContext)`.
- `Frame::draw_shaped_text(rect, &ShapedText, color, font_size)` (called by
  `SoftwareRenderer::render`; usable directly).
- `LayoutBox::shaped: Option<Arc<ShapedText>>` — `None` for non-text boxes and
  for the placeholder path.

## Metrics and layout behavior

- **Wrapping rules are unchanged**: break before a character whose advance
  would overflow the available width; whitespace at the start of a new line
  is dropped. The advance used per character is the shaped advance of that
  character in the run's style (cached).
- **Line height** still follows the existing CSS rules (`line-height` px or
  factor, floor of 0.5em, default 1.2em). The font's own ascent/descent are
  used only to position the baseline inside the line box:
  `baseline = (line_height - (ascent + descent)) / 2 + ascent` (CSS
  half-leading). A run's `ascent`/`descent` are the maxima over the fonts
  that supplied its glyphs.
- **Final line runs are shaped as a whole**, so kerning and ligatures affect
  glyph positions and the text box width (`box.rect.width == shaped.width`).
  The wrapping decision uses the sum of per-character advances, so a line
  shaped with negative kerning may be slightly narrower than the measurement
  that admitted it; it never widens past the chosen limit for Latin text.
- **Inline box widths for controls/buttons and broken-image alt text** use the
  shaped text width when `layout_with_fonts` is used.
- **Paint clip box**: layout boxes remain line boxes. For shaped text paint
  grows the display item's clip height down to `baseline + descent` so
  descenders are not cut when the font's ascent+descent exceed `line-height`.
  Control labels/alt text are clipped to their label rect.
- **CJK/UTF-8**: `Buffer` shaping handles multi-byte clusters; with system
  fonts, cosmic-text's script fallback (e.g. a CJK font on Windows/macOS/Linux)
  supplies missing ideographs. With an isolated font that has no CJK coverage,
  those clusters have `glyph_id == 0` and are marked for bitmap fallback.
- **Missing glyphs**: a cluster with no glyph in any loaded font is recorded
  with `glyph_id == 0`, `raster == None`, and `fallback_char = Some(first
  char of the cluster)`. The rasterizer draws that character from `font8x8`,
  scaled to the run's font size, baseline-aligned and clipped to the text
  rect. Non-ASCII characters outside `font8x8`'s 128-glyph basic set keep
  their advance but draw nothing (the pre-existing bitmap behavior).
- **No fonts**: if `FontContext` has no faces, shaping returns an empty glyph
  list with the legacy placeholder metrics and rendering uses `draw_text`
  (font8x8) exactly as before.

## Checked-in test font

`assets/fonts/NotoSans-Regular.ttf` (Noto Sans Regular, hinted TTF, 621,572
bytes, SHA-256 `478c558ea716033cd60c03438f628dfa75694dcf6b5f6d505a2f05fd2b4f3823`)
is licensed under the SIL Open Font License 1.1; the license text is checked in
next to it as `assets/fonts/OFL.txt`. Source: `notofonts/notofonts.github.io`
(`fonts/NotoSans/hinted/ttf/NotoSans-Regular.ttf`), license text from
`google/fonts` (`ofl/notosans/OFL.txt`).

Tests use this font via `FontContext::from_font_file` so shaping results are
deterministic and independent of installed system fonts. The CJK shaping test
uses system fonts and skips itself (with an `eprintln!`) when no system CJK
font is installed or no system fonts are discovered. No system font is ever
committed.

## Tests

```
cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-web
cargo run  --manifest-path apps/desktop/Cargo.toml -p realwor-web --example text_demo
```

New coverage:

- `font::tests`: loading the bundled font, font count/isolation, ASCII
  shaping metrics (positions, advances, width, ascent/descent/baseline,
  coverage), GPOS kerning for `AV`, UTF-8 Latin clusters, conditional CJK
  shaping with system fallback, missing-glyph marking (private-use char),
  empty/no-font context placeholder metrics, invalid font rejection, computed
  style mapping.
- `layout::tests`: real box widths and shaped runs recorded; wrapping with
  real advances and unchanged rules; empty font context equals the legacy
  layout; button/alt widths follow shaped text.
- `paint::tests`: layout-shaped runs become `DisplayItem::ShapedText` with the
  expected rect/clip; `build_with_fonts` shapes control labels and alt text;
  plain `build` keeps `DisplayItem::Text`.
- `render::tests`: shaped glyph rasterization produces fully covered +
  anti-aliased pixels, ink above and below the baseline (descenders), all ink
  clipped to the text rect; synthetic clip test proves ink right of the rect
  is dropped and frame clipping holds; missing-glyph bitmap fallback is drawn
  and clipped; an empty glyph run equals `draw_text`; an empty font context
  keeps the legacy pipeline pixel-for-pixel.

## Limitations / what remains

- Layout still breaks lines per character (no word/line-break UAX #14, no
  hyphenation). Kerning is not included in the wrap measurement itself.
- Shaping is per run: kerning/ligatures across inline element boundaries
  (`<b>`) are not applied.
- RTL/bidi shaping is performed inside a run, but layout still positions
  inline boxes left-to-right and the existing wrapping/ordering rules are
  unchanged.
- `font-weight`/`font-style` are passed to cosmic-text's face matching; with a
  single isolated face, only that face is available. There is no synthetic
  bold and no synthetic oblique (italic text falls back to the regular face
  when no italic face is loaded).
- Color/emoji glyphs are reduced to their alpha coverage (monochrome text
  color); subpixel LCD masks are averaged to a single alpha value.
- Glyph coverage is copied into every shaped run (no shared glyph atlas) and
  shape-on-paint happens once per layout/`build_with_fonts`; repeated layouts
  re-rasterize. This favors simplicity/determinism over throughput.
- No CSS `letter-spacing`, `text-transform`, `text-decoration`, `text-shadow`
  or font fallback list ordering beyond the first `font-family`.
- `FontContext` uses a mutex per shape call; concurrent shaping serializes.
- Not enabled by default in `LayoutEngine::layout`/`DisplayList::build` to
  preserve the existing public behavior and tests; the UI can adopt the
  `_with_fonts` entry points in a follow-up.

## Dependency/build cost

Added direct dependencies (all MIT/Apache-2.0 style permissive, pure Rust,
no build scripts that compile C):
`cosmic-text` 0.14.2, `fontdb` 0.16. The `cosmic-text` subtree resolves to 55
unique crates (rustybuzz, swash, skrifa, ttf-parser, unicode-bidi/script/
linebreak/segmentation, rangemap, bitflags, sys-locale, memmap2, yazi, zeno,
...); `cargo tree -p realwor-web` now lists 87 unique crates in total, versus
the pre-existing TLS/image set. `Cargo.lock` changed (the workspace lock file
was updated by Cargo).

Measured on this machine (Windows x86_64, rustc 1.100.1, debug profile,
default parallel jobs): a **clean** `cargo build --manifest-path
apps/desktop/Cargo.toml -p realwor-web --lib` into a fresh target directory
took **72.3 s** (that includes the pre-existing rustls/ring, png, flate2,
webpki-roots deps). Subsequent rebuilds of `realwor-web` and the `text_demo`
example took about 7 s. The test binary grew accordingly; the checked-in font
is 621,572 bytes.
