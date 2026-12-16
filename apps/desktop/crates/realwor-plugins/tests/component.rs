//! Component-model (WIT) plugin tests.
//!
//! Every fixture in `tests/wat/component_*.wat` is a real WebAssembly component
//! binary (header `\0asm` + version `0x0d 0x00 0x01 0x00`) assembled by the
//! `wat` crate from the component text format. The fixtures implement `world
//! plugin` from `wit/realwor-plugin.wit` by hand: their inner core modules
//! implement the canonical ABI (`cabi_realloc`, flattened string parameters and
//! the `result<string, string>` return area). No mocks of Wasmtime and no
//! prebuilt opaque binaries are used.
//!
//! Core-Wasm tests live in `tests/execution.rs` and still exercise the original
//! `realwor_run` ABI; this file checks the component path and its coexistence
//! with the core path.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{
    host_config, manifest_value, signed_manifest, test_signing_key, trusted_host_config,
    write_plugin_at, write_raw_plugin, GREETER_WAT,
};
use realwor_plugins::{
    Capability, HostConfig, InstallOptions, LogEntry, LogLevel, PluginError, PluginHost,
    PluginRegistry, DEFAULT_FUEL,
};
use serde_json::{json, Value};

const COMPONENT_ECHO_WAT: &str = include_str!("wat/component_echo.wat");
const COMPONENT_GREETER_WAT: &str = include_str!("wat/component_greeter.wat");
const COMPONENT_READER_WAT: &str = include_str!("wat/component_reader.wat");
const COMPONENT_ESCAPE_READER_WAT: &str = include_str!("wat/component_escape_reader.wat");
const COMPONENT_TRAP_WAT: &str = include_str!("wat/component_trap.wat");
const COMPONENT_SPIN_WAT: &str = include_str!("wat/component_spin.wat");
const COMPONENT_ERROR_RESULT_WAT: &str = include_str!("wat/component_error_result.wat");
const COMPONENT_BAD_OUTPUT_WAT: &str = include_str!("wat/component_bad_output.wat");
const COMPONENT_BAD_EXPORT_WAT: &str = include_str!("wat/component_bad_export.wat");
const COMPONENT_UNKNOWN_IMPORT_WAT: &str = include_str!("wat/component_unknown_import.wat");
const COMPONENT_GROW_WAT: &str = include_str!("wat/component_grow.wat");

const ECHO_ID: &str = "com.example.comp-echo";
const GREETER_ID: &str = "com.example.comp-greeter";
const READER_ID: &str = "com.example.comp-reader";

fn write_component(root: &Path, name: &str, id: &str, caps: &[&str], wat: &str) -> PathBuf {
    write_plugin_at(root, name, &manifest_value(id, caps), wat)
}

fn workspace_with(temp: &Path, files: &[(&str, &str)]) -> PathBuf {
    let workspace = temp.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    for (name, contents) in files {
        fs::write(workspace.join(name), contents).unwrap();
    }
    workspace
}

#[test]
fn component_echo_roundtrip_uses_component_path() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(temp.path(), "echo", ECHO_ID, &[], COMPONENT_ECHO_WAT);
    let mut host = PluginHost::new(host_config(&[])).unwrap();

    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.id(), ECHO_ID);
    assert_eq!(info.effective_capabilities, vec![]);
    assert!(host.is_loaded(ECHO_ID));

    // Unicode, nested arrays/objects and all JSON scalar kinds must survive the
    // JSON -> WIT string -> JSON roundtrip of the canonical ABI.
    let input = json!({
        "name": "Réalwör",
        "emoji": "🦀",
        "alpha": 1,
        "beta": [true, "x", null, 2.5],
        "nested": {"k": null},
    });
    let result = host.execute(ECHO_ID, &input).unwrap();
    assert_eq!(result.plugin_id, ECHO_ID);
    assert_eq!(result.output, input);
    assert!(result.logs.is_empty());
    assert!(result.fuel_consumed > 0, "entrypoint must consume fuel");
    assert!(result.fuel_consumed <= DEFAULT_FUEL);
    assert!(result.elapsed < Duration::from_secs(2));
}

