//! Render a small demo page to PNG with the headless software backend.
//!
//! Usage:
//!   cargo run --manifest-path apps/desktop/Cargo.toml --example snapshot
//!   cargo run --manifest-path apps/desktop/Cargo.toml --example snapshot -- out.png

use realwor_web::{DisplayList, Document, LayoutEngine, SoftwareRenderer, StyleResolver};

fn main() {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "apps/desktop/target/realwor-web-demo.png".to_string());

    let html = r#"
<html>
  <body>
    <div class="card">
      <div class="title">Realwor Web Engine</div>
      <div class="subtitle">pure Rust; no Servo, CEF, Electron, Tauri or webview</div>
      <div class="bar blue">HTML tokenizer + DOM</div>
      <div class="bar green">CSS parser + selector + cascade</div>
      <div class="bar orange">CSS box model + layout + wrapping</div>
      <div class="bar purple">Display list + software rasterizer + PNG</div>
    </div>
  </body>
</html>
"#;

    let css = r#"
html, body { margin: 0; }
body { background-color: #f1f5f9; padding: 16px; }
.card { width: 440px; padding: 16px; background-color: white; border: 2px solid #2563eb; }
.title { font-size: 16px; color: #0f172a; margin-bottom: 8px; }
.subtitle { font-size: 8px; color: #475569; margin-bottom: 14px; }
.bar { margin-top: 8px; padding: 6px; border: 1px solid #334155; color: white; font-size: 10px; }
.blue { background-color: #2563eb; }
.green { background-color: #15803d; }
.orange { background-color: #c2410c; }
.purple { background-color: #6d28d9; }
"#;

    let document = Document::parse(html).expect("demo HTML should parse");
    let styles = StyleResolver::from_css(css).compute(&document);
    let layout = LayoutEngine::layout(&document, &styles, 520.0);
    let display = DisplayList::build(&layout);
    let frame = SoftwareRenderer::render(&display);
    frame.write_png(&output).expect("PNG should be written");
    println!(
        "rendered {}x{} ({} display items) to {}",
        frame.width,
        frame.height,
        display.items.len(),
        output
    );
}
