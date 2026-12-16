//! Headless view test for the trusted-key controls and explicit plugin Run in
//! Settings → Plugins. The real `RealworApp` is driven through egui_kittest /
//! AccessKit with real button clicks; plugins are real core-wasm modules and
//! execution goes through the real host on the Run worker thread.

mod support;

use std::time::{Duration, Instant};

use ed25519_dalek::SigningKey;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_ui::state::AppState;
use realwor_ui::RealworApp;
use support::{verifying_key_hex, write_signed_wat_plugin_source, TestDir, GREETER_WAT};

const KEY_ID: &str = "release-2026";
const PLUGIN_ID: &str = "com.example.greeter";

fn persistent_harness(env: &TestDir) -> Harness<'static, RealworApp> {
    let state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");
    Harness::builder()
        .with_size(egui::vec2(1600.0, 2600.0))
        .with_max_steps(400)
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
        "condition not reached within {max_steps} steps: status={:?} plugin_error={:?} executing={} last_run={}",
        state.status.text,
        state.plugins.last_error,
        state.plugins.is_executing(),
        state.plugins.last_run.is_some(),
    );
}

#[test]
fn settings_plugin_panel_manages_trusted_keys_and_runs_signed_plugin_from_buttons() {
    let env = TestDir::new("view-plugin-run");
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let key_hex = verifying_key_hex(&signing_key);
    let source = env.child("source-signed");
    write_signed_wat_plugin_source(
        &source,
        PLUGIN_ID,
        "Signed Greeter",
        "1.0.0",
        &["log"],
        GREETER_WAT,
        KEY_ID,
        &signing_key,
    );

    let mut harness = persistent_harness(&env);
    harness.run();
    harness.get_by_label("Settings").click();
    harness.run();

    // Trusted-key controls and the explicit Run section are rendered.
    harness.get_by_label("Signing key id");
    harness.get_by_label("Public key (hex)");
    harness.get_by_label("Add trusted key");
    harness.get_by_label("Plugin input (JSON)");
    harness.get_by_label("Run plugin");

    // Fill the key/source fields and add the key through the real button.
    {
        let state = harness.state_mut().state_mut();
        state.plugins.key_id_input = KEY_ID.to_owned();
        state.plugins.key_hex_input = key_hex.clone();
        state.plugins.source_input = source.display().to_string();
    }
    harness.step();
    harness.get_by_label("Add trusted key").click();
    harness.run();
    {
        let state = harness.state().state();
        assert!(
            state.plugins.last_error.is_none(),
            "key add failed: {:?}",
            state.plugins.last_error
        );
        assert_eq!(
            state.plugins.trusted_keys().get(KEY_ID),
            Some(&key_hex),
            "trusted key must be stored by the real Add button"
        );
    }
    // The configured key is listed with its id and public key.
    harness.get_by_label(KEY_ID);
    harness.get_by_label(key_hex.as_str());
    harness.get_by_label("Remove key release-2026");

    // Install the signed plugin through the real button without the
    // allow-unsigned opt-in; the configured key verifies it.
    harness.get_by_label("Install plugin").click();
    harness.run();
    {
        let state = harness.state().state();
        assert_eq!(
            state.plugins.installed.len(),
            1,
            "signed install failed: {:?}",
            state.plugins.last_error
        );
        assert!(state.plugins.installed[0].signed);
        assert!(!state.plugins.installed[0].enabled);
        assert!(state.plugins.last_run.is_none());
    }

    // Enable through the real button; this alone must not execute.
    harness.get_by_label("Enable").click();
    harness.run();
    {
        let state = harness.state().state();
        assert!(state.plugins.installed[0].enabled);
        assert!(
            state.plugins.last_run.is_none(),
            "enabling must not execute the plugin"
        );
        assert!(!state.plugins.is_executing());
        assert_eq!(state.plugins.run_plugin_id, PLUGIN_ID);
    }

    // Explicit Run through the real button: the worker uses the real host and
    // the panel renders output, logs and fuel accounting.
    harness.get_by_label("Run plugin").click();
    step_until(&mut harness, 1500, |app| {
        let plugins = &app.state().plugins;
        plugins.last_run.is_some() || plugins.last_error.is_some()
    });
    {
        let state = harness.state().state();
        assert!(
            state.plugins.last_error.is_none(),
            "run error: {:?}",
            state.plugins.last_error
        );
        let record = state.plugins.last_run.as_ref().expect("run record");
        let result = record
            .result
            .as_ref()
            .unwrap_or_else(|error| panic!("signed plugin run failed: {error:?}"));
        assert_eq!(result.output, serde_json::json!({"ok": true}));
        assert_eq!(result.logs.len(), 1);
        assert_eq!(result.logs[0].message, "hello from greeter");
    }
    harness.run();
    // Rendered result: output code block, log line and fuel value.
    harness.get_by_label("Output");
    harness.get_by_label("info · hello from greeter");
    harness.get_by_label("Fuel used");

    // The trusted key row remains rendered and can be removed via its button.
    harness.get_by_label("Remove key release-2026").click();
    harness.run();
    {
        let state = harness.state().state();
        assert!(state.plugins.trusted_keys().is_empty());
        assert!(
            state.plugins.last_error.is_none(),
            "key removal failed: {:?}",
            state.plugins.last_error
        );
    }
    let raw = std::fs::read_to_string(env.data_dir().join("settings.json")).expect("settings.json");
    assert!(
        !raw.contains("plugin_trusted_keys"),
        "removed trusted key must be dropped from settings.json: {raw}"
    );
}