#[test]
fn component_log_import_is_forwarded_and_returns_static_output() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "greeter",
        GREETER_ID,
        &["log"],
        COMPONENT_GREETER_WAT,
    );
    let mut host = PluginHost::new(host_config(&[Capability::Log])).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.effective_capabilities, vec![Capability::Log]);

    let result = host
        .execute(GREETER_ID, &json!({"name": "Realwor"}))
        .unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(
        result.logs,
        vec![LogEntry {
            level: LogLevel::Info,
            message: "hello from component".to_owned(),
        }]
    );
    assert!(!result.logs_truncated);
    assert!(result.fuel_consumed > 0);
}

#[test]
fn component_log_capability_is_denied_when_not_in_effective_grant() {
    let temp = tempfile::tempdir().unwrap();

    // Declared by the manifest, not granted by the host.
    let declared = write_component(
        temp.path(),
        "declared",
        GREETER_ID,
        &["log"],
        COMPONENT_GREETER_WAT,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    let info = host.load_plugin(&declared).unwrap();
    assert!(info.effective_capabilities.is_empty());
    let err = host.execute(GREETER_ID, &json!({})).unwrap_err();
    assert!(
        matches!(
            &err,
            PluginError::CapabilityDenied { plugin, capability }
                if plugin == GREETER_ID && *capability == Capability::Log
        ),
        "expected CapabilityDenied(log), got {err:?}"
    );
    assert!(err.is_policy_error());

    // Granted by the host, not declared by the manifest.
    let undeclared = write_component(
        temp.path(),
        "undeclared",
        GREETER_ID,
        &[],
        COMPONENT_GREETER_WAT,
    );
    let mut host = PluginHost::new(host_config(&[Capability::Log])).unwrap();
    let info = host.load_plugin(&undeclared).unwrap();
    assert!(info.effective_capabilities.is_empty());
    let err = host.execute(GREETER_ID, &json!({})).unwrap_err();
    assert!(
        matches!(
            &err,
            PluginError::CapabilityDenied { plugin, capability }
                if plugin == GREETER_ID && *capability == Capability::Log
        ),
        "expected CapabilityDenied(log), got {err:?}"
    );
    assert!(err.is_policy_error());
}

#[test]
fn component_workspace_read_returns_file_content_via_wit_result() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = workspace_with(
        temp.path(),
        &[("note.txt", "{\"note\":\"from workspace\"}")],
    );
    let dir = write_component(
        temp.path(),
        "reader",
        READER_ID,
        &["workspace.read"],
        COMPONENT_READER_WAT,
    );
    let mut config = host_config(&[Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace);
    let mut host = PluginHost::new(config).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.effective_capabilities, vec![Capability::WorkspaceRead]);

    let result = host.execute(READER_ID, &json!({})).unwrap();
    assert_eq!(result.output, json!({"note": "from workspace"}));
    assert!(result.logs.is_empty());
}

#[test]
fn component_workspace_read_rejects_traversal_without_leaking_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let secret = "TOP SECRET OUTSIDE WORKSPACE";
    // The file exists one directory above the configured workspace root.
    fs::write(temp.path().join("escape.txt"), secret).unwrap();
    let workspace = workspace_with(temp.path(), &[]);
    let dir = write_component(
        temp.path(),
        "escape-reader",
        "com.example.comp-escape",
        &["workspace.read"],
        COMPONENT_ESCAPE_READER_WAT,
    );
    let mut config = host_config(&[Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace);
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();

    let err = host
        .execute("com.example.comp-escape", &json!({}))
        .unwrap_err();
    match &err {
        PluginError::GuestError(message) => {
            assert!(
                message.contains("invalid or escaping path"),
                "unexpected error message: {message}"
            );
            assert!(!message.contains(secret), "error leaked file contents");
        }
        other => panic!("expected GuestError, got {other:?}"),
    }
}

