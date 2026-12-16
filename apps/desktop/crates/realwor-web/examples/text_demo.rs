//! Render a demo page with real shaped text and vector glyphs.
//!
//! This is the opt-in path for hosts that want real fonts:
//!
//! 1. build a [`FontContext`] (system fonts by default, or an explicit
//!    file/buffer for deterministic output),
//! 2. lay out with `LayoutEngine::layout_with_fonts`,
//! 3. paint with `DisplayList::build` (or `build_with_fonts` so control
//!    labels and alt text are shaped too),
//! 4. rasterize with `SoftwareRenderer::render` — no extra font argument is
//!    needed because shaped runs carry their anti-aliased glyph bitmaps.
//!
//! Usage:
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-web --example text_demo
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-web --example text_demo -- out.png

use std::path::Path;

use realwor_web::{
    DisplayList, Document, FontContext, LayoutEngine, SoftwareRenderer, StyleResolver,
};

const HTML: &str = r#"
<html>
  <body>
    <div class="card">
      <div class="title">Realwor Web Engine</div>
      <div class="subtitle">Pure-Rust shaping (rustybuzz) + vector rasterization (swash)</div>
      <p class="body">The quick brown fox jumps over the lazy dog. AVATAR kerning, café, Grüße, Ångström.</p>
      <div class="row"><button>Vector text</button><input type="text" value="not bitmap8x8"></div>
    </div>
  </body>
</html>
"#;

const CSS: &str = r#"
html, body { margin: 0; }
body { background-color: #f1f5f9; padding: 16px; color: #0f172a; }
.card { width: 460px; padding: 16px; background-color: white; border: 2px solid #2563eb; }
.title { font-size: 24px; color: #0f172a; margin-bottom: 4px; }
.subtitle { font-size: 11px; color: #475569; margin-bottom: 14px; }
.body { font-size: 14px; line-height: 1.4; margin: 0 0 12px 0; }
.row { font-size: 14px; }
button { font-size: 14px; color: #0f172a; }
input { font-size: 14px; }
"#;

fn main() {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "apps/desktop/target/realwor-web-text-demo.png".to_string());

    // Prefer system discovery; fall back to the checked-in OFL Noto Sans so
    // the demo works on CI machines without fonts.
    let fonts = {
        let system = FontContext::with_system_fonts();
        if system.has_fonts() {
            system
        } else {
            let bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join("fonts")
                .join("NotoSans-Regular.ttf");
            FontContext::from_font_file(&bundled).expect("bundled OFL font loads")
        }
    };

    let document = Document::parse(HTML).expect("demo HTML should parse");
    let styles = StyleResolver::from_css(CSS).compute(&document);
    let layout = LayoutEngine::layout_with_fonts(&document, &styles, 520.0, &fonts);
    let display = DisplayList::build_with_fonts(&layout, &fonts);
    let shaped_items = display
        .items
        .iter()
        .filter(|item| matches!(item, realwor_web::DisplayItem::ShapedText { .. }))
        .count();
    let frame = SoftwareRenderer::render(&display);
    frame.write_png(&output).expect("PNG should be written");
    println!(
        "rendered {}x{} with {} font face(s), {} shaped text item(s) out of {} display items, to {}",
        frame.width,
        frame.height,
        fonts.font_count(),
        shaped_items,
        display.items.len(),
        output
    );
}
