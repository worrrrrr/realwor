//! Headless tests for trusted plugin signing keys and explicit plugin
//! execution in the desktop UI.
//!
//! Each test opens the real `AppState` against a temporary data directory.
//! Plugin sources contain real core-wasm modules assembled from the WAT
//! fixtures and are installed through `realwor_plugins::PluginRegistry`;
//! execution uses the real `PluginHost` on the UI state's Run worker thread.
//! No fake host, network or window is involved.

mod support;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ed25519_dalek::SigningKey;
use realwor_plugins::Limits;
use realwor_ui::plugins::{PluginRunErrorKind, PluginRunRecord};
use realwor_ui::state::{AppState, StatusKind, UiAction};
use support::{
    verifying_key_hex, write_signed_wat_plugin_source, write_wat_plugin_source, TestDir,
    GREETER_WAT, SPIN_WAT, TRAP_WAT,
};

const KEY_ID: &str = "release-2026";
const PLUGIN_ID: &str = "com.example.greeter";
const PLUGIN_NAME: &str = "Greeter Test";

fn admin_state(env: &TestDir) -> AppState {
    AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state")
}

fn add_key(state: &mut AppState, key_id: &str, key_hex: &str) {
    state.plugins.key_id_input = key_id.to_owned();
    state.plugins.key_hex_input = key_hex.to_owned();
    state.apply_action(UiAction::AddTrustedPluginKey);
}