#[test]
fn component_workspace_read_missing_file_and_size_limit_are_wit_errors() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = workspace_with(temp.path(), &[("note.txt", "0123456789")]);
    let dir = write_component(
        temp.path(),
        "reader",
        READER_ID,
        &["workspace.read"],
        COMPONENT_READER_WAT,
    );

    // File larger than the configured read limit: WIT `err` from host.read-file.
    let mut config = host_config(&[Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace.clone());
    config.limits.max_workspace_read_bytes = 4;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host.execute(READER_ID, &json!({})).unwrap_err();
    match &err {
        PluginError::GuestError(message) => {
            assert!(
                message.contains("exceeds the read limit of 4 bytes"),
                "unexpected error message: {message}"
            );
        }
        other => panic!("expected GuestError, got {other:?}"),
    }

    // Missing file.
    let empty_workspace = workspace_with(&temp.path().join("second"), &[]);
    let mut config = host_config(&[Capability::WorkspaceRead]);
    config.workspace_root = Some(empty_workspace);
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host.execute(READER_ID, &json!({})).unwrap_err();
    match &err {
        PluginError::GuestError(message) => {
            assert!(
                message.contains("missing or not readable"),
                "unexpected error message: {message}"
            );
        }
        other => panic!("expected GuestError, got {other:?}"),
    }
}

#[test]
fn component_workspace_read_capability_is_denied() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = workspace_with(
        temp.path(),
        &[("note.txt", "{\"note\":\"from workspace\"}")],
    );
    let dir = write_component(
        temp.path(),
        "reader",
        READER_ID,
        &["workspace.read"],
        COMPONENT_READER_WAT,
    );
    // Workspace exists, but the host grants no capabilities.
    let mut config = host_config(&[]);
    config.workspace_root = Some(workspace);
    let mut host = PluginHost::new(config).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert!(info.effective_capabilities.is_empty());

    let err = host.execute(READER_ID, &json!({})).unwrap_err();
    assert!(
        matches!(
            &err,
            PluginError::CapabilityDenied { plugin, capability }
                if plugin == READER_ID && *capability == Capability::WorkspaceRead
        ),
        "expected CapabilityDenied(workspace.read), got {err:?}"
    );
    assert!(err.is_policy_error());
}

#[test]
fn component_error_result_maps_to_guest_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "error-result",
        "com.example.comp-error",
        &[],
        COMPONENT_ERROR_RESULT_WAT,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.comp-error", &json!({}))
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::GuestError(message) if message == "boom"),
        "expected GuestError(\"boom\"), got {err:?}"
    );
    assert!(!err.is_policy_error(), "a guest error is a runtime failure");
}

#[test]
fn component_invalid_json_output_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "bad-output",
        "com.example.comp-badjson",
        &[],
        COMPONENT_BAD_OUTPUT_WAT,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.comp-badjson", &json!({}))
        .unwrap_err();
    match &err {
        PluginError::InvalidOutput(message) => {
            assert!(
                message.contains("output is not valid JSON"),
                "unexpected message: {message}"
            );
        }
        other => panic!("expected InvalidOutput, got {other:?}"),
    }
}

#[test]
fn component_trap_is_reported_as_structured_trap() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "trap",
        "com.example.comp-trap",
        &[],
        COMPONENT_TRAP_WAT,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.comp-trap", &json!({}))
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Trap(message) if !message.is_empty()),
        "expected Trap, got {err:?}"
    );
}

#[test]
fn component_fuel_exhaustion_is_reported_as_out_of_fuel() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "spin",
        "com.example.comp-spin",
        &[],
        COMPONENT_SPIN_WAT,
    );
    let mut config = host_config(&[]);
    config.limits.fuel = 50_000;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();

    let err = host
        .execute("com.example.comp-spin", &json!({}))
        .unwrap_err();
    assert!(
        matches!(err, PluginError::OutOfFuel { fuel: 50_000 }),
        "expected OutOfFuel, got {err:?}"
    );
}

#[test]
fn component_epoch_timeout_interrupts_an_infinite_loop() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(
        temp.path(),
        "spin",
        "com.example.comp-spin",
        &[],
        COMPONENT_SPIN_WAT,
    );
    let timeout = Duration::from_millis(60);
    let mut config = host_config(&[]);
    // Make fuel effectively unlimited so only the epoch deadline can stop it.
    config.limits.fuel = u64::MAX / 2;
    config.limits.timeout = Some(timeout);
    config.limits.epoch_tick = Duration::from_millis(5);
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();

    let started = Instant::now();
    let err = host
        .execute("com.example.comp-spin", &json!({}))
        .unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        matches!(err, PluginError::Timeout { timeout: t } if t == timeout),
        "expected Timeout, got {err:?}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "timeout took too long: {elapsed:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(20),
        "timeout fired suspiciously early: {elapsed:?}"
    );
}

