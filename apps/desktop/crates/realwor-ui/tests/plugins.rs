//! Headless plugin-management integration tests for the desktop UI.
//!
//! Each test opens the real `AppState` against a temporary data directory;
//! `AppState::open` opens `PluginRegistry` under `<data-dir>/plugins`. Install
//! sources are fixture directories with a valid manifest and a dummy `.wasm`
//! entry (install never compiles the module), so nothing here pretends that a
//! plugin executes.

mod support;

use std::fs;

use realwor_plugins::PluginRegistry;
use realwor_ui::state::{AppState, StatusKind, UiAction};
use support::{write_plugin_source, TestDir, DUMMY_WASM};

const PLUGIN_ID: &str = "com.example.greeter";

fn admin_state(env: &TestDir) -> AppState {
    AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state")
}

#[test]
fn unsigned_install_is_refused_by_default_and_starts_disabled_once_allowed() {
    let env = TestDir::new("plugins-unsigned");
    let source = env.child("source-greeter");
    write_plugin_source(
        &source,
        PLUGIN_ID,
        "Greeter Test",
        "1.2.0",
        &["log", "workspace.read"],
    );

    let mut state = admin_state(&env);
    assert!(state.plugins.is_ready());
    assert_eq!(
        state.plugins.root(),
        Some(state.data_dir().unwrap().join("plugins").as_path())
    );
    assert!(state.plugins.installed.is_empty());

    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);

    // Secure default: no allow-unsigned checkbox -> registry refuses the source.
    assert!(state.plugins.installed.is_empty());
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("unsigned install must report an error");
    assert!(error.contains("unsigned"), "error: {error}");
    assert!(state.plugins.last_message.is_none());
    assert_eq!(state.status.kind, StatusKind::Error);
    assert!(!env.data_dir().join("plugins").join(PLUGIN_ID).exists());

    // Explicit developer opt-in installs, but new plugins start disabled.
    state.plugins.allow_unsigned = true;
    state.apply_action(UiAction::InstallPlugin);

    assert_eq!(state.plugins.installed.len(), 1);
    let plugin = &state.plugins.installed[0];
    assert_eq!(plugin.manifest.id, PLUGIN_ID);
    assert_eq!(plugin.manifest.name, "Greeter Test");
    assert_eq!(plugin.manifest.version, "1.2.0");
    assert_eq!(
        plugin
            .manifest
            .capabilities
            .iter()
            .map(|capability| capability.to_string())
            .collect::<Vec<_>>(),
        vec!["log", "workspace.read"]
    );
    assert!(!plugin.enabled, "new installs start disabled");
    assert!(!plugin.signed, "fixture manifest is unsigned");
    assert!(state.plugins.last_error.is_none());
    assert!(state
        .plugins
        .last_message
        .as_deref()
        .unwrap_or("")
        .contains("disabled"));
    assert_eq!(state.status.kind, StatusKind::Success);

    // The registry (not just the UI cache) holds the installed plugin.
    let installed_dir = env.data_dir().join("plugins").join(PLUGIN_ID);
    assert!(installed_dir.join("plugin.json").is_file());
    assert_eq!(
        fs::read(installed_dir.join("plugin.wasm")).expect("installed entry"),
        DUMMY_WASM
    );
    let registry = PluginRegistry::open(env.data_dir().join("plugins")).expect("reopen registry");
    let listed = registry.list().expect("list registry");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id(), PLUGIN_ID);
    assert!(!listed[0].enabled, "registry.json persists disabled");
}

#[test]
fn enable_disable_and_remove_persist_across_reopen() {
    let env = TestDir::new("plugins-roundtrip");
    let source = env.child("source");
    write_plugin_source(&source, PLUGIN_ID, "Greeter Test", "1.0.0", &["log"]);

    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true;
    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    assert_eq!(state.plugins.installed.len(), 1);

    state.apply_action(UiAction::SetPluginEnabled {
        plugin_id: PLUGIN_ID.to_owned(),
        enabled: true,
    });
    assert!(state.plugins.installed[0].enabled);
    assert_eq!(state.status.kind, StatusKind::Success);
    assert!(state
        .plugins
        .last_message
        .as_deref()
        .unwrap_or("")
        .contains("enabled"));
    drop(state);

    // Reopen: the enabled flag comes back from registry.json.
    let mut state = admin_state(&env);
    assert_eq!(state.plugins.installed.len(), 1);
    assert!(
        state.plugins.installed[0].enabled,
        "enabled state must persist in registry.json"
    );
    let registry = PluginRegistry::open(env.data_dir().join("plugins")).expect("reopen registry");
    assert!(registry.list().unwrap()[0].enabled);

    // Disable persists as well.
    state.apply_action(UiAction::SetPluginEnabled {
        plugin_id: PLUGIN_ID.to_owned(),
        enabled: false,
    });
    assert!(!state.plugins.installed[0].enabled);
    drop(state);
    let state = admin_state(&env);
    assert!(!state.plugins.installed[0].enabled);
    drop(state);

    // Remove: gone from the listing, filesystem and metadata.
    let mut state = admin_state(&env);
    state.apply_action(UiAction::RemovePlugin(PLUGIN_ID.to_owned()));
    assert!(state.plugins.installed.is_empty());
    assert!(state.plugins.last_error.is_none());
    assert_eq!(state.status.kind, StatusKind::Success);
    assert!(!env.data_dir().join("plugins").join(PLUGIN_ID).exists());
    drop(state);

    let state = admin_state(&env);
    assert!(state.plugins.installed.is_empty());
    let registry = PluginRegistry::open(env.data_dir().join("plugins")).expect("reopen registry");
    assert!(registry.list().unwrap().is_empty());
}