/// Pump the UI state until the in-flight Run worker has delivered a record.
fn wait_for_run(state: &mut AppState, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        state.pump_backend();
        if !state.plugins.is_executing() && state.plugins.last_run.is_some() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Start an explicit Run of `plugin_id` and return the completed record.
fn run_plugin(state: &mut AppState, plugin_id: &str) -> PluginRunRecord {
    state.plugins.run_plugin_id = plugin_id.to_owned();
    state.apply_action(UiAction::RunPlugin);
    assert!(
        state.plugins.last_error.is_none(),
        "run of {plugin_id} did not start: {:?}",
        state.plugins.last_error
    );
    assert!(
        state.plugins.is_executing(),
        "Run must be asynchronous (worker thread in flight)"
    );
    assert!(
        wait_for_run(state, Duration::from_secs(30)),
        "run of {plugin_id} did not finish in time"
    );
    assert!(!state.plugins.is_executing());
    state.plugins.last_run.clone().expect("run record")
}

fn install(state: &mut AppState, source: &Path) {
    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    assert!(
        state.plugins.last_error.is_none(),
        "install of {} failed: {:?}",
        source.display(),
        state.plugins.last_error
    );
}

fn enable(state: &mut AppState, plugin_id: &str) {
    state.apply_action(UiAction::SetPluginEnabled {
        plugin_id: plugin_id.to_owned(),
        enabled: true,
    });
    assert!(state.plugins.last_error.is_none());
}

// ---------------------------------------------------------------------------
// Trusted key management
// ---------------------------------------------------------------------------

#[test]
fn trusted_keys_are_validated_persisted_and_removed_without_partial_writes() {
    let env = TestDir::new("plugin-trusted-keys");
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let key_hex = verifying_key_hex(&signing_key);
    let mut state = admin_state(&env);
    let settings_path = env.data_dir().join("settings.json");
    let before = fs::read_to_string(&settings_path).expect("settings.json written on open");
    assert!(!before.contains("plugin_trusted_keys"), "{before}");
    assert!(state.plugins.trusted_keys().is_empty());

    // Every invalid shape is rejected before the map changes.
    let invalid: [(&str, &str); 6] = [
        ("", &key_hex),
        ("has space", &key_hex),
        ("-leading-dash", &key_hex),
        (KEY_ID, ""),
        (KEY_ID, "zz"),
        (KEY_ID, "abcd"),
    ];
    for (key_id, hex) in invalid {
        add_key(&mut state, key_id, hex);
        assert!(
            state.plugins.last_error.is_some(),
            "invalid key `{key_id}` / `{hex}` must be rejected"
        );
        assert_eq!(state.status.kind, StatusKind::Error);
        assert!(
            state.plugins.trusted_keys().is_empty(),
            "a rejected key must not be partially stored"
        );
        assert!(state.plugins.last_message.is_none());
        assert_eq!(
            fs::read_to_string(&settings_path).expect("settings readable"),
            before,
            "a rejected key must not rewrite settings.json"
        );
    }

    // A valid key is accepted; hex is normalised to lowercase.
    add_key(&mut state, KEY_ID, &key_hex.to_ascii_uppercase());
    assert!(
        state.plugins.last_error.is_none(),
        "valid key rejected: {:?}",
        state.plugins.last_error
    );
    assert_eq!(state.status.kind, StatusKind::Success);
    assert_eq!(state.plugins.trusted_keys().get(KEY_ID), Some(&key_hex));
    assert_eq!(state.plugins.trusted_keys().len(), 1);
    assert!(state.plugins.key_id_input.is_empty());
    assert!(state.plugins.key_hex_input.is_empty());
    let raw = fs::read_to_string(&settings_path).expect("settings.json");
    let settings: serde_json::Value = serde_json::from_str(&raw).expect("settings json");
    assert_eq!(settings["plugin_trusted_keys"][KEY_ID], key_hex.as_str());
    assert!(
        !raw.contains("api_key"),
        "trusted keys must not introduce API key storage: {raw}"
    );

    // Adding the same key id again (even with another key) is refused and never
    // overwrites the configured key.
    let other_key = SigningKey::from_bytes(&[8u8; 32]);
    let other_hex = verifying_key_hex(&other_key);
    add_key(&mut state, KEY_ID, &other_hex);
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("duplicate must fail");
    assert!(error.contains("already configured"), "error: {error}");
    assert_eq!(
        state.plugins.trusted_keys().get(KEY_ID),
        Some(&key_hex),
        "duplicate key id must not overwrite the configured key"
    );
    assert_eq!(state.status.kind, StatusKind::Error);

    // A second key id is accepted alongside the first, sorted by id.
    add_key(&mut state, "backup-key", &other_hex);
    assert!(state.plugins.last_error.is_none());
    assert_eq!(state.plugins.trusted_keys().len(), 2);
    assert_eq!(
        state.plugins.trusted_keys().keys().collect::<Vec<_>>(),
        vec!["backup-key", KEY_ID]
    );

    // Reopening restores the valid keys from settings.json.
    drop(state);
    let mut state = admin_state(&env);
    assert_eq!(state.plugins.trusted_keys().get(KEY_ID), Some(&key_hex));
    assert_eq!(
        state.plugins.trusted_keys().get("backup-key"),
        Some(&other_hex)
    );

    // Removing persists immediately; removing an unknown id is an error and
    // leaves the other key in place.
    state.apply_action(UiAction::RemoveTrustedPluginKey(KEY_ID.to_owned()));
    assert!(state.plugins.last_error.is_none());
    assert_eq!(state.status.kind, StatusKind::Success);
    assert_eq!(state.plugins.trusted_keys().len(), 1);
    assert!(!state.plugins.trusted_keys().contains_key(KEY_ID));
    let raw = fs::read_to_string(&settings_path).expect("settings.json");
    let settings: serde_json::Value = serde_json::from_str(&raw).expect("settings json");
    assert!(settings["plugin_trusted_keys"].get(KEY_ID).is_none());
    assert_eq!(
        settings["plugin_trusted_keys"]["backup-key"],
        other_hex.as_str()
    );

    state.apply_action(UiAction::RemoveTrustedPluginKey("missing-key".to_owned()));
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("removing an unknown key must fail");
    assert!(error.contains("not configured"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    assert_eq!(state.plugins.trusted_keys().len(), 1);

    // Removing the last key leaves settings.json without the map altogether.
    state.apply_action(UiAction::RemoveTrustedPluginKey("backup-key".to_owned()));
    assert!(state.plugins.trusted_keys().is_empty());
    let raw = fs::read_to_string(&settings_path).expect("settings.json");
    assert!(!raw.contains("plugin_trusted_keys"), "{raw}");
    drop(state);
    let state = admin_state(&env);
    assert!(state.plugins.trusted_keys().is_empty());
}

#[test]
fn in_memory_state_refuses_trusted_keys_and_runs() {
    let env = TestDir::new("plugin-keys-in-memory");
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let key_hex = verifying_key_hex(&signing_key);
    let mut state = AppState::new(env.workspace());
    assert!(!state.plugins.is_ready());

    add_key(&mut state, KEY_ID, &key_hex);
    let error = state.plugins.last_error.clone().expect("unavailable error");
    assert!(error.contains("data directory"), "error: {error}");
    assert!(state.plugins.trusted_keys().is_empty());
    assert_eq!(state.status.kind, StatusKind::Error);

    state.apply_action(UiAction::RunPlugin);
    let error = state.plugins.last_error.clone().expect("unavailable error");
    assert!(error.contains("data directory"), "error: {error}");
    assert!(!state.plugins.is_executing());
    assert!(state.plugins.last_run.is_none());
}

#[test]
fn invalid_trusted_keys_in_settings_are_ignored_with_a_warning_and_not_trusted() {
    let env = TestDir::new("plugin-trusted-keys-invalid-settings");
    let good_hex = verifying_key_hex(&SigningKey::from_bytes(&[9u8; 32]));
    let data_dir = env.data_dir();
    fs::create_dir_all(&data_dir).expect("create data dir");
    let settings = serde_json::json!({
        "plugin_trusted_keys": {
            "good-key": good_hex,
            "bad-key": "not-hex",
        }
    });
    fs::write(
        data_dir.join("settings.json"),
        serde_json::to_string_pretty(&settings).expect("serialize settings"),
    )
    .expect("write settings.json");

    let state = AppState::open(&data_dir, Some(env.workspace())).expect("open persistent state");
    assert_eq!(
        state.plugins.trusted_keys().get("good-key"),
        Some(&good_hex)
    );
    assert!(
        !state.plugins.trusted_keys().contains_key("bad-key"),
        "an invalid key entry must never enter the trust store"
    );
    assert_eq!(state.status.kind, StatusKind::Warn);
    assert!(
        state
            .status
            .text
            .contains("invalid trusted plugin signing key"),
        "status: {}",
        state.status.text
    );
    // The file with invalid entries is left untouched on open; the next
    // setting change rewrites it from the validated in-memory map.
    let raw = fs::read_to_string(data_dir.join("settings.json")).expect("settings.json");
    assert!(
        raw.contains("bad-key"),
        "open must not rewrite the file: {raw}"
    );
}

// ---------------------------------------------------------------------------
// Signed install and explicit execution
// ---------------------------------------------------------------------------

#[test]
fn signed_plugin_fails_closed_without_key_and_installs_runs_with_configured_key() {
    let env = TestDir::new("plugin-signed-run");
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let key_hex = verifying_key_hex(&signing_key);
    let source = env.child("source-signed-greeter");
    write_signed_wat_plugin_source(
        &source,
        PLUGIN_ID,
        PLUGIN_NAME,
        "1.0.0",
        &["log"],
        GREETER_WAT,
        KEY_ID,
        &signing_key,
    );

    let mut state = admin_state(&env);
    // Fail closed: a real Ed25519 signature is not enough without the key in
    // the trust store, and allow_unsigned never downgrades a signed manifest.
    state.plugins.allow_unsigned = true;
    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    assert!(state.plugins.installed.is_empty());
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("signed install without a trusted key must fail");
    assert!(error.contains("not a trusted key"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    assert!(!env.data_dir().join("plugins").join(PLUGIN_ID).exists());

    // Configure the matching key; the signed plugin now installs with the
    // secure default (no allow-unsigned opt-in).
    state.plugins.allow_unsigned = false;
    add_key(&mut state, KEY_ID, &key_hex);
    assert!(state.plugins.last_error.is_none());
    state.apply_action(UiAction::InstallPlugin);
    assert!(
        state.plugins.last_error.is_none(),
        "signed install with trusted key failed: {:?}",
        state.plugins.last_error
    );
    assert_eq!(state.plugins.installed.len(), 1);
    let plugin = &state.plugins.installed[0];
    assert_eq!(plugin.manifest.id, PLUGIN_ID);
    assert!(plugin.signed, "manifest signature must be preserved");
    assert!(!plugin.enabled, "new installs start disabled");

    // Neither installing nor enabling executes the plugin.
    assert!(!state.plugins.is_executing());
    assert!(state.plugins.last_run.is_none());
    assert!(
        state.plugins.run_plugin_id.is_empty(),
        "a disabled plugin must not be selected for Run"
    );
    enable(&mut state, PLUGIN_ID);
    assert!(!state.plugins.is_executing());
    assert!(
        state.plugins.last_run.is_none(),
        "enabling must not execute"
    );
    assert_eq!(
        state.plugins.run_plugin_id, PLUGIN_ID,
        "the enabled plugin becomes the explicit-Run selection"
    );

    // Explicit Run: real worker + real host execute the greeter.
    state.plugins.run_input = "{}".to_owned();
    let record = run_plugin(&mut state, PLUGIN_ID);
    assert_eq!(record.plugin_id, PLUGIN_ID);
    assert_eq!(record.input, serde_json::json!({}));
    let result = match &record.result {
        Ok(result) => result,
        Err(error) => panic!("signed plugin run failed: {error:?}"),
    };
    assert_eq!(result.output, serde_json::json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);
    assert_eq!(result.logs[0].message, "hello from greeter");
    assert!(
        result.fuel_consumed > 0,
        "host fuel accounting must be real"
    );
    assert!(record.elapsed > Duration::ZERO);
    assert!(state.plugins.last_error.is_none());
    assert!(state
        .plugins
        .last_message
        .as_deref()
        .unwrap_or("")
        .contains("finished"));

    // Reopen: trusted key, installed plugin and enabled state all persist.
    drop(state);
    let mut state = admin_state(&env);
    assert_eq!(state.plugins.trusted_keys().get(KEY_ID), Some(&key_hex));
    assert_eq!(state.plugins.installed.len(), 1);
    assert!(state.plugins.installed[0].enabled);
    assert_eq!(
        state.plugins.run_plugin_id, PLUGIN_ID,
        "an enabled plugin is selected again after reopen"
    );
    state.plugins.run_input = "{\"name\":\"Realwor\"}".to_owned();
    let record = run_plugin(&mut state, PLUGIN_ID);
    assert!(
        record.result.is_ok(),
        "reopened plugin run failed: {:?}",
        record.result
    );

    // The host re-verifies signatures when loading. Removing the trusted key
    // makes the next Run of the still-installed, still-enabled plugin fail.
    state.apply_action(UiAction::RemoveTrustedPluginKey(KEY_ID.to_owned()));
    assert!(state.plugins.last_error.is_none());
    let record = run_plugin(&mut state, PLUGIN_ID);
    let error = match &record.result {
        Err(error) => error,
        Ok(result) => panic!("run without the trusted key must fail: {result:?}"),
    };
    assert_eq!(error.kind, PluginRunErrorKind::Signature, "{error:?}");
    assert!(
        error.message.contains("not a trusted key"),
        "{}",
        error.message
    );
    assert!(state.plugins.is_executing() == false);
    assert!(state.plugins.last_message.is_none());

    // A fresh signed install also fails closed again without the key.
    state.apply_action(UiAction::RemovePlugin(PLUGIN_ID.to_owned()));
    assert!(state.plugins.last_error.is_none());
    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    assert!(state.plugins.installed.is_empty());
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("install without the trusted key must fail");
    assert!(error.contains("not a trusted key"), "error: {error}");
}

#[test]
fn run_requires_an_enabled_plugin_and_valid_json_input() {
    let env = TestDir::new("plugin-run-validation");
    let source = env.child("source-greeter");
    write_wat_plugin_source(
        &source,
        PLUGIN_ID,
        PLUGIN_NAME,
        "1.0.0",
        &["log"],
        GREETER_WAT,
    );

    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true;
    install(&mut state, &source);
    assert_eq!(state.plugins.installed.len(), 1);
    assert!(!state.plugins.installed[0].enabled);
    assert!(
        state.plugins.run_plugin_id.is_empty(),
        "no plugin is selected while only a disabled plugin is installed"
    );

    // No selection / no enabled plugin: Run is refused before any worker.
    state.plugins.run_plugin_id.clear();
    state.apply_action(UiAction::RunPlugin);
    let error = state.plugins.last_error.clone().expect("missing selection");
    assert!(error.contains("Select an enabled plugin"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    assert!(!state.plugins.is_executing());
    assert!(state.plugins.last_run.is_none());

    // Disabled plugin selected explicitly: refused, still no execution.
    state.plugins.run_plugin_id = PLUGIN_ID.to_owned();
    state.apply_action(UiAction::RunPlugin);
    let error = state.plugins.last_error.clone().expect("disabled plugin");
    assert!(error.contains("disabled"), "error: {error}");
    assert!(!state.plugins.is_executing());
    assert!(state.plugins.last_run.is_none());

    // Enabled plugin with malformed JSON: refused before spawning.
    enable(&mut state, PLUGIN_ID);
    assert_eq!(state.plugins.run_plugin_id, PLUGIN_ID);
    state.plugins.run_input = "{ not json".to_owned();
    state.apply_action(UiAction::RunPlugin);
    let error = state.plugins.last_error.clone().expect("invalid JSON");
    assert!(error.contains("Invalid JSON input"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    assert!(!state.plugins.is_executing());
    assert!(state.plugins.last_run.is_none());

    // Blank input means `{}` and is accepted.
    state.plugins.run_input = "   ".to_owned();
    let record = run_plugin(&mut state, PLUGIN_ID);
    assert_eq!(record.input, serde_json::json!({}));
    assert!(record.result.is_ok(), "{:?}", record.result);

    // Disabling removes the plugin from the Run selection.
    state.apply_action(UiAction::SetPluginEnabled {
        plugin_id: PLUGIN_ID.to_owned(),
        enabled: false,
    });
    assert!(state.plugins.run_plugin_id.is_empty());
}

#[test]
fn run_reports_fuel_timeout_capability_and_trap_errors_clearly() {
    let env = TestDir::new("plugin-run-errors");
    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true;

    let cases: [(&str, &str, &str, &str); 4] = [
        ("spin-fuel", "com.example.spin-fuel", SPIN_WAT, "Spin Fuel"),
        (
            "spin-timeout",
            "com.example.spin-timeout",
            SPIN_WAT,
            "Spin Timeout",
        ),
        ("trap", "com.example.trap", TRAP_WAT, "Trap"),
        (
            "undeclared",
            "com.example.undeclared",
            GREETER_WAT,
            "Undeclared Log",
        ),
    ];
    for (dir_name, id, wat, name) in cases {
        let source = env.child(&format!("source-{dir_name}"));
        // All four declare no capabilities. The greeter-style module imports
        // `realwor.log`, so executing it without a declared/granted capability
        // must be denied by the real host.
        write_wat_plugin_source(&source, id, name, "1.0.0", &[], wat);
        install(&mut state, &source);
        enable(&mut state, id);
    }

    // Fuel exhaustion: a tiny fuel budget stops the infinite loop.
    state.plugins.run_limits = Limits::default();
    state.plugins.run_limits.fuel = 50_000;
    let record = run_plugin(&mut state, "com.example.spin-fuel");
    let error = record.result.as_ref().expect_err("spin must exhaust fuel");
    assert_eq!(error.kind, PluginRunErrorKind::Fuel, "{error:?}");
    assert!(error.message.contains("fuel"), "message: {}", error.message);
    assert_eq!(error.kind.label(), "Fuel exhausted");
    assert!(state.plugins.last_message.is_none());

    // Timeout: effectively unlimited fuel so only the epoch deadline can stop
    // the same infinite loop.
    state.plugins.run_limits = Limits::default();
    state.plugins.run_limits.fuel = u64::MAX / 2;
    state.plugins.run_limits.timeout = Some(Duration::from_millis(60));
    state.plugins.run_limits.epoch_tick = Duration::from_millis(5);
    let started = Instant::now();
    let record = run_plugin(&mut state, "com.example.spin-timeout");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "timeout run took too long: {:?}",
        started.elapsed()
    );
    let error = record.result.as_ref().expect_err("spin must time out");
    assert_eq!(error.kind, PluginRunErrorKind::Timeout, "{error:?}");
    assert!(
        error.message.contains("timeout"),
        "message: {}",
        error.message
    );
    assert_eq!(error.kind.label(), "Timed out");

    // Trap: the guest's `unreachable` is reported as a trap.
    state.plugins.run_limits = Limits::default();
    let record = run_plugin(&mut state, "com.example.trap");
    let error = record.result.as_ref().expect_err("trap must fail");
    assert_eq!(error.kind, PluginRunErrorKind::Trap, "{error:?}");
    assert!(error.message.contains("trap"), "message: {}", error.message);
    assert_eq!(error.kind.label(), "Plugin trapped");

    // Capability denied: the guest called `realwor.log` without declaring it,
    // so the host granted it no effective capability.
    let record = run_plugin(&mut state, "com.example.undeclared");
    let error = record
        .result
        .as_ref()
        .expect_err("undeclared log call must be denied");
    assert_eq!(error.kind, PluginRunErrorKind::Capability, "{error:?}");
    assert!(
        error.message.contains("denied capability") && error.message.contains("log"),
        "message: {}",
        error.message
    );
    assert_eq!(error.kind.label(), "Capability denied");

    // A successful run afterwards still works and has output/logs.
    let source = env.child("source-greeter-ok");
    write_wat_plugin_source(
        &source,
        "com.example.greeter-ok",
        "Greeter Ok",
        "1.0.0",
        &["log"],
        GREETER_WAT,
    );
    install(&mut state, &source);
    enable(&mut state, "com.example.greeter-ok");
    state.plugins.run_input = "{}".to_owned();
    let record = run_plugin(&mut state, "com.example.greeter-ok");
    let result = match &record.result {
        Ok(result) => result,
        Err(error) => panic!("expected success, got {error:?}"),
    };
    assert_eq!(result.output, serde_json::json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);
}
