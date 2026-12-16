//! Headless view tests for the Settings → Plugins and Settings → Updates
//! sections: the real `RealworApp` is driven through egui_kittest/AccessKit and
//! the real buttons are clicked. Tests use a temporary data directory and a
//! loopback HTTP server; no window, GPU or external network is involved.

mod support;

use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_ui::state::AppState;
use realwor_ui::update::current_target;
use realwor_ui::RealworApp;
use support::{write_plugin_source, TestDir, UpdateServer, UpdateServerConfig};

fn persistent_harness(env: &TestDir) -> Harness<'static, RealworApp> {
    let state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");
    Harness::builder()
        // A tall viewport keeps the Plugins and Updates sections (below the
        // provider cards in the Settings scroll area) on screen for real clicks.
        .with_size(egui::vec2(1600.0, 2000.0))
        .with_max_steps(300)
        .allow_missing_glyphs()
        .build_eframe(move |cc| {
            realwor_ui::theme::install(&cc.egui_ctx);
            RealworApp::from_state(state)
        })
}

fn step_until(
    harness: &mut Harness<'static, RealworApp>,
    max_steps: usize,
    mut condition: impl FnMut(&RealworApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    for _ in 0..max_steps {
        harness.step();
        if condition(harness.state()) {
            return;
        }
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let state = harness.state().state();
    panic!(
        "condition not reached within {max_steps} steps: status={:?} update_error={:?} update_checking={} update_downloading={} update_available={} update_downloaded={}",
        state.status.text,
        state.update.last_error,
        state.update.checking,
        state.update.downloading,
        state.update.available.is_some(),
        state.update.downloaded.is_some(),
    );
}

#[test]
fn settings_plugin_panel_installs_enables_and_removes_through_real_buttons() {
    let env = TestDir::new("view-plugins");
    let source = env.child("source-greeter");
    write_plugin_source(
        &source,
        "com.example.greeter",
        "Greeter Test",
        "1.2.0",
        &["log", "workspace.read"],
    );

    let mut harness = persistent_harness(&env);
    harness.run();
    harness.get_by_label("Settings").click();
    harness.run();

    // The Plugins and Updates sections are part of the real Settings tab.
    harness.get_by_label("Plugin source directory");
    harness.get_by_label("Allow unsigned plugin (development only)");
    harness.get_by_label("Replace an existing plugin with the same id");
    harness.get_by_label("Install plugin");
    harness.get_by_label("Refresh plugin list");
    harness.get_by_label("No plugins are installed in this registry.");
    harness.get_by_label("Update manifest URL");
    harness.get_by_label("Check for updates");
    harness.get_by_label("Stage update");

    // Fill the source directory then click Install with the secure defaults.
    harness.state_mut().state_mut().plugins.source_input = source.display().to_string();
    harness.step();
    harness.get_by_label("Install plugin").click();
    harness.run();

    let state = harness.state().state();
    assert!(state.plugins.installed.is_empty());
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("unsigned install error");
    assert!(error.contains("unsigned"), "error: {error}");
    // The panel renders the failure text.
    harness.get_by_label(format!("Plugin operation failed: {error}").as_str());

    // Tick the explicit allow-unsigned opt-in, then click Install again.
    harness
        .get_by_label("Allow unsigned plugin (development only)")
        .click();
    harness.run();
    assert!(harness.state().state().plugins.allow_unsigned);
    harness.get_by_label("Install plugin").click();
    harness.run();

    let state = harness.state().state();
    assert_eq!(state.plugins.installed.len(), 1);
    assert_eq!(state.plugins.installed[0].manifest.name, "Greeter Test");
    assert!(!state.plugins.installed[0].enabled);
    // The installed row is rendered with its real metadata and actions.
    harness.get_by_label("Greeter Test");
    harness.get_by_label("v1.2.0");
    harness.get_by_label("unsigned");
    harness.get_by_label("Enable");

    // Enable through the real row button, then remove through the real button.
    harness.get_by_label("Enable").click();
    harness.run();
    assert!(harness.state().state().plugins.installed[0].enabled);
    harness.get_by_label("Disable");
    harness.get_by_label("Remove").click();
    harness.run();

    let state = harness.state().state();
    assert!(state.plugins.installed.is_empty());
    assert!(!env
        .data_dir()
        .join("plugins")
        .join("com.example.greeter")
        .exists());
    harness.get_by_label("No plugins are installed in this registry.");
    assert!(harness.query_by_label("Greeter Test").is_none());
}

#[test]
fn settings_updates_panel_checks_downloads_and_stages_from_local_http() {
    let env = TestDir::new("view-updates");
    let payload = b"view-test-update-artifact-bytes".to_vec();
    let server = UpdateServer::start(UpdateServerConfig {
        version: "99.0.0".to_owned(),
        target: current_target().to_owned(),
        notes: "View test release notes".to_owned(),
        payload: payload.clone(),
        sha256_override: None,
    });

    let mut harness = persistent_harness(&env);
    harness.run();
    harness.get_by_label("Settings").click();
    harness.run();
    harness.get_by_label("Update manifest URL");

    // Fill the manifest URL and click the real Check button.
    harness.state_mut().state_mut().update.manifest_url = server.manifest_url.clone();
    harness.step();
    harness.get_by_label("Check for updates").click();
    step_until(&mut harness, 1000, |app| {
        app.state().update.available.is_some() || app.state().update.last_error.is_some()
    });

    {
        let state = harness.state().state();
        assert!(
            state.update.last_error.is_none(),
            "check error: {:?}",
            state.update.last_error
        );
        let available = state.update.available.as_ref().expect("available update");
        assert_eq!(available.version, "99.0.0");
        assert_eq!(available.notes.as_deref(), Some("View test release notes"));
    }
    harness.run();
    // The real panel renders the available version and notes.
    harness.get_by_label("99.0.0");
    harness.get_by_label("View test release notes");

    // Download and verify through the real button.
    harness.get_by_label("Download update").click();
    step_until(&mut harness, 1000, |app| {
        app.state().update.downloaded.is_some() || app.state().update.last_error.is_some()
    });
    {
        let state = harness.state().state();
        assert!(
            state.update.last_error.is_none(),
            "download error: {:?}",
            state.update.last_error
        );
        let downloaded = state.update.downloaded.as_ref().expect("verified download");
        assert_eq!(downloaded.bytes, payload);
    }
    harness.run();

    // Stage through the real button: bytes land under <data-dir>/updates and
    // the running executable is untouched.
    harness.get_by_label("Stage update").click();
    harness.run();
    {
        let state = harness.state().state();
        let staged = state.update.staged.as_ref().expect("staged update");
        assert_eq!(staged.version, "99.0.0");
        assert_eq!(staged.target, current_target());
        let updates_dir = env.data_dir().join("updates");
        assert!(staged.path.starts_with(&updates_dir));
        assert_eq!(std::fs::read(&staged.path).expect("staged bytes"), payload);
        assert!(updates_dir.join("staged-update.json").is_file());
        assert!(state.update.last_error.is_none());
    }
    harness.get_by_label("Discard staged update");
    // The manifest URL was persisted when the check started.
    let raw = std::fs::read_to_string(env.data_dir().join("settings.json")).expect("settings.json");
    let settings: serde_json::Value = serde_json::from_str(&raw).expect("settings json");
    assert_eq!(settings["update_manifest_url"], server.manifest_url);
    assert_eq!(
        server.request_count(),
        2,
        "one manifest request and one asset request"
    );
}