#[test]
fn component_memory_cap_applies_to_inner_core_modules() {
    let temp = tempfile::tempdir().unwrap();

    // Default 64 MiB cap: growing by 100 pages succeeds, so the fixture traps
    // on `unreachable`.
    let dir = write_component(
        temp.path(),
        "grow",
        "com.example.comp-grow",
        &[],
        COMPONENT_GROW_WAT,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.comp-grow", &json!({}))
        .unwrap_err();
    assert!(
        matches!(err, PluginError::Trap(_)),
        "default memory cap should allow the growth and hit the trap, got {err:?}"
    );

    // Small cap: growth fails and the fixture returns {"ok":true}.
    let mut config = host_config(&[]);
    config.limits.max_memory_bytes = 2 * 1024 * 1024;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.comp-grow", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
}

#[test]
fn component_load_rejects_bad_imports_exports_and_oversized_entries() {
    let temp = tempfile::tempdir().unwrap();

    // Component header only: a valid but empty component, no `run` export.
    let header = [0x00u8, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
    let dir = write_raw_plugin(
        &temp.path().join("header-only"),
        &manifest_value("com.example.comp-empty", &[]),
        &header,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    match host.load_plugin(&dir) {
        Err(PluginError::InvalidAbi(message)) => {
            assert!(message.contains("does not export `run`"), "{message}");
        }
        other => panic!("expected InvalidAbi, got {other:?}"),
    }

    // `run` exported with the wrong WIT signature.
    let dir = write_component(
        temp.path(),
        "bad-export",
        "com.example.comp-badexport",
        &[],
        COMPONENT_BAD_EXPORT_WAT,
    );
    match host.load_plugin(&dir) {
        Err(PluginError::InvalidAbi(message)) => {
            assert!(
                message.contains("(input: string) -> result<string, string>"),
                "{message}"
            );
        }
        other => panic!("expected InvalidAbi, got {other:?}"),
    }

    // An import outside the world (WASI) is never linked.
    let dir = write_component(
        temp.path(),
        "unknown-import",
        "com.example.comp-unknown",
        &[],
        COMPONENT_UNKNOWN_IMPORT_WAT,
    );
    match host.load_plugin(&dir) {
        Err(PluginError::UnsupportedImport { module, name }) => {
            assert_eq!(module, "component");
            assert_eq!(name, "wasi:cli/environment@0.2.0");
        }
        other => panic!("expected UnsupportedImport, got {other:?}"),
    }

    // Same module size limit as core modules.
    let dir = write_component(temp.path(), "echo", ECHO_ID, &[], COMPONENT_ECHO_WAT);
    let mut config = host_config(&[]);
    config.limits.max_module_bytes = 8;
    let mut tiny = PluginHost::new(config).unwrap();
    assert!(matches!(
        tiny.load_plugin(&dir),
        Err(PluginError::ModuleTooLarge { max: 8, size }) if size > 8
    ));
}

#[test]
fn component_lifecycle_matches_core_plugins() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_component(temp.path(), "echo", ECHO_ID, &[], COMPONENT_ECHO_WAT);
    let mut host = PluginHost::new(host_config(&[])).unwrap();

    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(host.list_plugins().len(), 1);
    assert_eq!(host.plugin(ECHO_ID).unwrap().id(), info.id());
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::PluginAlreadyLoaded(id)) if id == ECHO_ID
    ));

    assert_eq!(
        host.execute(ECHO_ID, &json!({"before": true}))
            .unwrap()
            .output,
        json!({"before": true})
    );
    let unloaded = host.unload_plugin(ECHO_ID).unwrap();
    assert_eq!(unloaded.id(), ECHO_ID);
    assert!(!host.is_loaded(ECHO_ID));
    assert!(matches!(
        host.execute(ECHO_ID, &json!({})),
        Err(PluginError::PluginNotFound(id)) if id == ECHO_ID
    ));

    // Reload works and a fresh per-call instance still behaves identically.
    host.load_plugin(&dir).unwrap();
    assert_eq!(
        host.execute(ECHO_ID, &json!({"after": true}))
            .unwrap()
            .output,
        json!({"after": true})
    );
}

