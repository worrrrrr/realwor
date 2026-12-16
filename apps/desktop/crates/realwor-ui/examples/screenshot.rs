//! Render genuine screenshots of the Realwor shell with egui_kittest's
//! headless wgpu renderer (the same wgpu backend the real window uses).
//!
//! Usage:
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-ui --example screenshot
//!   cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-ui --example screenshot -- <output-dir>
//!
//! The images are written to `crates/realwor-ui/docs/` by default.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_ui::RealworApp;

struct DemoWorkspace {
    path: PathBuf,
}

impl DemoWorkspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("realwor-screenshot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("src")).expect("create demo workspace");
        fs::write(
            path.join("README.md"),
            "# Realwor\n\nA pure-Rust desktop AI coding agent.\n",
        )
        .unwrap();
        fs::write(
            path.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            path.join("src/main.rs"),
            "fn main() {\n    println!(\"hello from the demo workspace\");\n}\n",
        )
        .unwrap();
        fs::write(
            path.join("src/agent.rs"),
            "pub fn run() -> &'static str {\n    \"agent loop\"\n}\n",
        )
        .unwrap();
        Self { path }
    }
}

impl Drop for DemoWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn save(harness: &mut Harness<'static, RealworApp>, path: &Path) {
    let image = harness
        .render()
        .expect("headless wgpu render of the shell should succeed");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create output dir");
    }
    image.save(path).expect("save PNG");
    println!(
        "wrote {} ({}x{})",
        path.display(),
        image.width(),
        image.height()
    );
}

fn step_until(
    harness: &mut Harness<'static, RealworApp>,
    max_steps: usize,
    mut condition: impl FnMut(&RealworApp) -> bool,
) {
    for _ in 0..max_steps {
        harness.step();
        if condition(harness.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    panic!("condition not reached within {max_steps} steps");
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs"));
    println!("screenshot output dir: {}", out_dir.display());

    let demo = DemoWorkspace::new();
    let workspace = demo.path.clone();
    let mut harness: Harness<'static, RealworApp> = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_max_steps(160)
        .with_context_setup(|ctx| {
            // Same system-font fallback the real window installs via eframe's
            // `system_fonts` feature.
            ctx.add_font_provider(Arc::new(
                egui_system_font_provider::SystemFontProvider::new(),
            ));
        })
        .build_eframe(move |cc| RealworApp::new(cc, workspace));
    harness.run();

    // Open a file from the real explorer so the shell shows an editor tab too.
    harness.get_by_label("▸ src").click();
    harness.run();
    harness.get_by_label("· main.rs").click();
    harness.run();
    // Land back on the chat tab.
    harness.get_by_label("Chat · New session").click();
    harness.run();
    save(&mut harness, &out_dir.join("shell-chat.png"));

    // Browser tab: realwor-web rasterizes the built-in sample page.
    harness.get_by_label("Browser").click();
    harness.run();
    save(&mut harness, &out_dir.join("shell-browser.png"));

    // Approval dialog: a real /shell run pauses inside the runtime's
    // ApprovalHandler until the user answers.
    harness.get_by_label("Chat · New session").click();
    harness.run();
    harness
        .state_mut()
        .state_mut()
        .set_draft("/shell echo hello-from-realwor");
    harness.run();
    harness.get_by_label("Send").click();
    step_until(&mut harness, 400, |app| {
        app.state().pending_approval.is_some()
    });
    for _ in 0..8 {
        harness.step();
    }
    save(&mut harness, &out_dir.join("shell-approval.png"));

    // Answer the dialog so the worker thread is released before teardown.
    harness.get_by_label("Allow once").click();
    step_until(&mut harness, 800, |app| {
        app.state().pending_approval.is_none()
            && app
                .state()
                .active_session()
                .map(|session| !session.status.is_active())
                .unwrap_or(false)
    });
    println!("approval flow finished; screenshots complete");
}
