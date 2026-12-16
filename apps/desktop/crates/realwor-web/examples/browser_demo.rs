//! End-to-end demo: HTML/DOM -> JavaScript mutates DOM -> CSS/layout ->
//! software rasterizer -> PNG.
//!
//! Run with:
//!   cargo run --manifest-path apps/desktop/Cargo.toml --example browser_demo

use realwor_web::{
    BrowserRuntime, DisplayList, Document, LayoutEngine, SoftwareRenderer, StyleResolver,
};

fn main() {
    let output = "apps/desktop/target/realwor-web-js-demo.png";
    let html = r#"
<html>
  <body>
    <div id="app" class="card">Before JavaScript</div>
    <script>
      let node = document.getElementById("app");
      node.textContent = "DOM updated by our JavaScript interpreter";
      node.setAttribute("data-state", "ready");
    </script>
  </body>
</html>
"#;
    let css = r#"
html, body { margin: 0; }
body { background-color: #f1f5f9; padding: 16px; }
.card { width: 420px; padding: 16px; background-color: white; border: 2px solid #2563eb; color: #0f172a; font-size: 14px; }
"#;

    let document = Document::parse(html).expect("demo HTML should parse");
    let mut runtime = BrowserRuntime::new(document);
    runtime.run_scripts().expect("demo script should run");
    let document = runtime.document.borrow().clone();

    let styles = StyleResolver::from_css(css).compute(&document);
    let layout = LayoutEngine::layout(&document, &styles, 480.0);
    let display = DisplayList::build(&layout);
    let frame = SoftwareRenderer::render(&display);
    frame.write_png(output).expect("PNG should be written");
    println!(
        "rendered {}x{} after JS execution to {}",
        frame.width, frame.height, output
    );
}