#[test]
fn core_and_component_plugins_coexist_in_one_host() {
    let temp = tempfile::tempdir().unwrap();
    let core_dir = write_plugin_at(
        temp.path(),
        "greeter",
        &manifest_value("com.example.greeter", &["log"]),
        GREETER_WAT,
    );
    let component_dir = write_component(temp.path(), "echo", ECHO_ID, &[], COMPONENT_ECHO_WAT);
    let mut host = PluginHost::new(host_config(&[Capability::Log])).unwrap();
    host.load_plugin(&core_dir).unwrap();
    host.load_plugin(&component_dir).unwrap();
    assert_eq!(host.list_plugins().len(), 2);

    // Core Wasm still goes through the `realwor_run` ABI.
    let core = host
        .execute("com.example.greeter", &json!({"name": "Realwor"}))
        .unwrap();
    assert_eq!(core.output, json!({"ok": true}));
    assert_eq!(
        core.logs,
        vec![LogEntry {
            level: LogLevel::Info,
            message: "hello from greeter".to_owned(),
        }]
    );

    // The component in the same host goes through the WIT path.
    let input: Value = json!({"via": "component"});
    let component = host.execute(ECHO_ID, &input).unwrap();
    assert_eq!(component.output, input);
    assert!(component.logs.is_empty());

    // Unloading one kind does not affect the other.
    host.unload_plugin(ECHO_ID).unwrap();
    assert!(host.is_loaded("com.example.greeter"));
    let core_again = host
        .execute("com.example.greeter", &json!({"name": "again"}))
        .unwrap();
    assert_eq!(core_again.output, json!({"ok": true}));
}

#[test]
fn component_plugins_install_and_run_through_the_registry() {
    let temp = tempfile::tempdir().unwrap();
    let source = write_component(
        &temp.path().join("source"),
        "echo",
        ECHO_ID,
        &[],
        COMPONENT_ECHO_WAT,
    );
    let mut registry = PluginRegistry::open(temp.path().join("registry")).unwrap();
    let options = InstallOptions {
        allow_unsigned: true,
        enable_on_install: true,
        ..InstallOptions::default()
    };
    let installed = registry.install_from_source(&source, &options).unwrap();
    assert_eq!(installed.id(), ECHO_ID);
    assert!(installed.enabled);
    assert!(!installed.is_signed());

    // The installed entry is the component binary, copied verbatim.
    let installed_entry = fs::read(installed.dir.join("plugin.wasm")).unwrap();
    assert_eq!(
        installed_entry,
        wat::parse_str(COMPONENT_ECHO_WAT).unwrap(),
        "the registry must copy the component entry byte-for-byte"
    );

    // Enabled component plugins load and run through `open_host`.
    let host = registry.open_host(host_config(&[])).unwrap();
    assert!(host.is_loaded(ECHO_ID));
    let input = json!({"via": "registry"});
    assert_eq!(host.execute(ECHO_ID, &input).unwrap().output, input);

    // Disabling persists and `open_host` skips the component.
    registry.set_enabled(ECHO_ID, false).unwrap();
    let host = registry.open_host(host_config(&[])).unwrap();
    assert!(!host.is_loaded(ECHO_ID));
    assert!(matches!(
        host.execute(ECHO_ID, &json!({})),
        Err(PluginError::PluginNotFound(id)) if id == ECHO_ID
    ));
}

#[test]
fn component_plugins_use_the_same_manifest_and_signature_policy() {
    let temp = tempfile::tempdir().unwrap();
    let id = "com.example.comp-signed";
    let key = test_signing_key(42);
    let key_id = "component-test-key";

    let signed = signed_manifest(&manifest_value(id, &[]), key_id, &key);
    let bytes = wat::parse_str(COMPONENT_ECHO_WAT).expect("component WAT must assemble");
    let signed_dir = write_raw_plugin(&temp.path().join("signed"), &signed, &bytes);

    // Trusted key: the signed component loads and runs.
    let mut trusted = PluginHost::new(trusted_host_config(key_id, &key, &[])).unwrap();
    trusted.load_plugin(&signed_dir).unwrap();
    assert_eq!(
        trusted
            .execute(id, &json!({"signed": true}))
            .unwrap()
            .output,
        json!({"signed": true})
    );

    // Signed with an untrusted key: rejected even though unsigned plugins are
    // allowed (allow_unsigned never bypasses an invalid/untrusted signature).
    let mut untrusted = PluginHost::new(host_config(&[])).unwrap();
    assert!(matches!(
        untrusted.load_plugin(&signed_dir),
        Err(PluginError::UnknownSigningKey(name)) if name == key_id
    ));

    // Unsigned component on a strict host: rejected before compilation.
    let unsigned_dir = write_component(
        temp.path(),
        "unsigned",
        "com.example.comp-unsigned",
        &[],
        COMPONENT_ECHO_WAT,
    );
    let mut strict = PluginHost::new(HostConfig::default()).unwrap();
    assert!(matches!(
        strict.load_plugin(&unsigned_dir),
        Err(PluginError::MissingSignature(name)) if name == "com.example.comp-unsigned"
    ));
}

