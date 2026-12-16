//! End-to-end image demo: local HTTP server -> `PageLoader` (HTML, external
//! CSS, external JS, PNG) -> JavaScript DOM -> layout -> display list ->
//! software rasterizer -> PNG.
//!
//! Usage:
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-web --example image_demo
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-web --example image_demo -- out.png

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use realwor_web::{
    BrowserRuntime, DisplayList, LayoutEngine, PageLoader, SoftwareRenderer, StyleResolver,
};

const INDEX_HTML: &str = r#"<!doctype html>
<html><head><link rel="stylesheet" href="style.css"></head>
<body>
  <div class="card">
    <div class="title">Realwor Web Image Demo</div>
    <img id="logo" src="checker.png" alt="blue checkerboard" width="80">
    <div class="caption" id="caption">loading...</div>
  </div>
  <script src="app.js"></script>
</body></html>"#;

const STYLE_CSS: &str = r#"
html, body { margin: 0; }
body { background-color: #f1f5f9; padding: 24px; color: #0f172a; }
.card { width: 420px; padding: 16px; background-color: white; border: 2px solid #2563eb; }
.title { font-size: 16px; margin-bottom: 10px; }
.caption { font-size: 10px; color: #475569; margin-top: 10px; }
"#;

const APP_JS: &str = r#"document.getElementById('caption').textContent =
  'PNG fetched over local HTTP, decoded by realwor-web, laid out at 80x80 and rasterized with alpha blending.';"#;

/// Encode an 8x8 blue/light checkerboard PNG with the `png` crate.
fn checker_png() -> Vec<u8> {
    let size = 8u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            if (x / 2 + y / 2) % 2 == 0 {
                rgba.extend_from_slice(&[37, 99, 235, 255]); // opaque blue
            } else {
                rgba.extend_from_slice(&[203, 213, 225, 255]); // opaque light slate
            }
        }
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("PNG header");
        writer.write_image_data(&rgba).expect("PNG data");
    }
    bytes
}

/// Serve exactly `max_requests` demo resources from `127.0.0.1` and exit.
fn serve(max_requests: usize, png: Vec<u8>) -> (std::net::SocketAddr, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind demo server");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let address = listener.local_addr().expect("demo server address");
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut served = 0usize;
        while served < max_requests && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 4096];
                    loop {
                        match stream.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(count) => {
                                request.extend_from_slice(&buffer[..count]);
                                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let request = String::from_utf8_lossy(&request);
                    let path = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_ascii_whitespace().nth(1))
                        .unwrap_or("/");
                    let (content_type, body): (&str, Vec<u8>) = match path {
                        "/index.html" => ("text/html", INDEX_HTML.as_bytes().to_vec()),
                        "/style.css" => ("text/css", STYLE_CSS.as_bytes().to_vec()),
                        "/app.js" => ("text/javascript", APP_JS.as_bytes().to_vec()),
                        "/checker.png" => ("image/png", png.clone()),
                        _ => ("text/plain", b"not found".to_vec()),
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                    served += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
    (address, handle)
}

fn main() {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "apps/desktop/target/realwor-web-image-demo.png".to_string());

    let (address, server) = serve(4, checker_png());
    let page = PageLoader::default()
        .load_url(&format!("http://{address}/index.html"))
        .expect("demo page should load");
    server.join().expect("demo server thread");
    let css = page.css.clone();
    let images_loaded = page.images_loaded;
    let broken_images = page.broken_images;

    let mut runtime = BrowserRuntime::new(page.document);
    runtime.run_scripts().expect("demo scripts should run");
    let document = runtime.document.borrow().clone();
    let styles = StyleResolver::from_css(&css).compute(&document);
    let layout = LayoutEngine::layout(&document, &styles, 520.0);
    let display = DisplayList::build(&layout);
    let frame = SoftwareRenderer::render(&display);
    frame.write_png(&output).expect("PNG should be written");
    println!(
        "rendered {}x{} ({} display items, {} image item(s), {} image(s) loaded, {} broken) to {}",
        frame.width,
        frame.height,
        display.items.len(),
        display.images().count(),
        images_loaded,
        broken_images,
        output
    );
}