#[test]
fn replacing_requires_the_checkbox_keeps_enabled_state_and_refuses_capability_escalation() {
    let env = TestDir::new("plugins-replace");
    let source_v1 = env.child("source-v1");
    write_plugin_source(&source_v1, PLUGIN_ID, "Greeter Test", "1.0.0", &["log"]);
    let source_v2 = env.child("source-v2");
    write_plugin_source(&source_v2, PLUGIN_ID, "Greeter Test", "1.1.0", &["log"]);
    let source_escalated = env.child("source-escalated");
    write_plugin_source(
        &source_escalated,
        PLUGIN_ID,
        "Greeter Test",
        "1.2.0",
        &["log", "workspace.read"],
    );

    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true;
    state.plugins.source_input = source_v1.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    state.apply_action(UiAction::SetPluginEnabled {
        plugin_id: PLUGIN_ID.to_owned(),
        enabled: true,
    });
    assert!(state.plugins.installed[0].enabled);

    // Replace is off by default: same id is refused and the old version stays.
    state.plugins.source_input = source_v2.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("duplicate install must fail");
    assert!(error.contains("already installed"), "error: {error}");
    assert_eq!(state.plugins.installed.len(), 1);
    assert_eq!(state.plugins.installed[0].manifest.version, "1.0.0");
    assert!(state.plugins.installed[0].enabled);

    // With Replace ticked the upgrade succeeds and preserves the enabled state.
    state.plugins.replace_existing = true;
    state.apply_action(UiAction::InstallPlugin);
    assert!(state.plugins.last_error.is_none());
    assert_eq!(state.plugins.installed[0].manifest.version, "1.1.0");
    assert!(
        state.plugins.installed[0].enabled,
        "a replacement preserves the user's enabled choice"
    );

    // A replacement that adds a capability is refused without an escalation opt-in.
    state.plugins.source_input = source_escalated.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("capability escalation must fail");
    assert!(error.contains("add capabilities"), "error: {error}");
    assert_eq!(state.plugins.installed[0].manifest.version, "1.1.0");
    assert!(state.plugins.installed[0].enabled);
}

#[test]
fn signed_manifests_fail_closed_without_trusted_keys() {
    let env = TestDir::new("plugins-signed");
    let source = env.child("source-signed");
    fs::create_dir_all(&source).unwrap();
    // Structurally valid signature object naming a key this build does not trust.
    let manifest = serde_json::json!({
        "id": PLUGIN_ID,
        "name": "Signed Greeter",
        "version": "1.0.0",
        "description": "signed fixture",
        "entry": "plugin.wasm",
        "capabilities": ["log"],
        "signature": {
            "algorithm": "ed25519",
            "key_id": "release-key",
            "signature": "00".repeat(64),
        }
    });
    fs::write(
        source.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(source.join("plugin.wasm"), DUMMY_WASM).unwrap();

    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true; // signed manifests are still verified
    state.plugins.source_input = source.display().to_string();
    state.apply_action(UiAction::InstallPlugin);

    assert!(state.plugins.installed.is_empty());
    let error = state
        .plugins
        .last_error
        .clone()
        .expect("untrusted signature must fail");
    assert!(
        error.contains("not a trusted key"),
        "unexpected error: {error}"
    );
    assert_eq!(state.status.kind, StatusKind::Error);
}

#[test]
fn invalid_install_sources_report_clear_errors_and_install_nothing() {
    let env = TestDir::new("plugins-invalid");
    let mut state = admin_state(&env);
    state.plugins.allow_unsigned = true;

    // Empty directory: no plugin.json.
    let no_manifest = env.child("no-manifest");
    state.plugins.source_input = no_manifest.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    let error = state.plugins.last_error.clone().expect("missing manifest");
    assert!(error.contains("plugin.json"), "error: {error}");
    assert!(state.plugins.installed.is_empty());

    // Valid manifest, missing entry module.
    let no_entry = env.child("no-entry");
    write_plugin_source(&no_entry, PLUGIN_ID, "Greeter Test", "1.0.0", &["log"]);
    fs::remove_file(no_entry.join("plugin.wasm")).unwrap();
    state.plugins.source_input = no_entry.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    let error = state.plugins.last_error.clone().expect("missing entry");
    assert!(
        error.to_ascii_lowercase().contains("not found")
            || error.to_ascii_lowercase().contains("entry"),
        "error: {error}"
    );
    assert!(state.plugins.installed.is_empty());

    // Nothing was partially installed or staged in the registry.
    let leftovers: Vec<String> = fs::read_dir(env.data_dir().join("plugins"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        leftovers.is_empty(),
        "failed installs must not leave registry entries: {leftovers:?}"
    );

    // Blank input is rejected before touching the registry.
    state.plugins.source_input = "  ".to_owned();
    state.apply_action(UiAction::InstallPlugin);
    assert!(state
        .plugins
        .last_error
        .as_deref()
        .unwrap_or("")
        .contains("Enter"));
}

#[test]
fn in_memory_state_reports_plugin_management_unavailable() {
    let env = TestDir::new("plugins-in-memory");
    let mut state = AppState::new(env.workspace());
    assert!(state.data_dir().is_none());
    assert!(!state.plugins.is_ready());
    assert!(state.plugins.root().is_none());

    state.plugins.source_input = env.path.display().to_string();
    state.apply_action(UiAction::InstallPlugin);
    let error = state.plugins.last_error.clone().expect("unavailable error");
    assert!(error.contains("data directory"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    assert!(state.plugins.installed.is_empty());
}