#[test]
fn wit_world_matches_host_contract() {
    use wit_parser::{Resolve, Type, TypeDefKind, WorldItem, WorldKey};

    let mut resolve = Resolve::default();
    let pkg = resolve
        .push_str(
            "realwor-plugin.wit",
            include_str!("../wit/realwor-plugin.wit"),
        )
        .expect("wit/realwor-plugin.wit must parse");
    let name = &resolve.packages[pkg].name;
    assert_eq!(name.namespace, "realwor");
    assert_eq!(name.name, "plugin");
    assert_eq!(
        name.version.as_ref().map(ToString::to_string).as_deref(),
        Some("0.1.0")
    );
    // This is the exact import string the host links (HOST_COMPONENT_INTERFACE).
    assert_eq!(name.interface_id("host"), "realwor:plugin/host@0.1.0");

    let world_id = resolve.select_world(&[pkg], Some("plugin")).unwrap();
    let world = &resolve.worlds[world_id];

    // The world imports exactly the `host` interface.
    assert_eq!(world.imports.len(), 1);
    let (key, item) = world.imports.iter().next().unwrap();
    let WorldKey::Interface(iface_id) = key else {
        panic!("host import must be an interface, got {key:?}");
    };
    assert!(matches!(item, WorldItem::Interface { .. }));
    let iface = &resolve.interfaces[*iface_id];
    assert_eq!(iface.name.as_deref(), Some("host"));
    assert_eq!(iface.package, Some(pkg));
    assert_eq!(iface.functions.len(), 2);

    let log = &iface.functions["log"];
    assert_eq!(log.params.len(), 2);
    assert_eq!(log.params[0].name, "level");
    assert_eq!(log.params[0].ty, Type::U8);
    assert_eq!(log.params[1].name, "message");
    assert_eq!(log.params[1].ty, Type::String);
    assert_eq!(log.result, None);

    let read_file = &iface.functions["read-file"];
    assert_eq!(read_file.params.len(), 1);
    assert_eq!(read_file.params[0].name, "path");
    assert_eq!(read_file.params[0].ty, Type::String);
    let read_result = match read_file.result {
        Some(Type::Id(id)) => &resolve.types[id].kind,
        other => panic!("read-file must return a result, got {other:?}"),
    };
    match read_result {
        TypeDefKind::Result(result) => {
            assert_eq!(result.ok, Some(Type::String));
            assert_eq!(result.err, Some(Type::String));
        }
        other => panic!("read-file must return a result, got {other:?}"),
    }

    // The world exports exactly `run(input: string) -> result<string, string>`.
    assert_eq!(world.exports.len(), 1);
    let (key, item) = world.exports.iter().next().unwrap();
    assert_eq!(key, &WorldKey::Name("run".to_owned()));
    let WorldItem::Function(run) = item else {
        panic!("run export must be a function");
    };
    assert_eq!(run.params.len(), 1);
    assert_eq!(run.params[0].name, "input");
    assert_eq!(run.params[0].ty, Type::String);
    let run_result = match &run.result {
        Some(Type::Id(id)) => &resolve.types[*id].kind,
        other => panic!("run must return a result, got {other:?}"),
    };
    match run_result {
        TypeDefKind::Result(result) => {
            assert_eq!(result.ok, Some(Type::String));
            assert_eq!(result.err, Some(Type::String));
        }
        other => panic!("run must return a result, got {other:?}"),
    }
}
