//! End-to-end execution tests: real WAT-compiled plugins loaded through
//! `PluginHost`, exercising output handling, capability gating, workspace
//! reads, fuel, timeouts, memory and log limits, unload and ABI validation.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{
    host_config, manifest_value, write_plugin, write_plugin_at, write_raw_plugin,
    ABSOLUTE_READER_WAT, BAD_JSON_WAT, ECHO_WAT, ESCAPE_READER_WAT, GREETER_WAT, GROW_WAT,
    HUGE_OUTPUT_WAT, READER_WAT, SPAM_WAT, SPIN_WAT, TRAP_WAT,
};
use realwor_plugins::{
    Capability, HostConfig, LogEntry, LogLevel, PluginError, PluginHost, DEFAULT_FUEL,
    DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_OUTPUT_BYTES,
};
use serde_json::{json, Value};

const GREETER_ID: &str = "com.example.greeter";

fn greeter_plugin(root: &Path) -> std::path::PathBuf {
    write_plugin_at(
        root,
        "greeter",
        &manifest_value(GREETER_ID, &["log"]),
        GREETER_WAT,
    )
}

fn log_only_host() -> PluginHost {
    let mut config = host_config(&[Capability::Log, Capability::WorkspaceRead]);
    config.allow_unsigned = true;
    PluginHost::new(config).unwrap()
}

#[test]
fn executes_plugin_returns_output_logs_fuel_and_elapsed() {
    let temp = tempfile::tempdir().unwrap();
    let dir = greeter_plugin(temp.path());
    let mut host = log_only_host();

    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.id(), GREETER_ID);
    assert_eq!(info.manifest.name, "Test Plugin");
    assert!(!info.is_signed());
    assert_eq!(info.effective_capabilities, vec![Capability::Log]);
    assert!(info.has_capability(Capability::Log));
    assert!(!info.has_capability(Capability::WorkspaceRead));
    assert!(host.is_loaded(GREETER_ID));
    assert_eq!(host.list_plugins().len(), 1);
    assert_eq!(host.plugin(GREETER_ID).unwrap().id(), GREETER_ID);

    let result = host
        .execute(GREETER_ID, &json!({"name": "Realwor"}))
        .unwrap();
    assert_eq!(result.plugin_id, GREETER_ID);
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(
        result.logs,
        vec![LogEntry {
            level: LogLevel::Info,
            message: "hello from greeter".to_owned(),
        }]
    );
    assert!(!result.logs_truncated);
    assert!(result.fuel_consumed > 0, "entrypoint must consume fuel");
    assert!(result.fuel_consumed <= DEFAULT_FUEL);
    assert!(result.elapsed < Duration::from_secs(2));
}

#[test]
fn passes_json_input_to_guest_memory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "echo",
        &manifest_value("com.example.echo", &["log"]),
        ECHO_WAT,
    );
    let mut host = log_only_host();
    host.load_plugin(&dir).unwrap();

    let input = json!({"alpha": 1, "beta": [true, "x"], "nested": {"k": null}});
    let result = host.execute("com.example.echo", &input).unwrap();
    assert_eq!(result.logs.len(), 1);
    assert_eq!(result.logs[0].level, LogLevel::Info);
    let echoed: Value = serde_json::from_str(&result.logs[0].message).unwrap();
    assert_eq!(echoed, input, "guest must receive the exact JSON input");
}

#[test]
fn effective_capabilities_are_intersection_and_extra_grants_are_not_forwarded() {
    let temp = tempfile::tempdir().unwrap();
    // The manifest declares both capabilities, but the host grants only `log`.
    let dir = write_plugin_at(
        temp.path(),
        "greeter",
        &manifest_value(GREETER_ID, &["log", "workspace.read"]),
        GREETER_WAT,
    );
    let mut host = PluginHost::new(host_config(&[Capability::Log])).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.effective_capabilities, vec![Capability::Log]);
    assert!(info.has_capability(Capability::Log));
    assert!(!info.has_capability(Capability::WorkspaceRead));
    host.execute(GREETER_ID, &json!({})).unwrap();
}

#[test]
fn undeclared_log_capability_is_denied_even_when_host_grants_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "greeter",
        &manifest_value(GREETER_ID, &[]),
        GREETER_WAT,
    );
    let mut host = log_only_host();
    let info = host.load_plugin(&dir).unwrap();
    assert!(info.effective_capabilities.is_empty());

    let err = host.execute(GREETER_ID, &json!({})).unwrap_err();
    assert!(
        matches!(
            &err,
            PluginError::CapabilityDenied { plugin, capability }
                if plugin == GREETER_ID && *capability == Capability::Log
        ),
        "unexpected error: {err:?}"
    );
    assert!(err.is_policy_error());
}

#[test]
fn declared_but_ungranted_log_capability_is_denied() {
    let temp = tempfile::tempdir().unwrap();
    let dir = greeter_plugin(temp.path());
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert!(info.effective_capabilities.is_empty());

    let err = host.execute(GREETER_ID, &json!({})).unwrap_err();
    assert!(matches!(
        err,
        PluginError::CapabilityDenied {
            capability: Capability::Log,
            ..
        }
    ));
}

#[test]
fn workspace_read_is_denied_when_not_granted() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    fs::write(workspace.join("data.txt"), "hello workspace").unwrap();

    let dir = write_plugin_at(
        temp.path(),
        "reader",
        &manifest_value("com.example.reader", &["log", "workspace.read"]),
        READER_WAT,
    );
    // Host grants only `log`; `workspace.read` is declared but not granted.
    let config = host_config(&[Capability::Log]);
    let mut host = PluginHost::new(config).unwrap();
    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(info.effective_capabilities, vec![Capability::Log]);

    let err = host.execute("com.example.reader", &json!({})).unwrap_err();
    assert!(
        matches!(
            err,
            PluginError::CapabilityDenied {
                capability: Capability::WorkspaceRead,
                ..
            }
        ),
        "unexpected error: {err:?}"
    );
}

#[test]
fn workspace_read_returns_file_contents() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    fs::write(workspace.join("data.txt"), "hello workspace").unwrap();

    let dir = write_plugin_at(
        temp.path(),
        "reader",
        &manifest_value("com.example.reader", &["log", "workspace.read"]),
        READER_WAT,
    );
    let mut config = host_config(&[Capability::Log, Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace.clone());
    let mut host = PluginHost::new(config).unwrap();
    assert_eq!(
        host.workspace_root(),
        Some(fs::canonicalize(&workspace).unwrap().as_path())
    );

    let info = host.load_plugin(&dir).unwrap();
    assert_eq!(
        info.effective_capabilities,
        vec![Capability::Log, Capability::WorkspaceRead]
    );
    let result = host.execute("com.example.reader", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(
        result.logs,
        vec![LogEntry {
            level: LogLevel::Info,
            message: "hello workspace".to_owned(),
        }]
    );
}

#[test]
fn workspace_read_rejects_traversal_and_absolute_paths() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let secret = "TOP SECRET OUTSIDE WORKSPACE";
    fs::write(temp.path().join("secret.txt"), secret).unwrap();
    fs::write(workspace.join("data.txt"), "inside").unwrap();

    let mut config = host_config(&[Capability::Log, Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace.clone());
    let mut host = PluginHost::new(config).unwrap();

    for (name, id, wat) in [
        ("escape", "com.example.escape", ESCAPE_READER_WAT),
        ("absolute", "com.example.absolute", ABSOLUTE_READER_WAT),
    ] {
        let dir = write_plugin_at(
            temp.path(),
            name,
            &manifest_value(id, &["log", "workspace.read"]),
            wat,
        );
        host.load_plugin(&dir).unwrap();
        let result = host.execute(id, &json!({})).unwrap();
        assert_eq!(result.output, json!({"ok": true}));
        assert_eq!(
            result.logs,
            vec![LogEntry {
                level: LogLevel::Warn,
                message: "escape-denied".to_owned(),
            }],
            "{name} must be denied"
        );
        let serialized = serde_json::to_string(&result.logs).unwrap();
        assert!(!serialized.contains(secret));
    }

    // A symlink inside the workspace pointing outside must also be denied.
    let outside = temp.path().join("outside-link-target.txt");
    fs::write(&outside, secret).unwrap();
    let link = workspace.join("data.txt");
    fs::remove_file(&link).unwrap();
    let linked = {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, &link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(&outside, &link).is_ok()
        }
    };
    if linked {
        let dir = write_plugin_at(
            temp.path(),
            "symlink-reader",
            &manifest_value("com.example.symlinkreader", &["log", "workspace.read"]),
            READER_WAT,
        );
        host.load_plugin(&dir).unwrap();
        let result = host
            .execute("com.example.symlinkreader", &json!({}))
            .unwrap();
        assert_eq!(
            result.logs,
            vec![LogEntry {
                level: LogLevel::Warn,
                message: "read failed".to_owned(),
            }],
            "a workspace symlink escaping the root must be rejected"
        );
    } else {
        eprintln!("skipping symlink read test: cannot create file symlinks on this system");
    }
}

#[test]
fn workspace_read_enforces_guest_buffer_and_host_size_limits() {
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "reader",
        &manifest_value("com.example.reader", &["log", "workspace.read"]),
        READER_WAT,
    );

    // File larger than the guest's 4096-byte output buffer -> -3.
    fs::write(workspace.join("data.txt"), "x".repeat(4097)).unwrap();
    let mut config = host_config(&[Capability::Log, Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace.clone());
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.reader", &json!({})).unwrap();
    assert_eq!(
        result.logs,
        vec![LogEntry {
            level: LogLevel::Warn,
            message: "read failed".to_owned(),
        }]
    );

    // File larger than the host's configured read limit -> -4.
    fs::write(workspace.join("data.txt"), "hello workspace").unwrap();
    let mut config = host_config(&[Capability::Log, Capability::WorkspaceRead]);
    config.workspace_root = Some(workspace.clone());
    config.limits.max_workspace_read_bytes = 4;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.reader", &json!({})).unwrap();
    assert_eq!(
        result.logs,
        vec![LogEntry {
            level: LogLevel::Warn,
            message: "read failed".to_owned(),
        }]
    );
}

#[test]
fn fuel_exhaustion_is_reported_as_out_of_fuel() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "spin",
        &manifest_value("com.example.spin", &[]),
        SPIN_WAT,
    );
    let mut config = host_config(&[]);
    config.limits.fuel = 50_000;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();

    let err = host.execute("com.example.spin", &json!({})).unwrap_err();
    assert!(
        matches!(err, PluginError::OutOfFuel { fuel: 50_000 }),
        "expected OutOfFuel, got {err:?}"
    );
}

#[test]
fn timeout_interrupts_an_infinite_loop() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "spin",
        &manifest_value("com.example.spin", &[]),
        SPIN_WAT,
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
    let err = host.execute("com.example.spin", &json!({})).unwrap_err();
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
fn disabling_timeout_keeps_plugins_working_and_fuel_still_stops_loops() {
    let temp = tempfile::tempdir().unwrap();
    let greeter = greeter_plugin(temp.path());
    let spin = write_plugin_at(
        temp.path(),
        "spin",
        &manifest_value("com.example.spin", &[]),
        SPIN_WAT,
    );

    // With epoch interruption disabled the store must not trap immediately.
    let mut config = host_config(&[Capability::Log]);
    config.limits.timeout = None;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&greeter).unwrap();
    let result = host.execute(GREETER_ID, &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);

    // Fuel remains the deterministic limit when no timeout is configured.
    let mut config = host_config(&[]);
    config.limits.timeout = None;
    config.limits.fuel = 50_000;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&spin).unwrap();
    let err = host.execute("com.example.spin", &json!({})).unwrap_err();
    assert!(
        matches!(err, PluginError::OutOfFuel { fuel: 50_000 }),
        "got {err:?}"
    );
}

#[test]
fn traps_and_invalid_outputs_are_structured_errors() {
    let temp = tempfile::tempdir().unwrap();
    let cases: Vec<(&str, &str, &str)> = vec![
        ("trap", "com.example.trap", TRAP_WAT),
        ("bad-json", "com.example.badjson", BAD_JSON_WAT),
        ("huge-output", "com.example.huge", HUGE_OUTPUT_WAT),
    ];
    for (dir_name, id, wat) in cases {
        let dir = write_plugin_at(temp.path(), dir_name, &manifest_value(id, &[]), wat);
        let mut host = PluginHost::new(host_config(&[])).unwrap();
        host.load_plugin(&dir).unwrap();
        let err = host.execute(id, &json!({})).unwrap_err();
        match (id, &err) {
            ("com.example.trap", PluginError::Trap(message)) => {
                assert!(!message.is_empty());
            }
            ("com.example.badjson", PluginError::InvalidOutput(message)) => {
                assert!(message.contains("JSON"), "message: {message}");
            }
            ("com.example.huge", PluginError::OutputTooLarge { size, max }) => {
                assert_eq!(*size, 16_777_215);
                assert_eq!(*max, DEFAULT_MAX_OUTPUT_BYTES);
            }
            other => panic!("unexpected outcome for {id}: {other:?}"),
        }
    }
}

#[test]
fn zero_length_output_is_json_null() {
    let temp = tempfile::tempdir().unwrap();
    let wat = r#"(module
        (memory (export "memory") 1)
        (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
        (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#;
    let dir = write_plugin_at(
        temp.path(),
        "null-output",
        &manifest_value("com.example.null", &[]),
        wat,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.null", &json!({})).unwrap();
    assert!(result.output.is_null());
    assert!(result.logs.is_empty());
}

#[test]
fn input_larger_than_limit_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let dir = greeter_plugin(temp.path());
    let mut config = host_config(&[Capability::Log]);
    config.limits.max_input_bytes = 8;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute(GREETER_ID, &json!({"name": "Realwor"}))
        .unwrap_err();
    match err {
        PluginError::InputTooLarge { size, max } => {
            assert!(size > 8);
            assert_eq!(max, 8);
        }
        other => panic!("expected InputTooLarge, got {other:?}"),
    }
}

#[test]
fn guest_memory_limit_is_enforced() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "grow",
        &manifest_value("com.example.grow", &[]),
        GROW_WAT,
    );

    // 1 MiB cap: growing by 100 pages (6.25 MiB) fails, so the guest returns
    // its normal output.
    let mut config = host_config(&[]);
    config.limits.max_memory_bytes = 1024 * 1024;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.grow", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));

    // Default 64 MiB cap: the growth succeeds and the fixture then traps.
    assert_eq!(
        realwor_plugins::Limits::default().max_memory_bytes,
        DEFAULT_MAX_MEMORY_BYTES
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host.execute("com.example.grow", &json!({})).unwrap_err();
    assert!(matches!(err, PluginError::Trap(_)), "got {err:?}");
}

#[test]
fn log_retention_is_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "spam",
        &manifest_value("com.example.spam", &["log"]),
        SPAM_WAT,
    );

    // Entry count limit.
    let mut config = host_config(&[Capability::Log]);
    config.limits.max_log_entries = 3;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.spam", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(result.logs.len(), 3);
    assert!(result.logs_truncated);
    assert!(result
        .logs
        .iter()
        .all(|entry| entry.message == "hello from greeter" && entry.level == LogLevel::Info));

    // Byte limit: only the first 5 bytes of the message are kept.
    let mut config = host_config(&[Capability::Log]);
    config.limits.max_log_bytes = 5;
    let mut host = PluginHost::new(config).unwrap();
    host.load_plugin(&dir).unwrap();
    let result = host.execute("com.example.spam", &json!({})).unwrap();
    assert_eq!(result.logs.len(), 1);
    assert_eq!(result.logs[0].message, "hello");
    assert!(result.logs_truncated);
}

#[test]
fn load_rejects_modules_outside_the_abi() {
    let temp = tempfile::tempdir().unwrap();

    let cases: &[(&str, &str, &str)] = &[
        (
            "missing-run",
            r#"(module
                (memory (export "memory") 1)
                (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024)))"#,
            "realwor_run",
        ),
        (
            "missing-memory",
            r#"(module
                (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
                (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#,
            "memory",
        ),
        (
            "wrong-run-signature",
            r#"(module
                (memory (export "memory") 1)
                (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
                (func (export "realwor_run") (param i32) (param i32) (result i32) (i32.const 0)))"#,
            "realwor_run",
        ),
        (
            "missing-alloc",
            r#"(module
                (memory (export "memory") 1)
                (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#,
            "realwor_alloc",
        ),
    ];
    for (name, wat, needle) in cases {
        let dir = write_plugin_at(
            temp.path(),
            name,
            &manifest_value(&format!("com.example.{name}"), &[]),
            wat,
        );
        let mut host = PluginHost::new(host_config(&[])).unwrap();
        let err = host.load_plugin(&dir).unwrap_err();
        assert!(
            matches!(&err, PluginError::InvalidAbi(message) if message.contains(needle)),
            "case {name}: expected InvalidAbi mentioning `{needle}`, got {err:?}"
        );
    }

    // Undeclared host imports are rejected at load time.
    let dir = write_plugin_at(
        &temp.path().join("wasi"),
        "plugin",
        &manifest_value("com.example.wasi", &[]),
        r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func (param i32)))
            (memory (export "memory") 1)
            (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    let err = host.load_plugin(&dir).unwrap_err();
    assert!(
        matches!(
            &err,
            PluginError::UnsupportedImport { module, name }
                if module == "wasi_snapshot_preview1" && name == "proc_exit"
        ),
        "got {err:?}"
    );

    // A host import with the wrong signature is an ABI error.
    let dir = write_plugin_at(
        &temp.path().join("badlog"),
        "plugin",
        &manifest_value("com.example.badlog", &["log"]),
        r#"(module
            (import "realwor" "log" (func $log (param i32 i32)))
            (memory (export "memory") 1)
            (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#,
    );
    let mut host = PluginHost::new(log_only_host_config()).unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::InvalidAbi(_))
    ));
}

fn log_only_host_config() -> HostConfig {
    HostConfig {
        allow_unsigned: true,
        granted_capabilities: vec![Capability::Log],
        ..HostConfig::default()
    }
}

#[test]
fn load_rejects_invalid_bytes_components_and_oversized_modules() {
    let temp = tempfile::tempdir().unwrap();

    // Not wasm at all.
    let dir = write_raw_plugin(
        &temp.path().join("garbage"),
        &manifest_value("com.example.garbage", &[]),
        b"this is not a wasm module",
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::Compile(_))
    ));

    // Component-model header: components are hosted now, so a header-only
    // component compiles as an empty component and fails ABI validation for
    // the missing `run` export. (The component path itself is covered by
    // tests/component.rs.)
    let dir = write_raw_plugin(
        &temp.path().join("component"),
        &manifest_value("com.example.component", &[]),
        &[0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00],
    );
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::InvalidAbi(message)) if message.contains("does not export `run`")
    ));

    // Module larger than the configured limit.
    let dir = greeter_plugin(temp.path());
    let mut config = host_config(&[Capability::Log]);
    config.limits.max_module_bytes = 8;
    let mut host = PluginHost::new(config).unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::ModuleTooLarge { max: 8, size }) if size > 8
    ));
}

#[test]
fn alloc_returning_invalid_pointer_is_an_abi_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "bad-alloc",
        &manifest_value("com.example.badalloc", &[]),
        r#"(module
            (memory (export "memory") 1)
            (func (export "realwor_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "realwor_run") (param i32) (param i32) (result i64) (i64.const 0)))"#,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.badalloc", &json!({"x": 1}))
        .unwrap_err();
    assert!(matches!(err, PluginError::InvalidAbi(_)), "got {err:?}");
}

#[test]
fn output_pointer_outside_memory_is_an_abi_error() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "bad-output",
        &manifest_value("com.example.badoutput", &[]),
        r#"(module
            (memory (export "memory") 1)
            (func (export "realwor_alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "realwor_run") (param i32) (param i32) (result i64)
              (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 70000))))"#,
    );
    let mut host = PluginHost::new(host_config(&[])).unwrap();
    host.load_plugin(&dir).unwrap();
    let err = host
        .execute("com.example.badoutput", &json!({}))
        .unwrap_err();
    assert!(matches!(err, PluginError::InvalidAbi(_)), "got {err:?}");
}

#[test]
fn duplicate_load_unload_and_reload() {
    let temp = tempfile::tempdir().unwrap();
    let dir = greeter_plugin(temp.path());
    let mut host = log_only_host();

    host.load_plugin(&dir).unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::PluginAlreadyLoaded(id)) if id == GREETER_ID
    ));
    assert_eq!(host.list_plugins().len(), 1);

    let info = host.unload_plugin(GREETER_ID).unwrap();
    assert_eq!(info.id(), GREETER_ID);
    assert!(!host.is_loaded(GREETER_ID));
    assert!(host.list_plugins().is_empty());
    assert!(matches!(
        host.execute(GREETER_ID, &json!({})),
        Err(PluginError::PluginNotFound(id)) if id == GREETER_ID
    ));
    assert!(matches!(
        host.unload_plugin(GREETER_ID),
        Err(PluginError::PluginNotFound(_))
    ));

    // Reloading after unload works and executes cleanly.
    host.load_plugin(&dir).unwrap();
    let result = host.execute(GREETER_ID, &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);
}

#[test]
fn execution_is_isolated_between_calls() {
    let temp = tempfile::tempdir().unwrap();
    let dir = greeter_plugin(temp.path());
    let mut host = log_only_host();
    host.load_plugin(&dir).unwrap();

    let first = host.execute(GREETER_ID, &json!({"n": 1})).unwrap();
    let second = host.execute(GREETER_ID, &json!({"n": 2})).unwrap();
    assert_eq!(first.logs.len(), 1);
    assert_eq!(
        second.logs.len(),
        1,
        "logs from a previous call must not leak into the next call"
    );
    assert_eq!(second.output, json!({"ok": true}));
}

#[test]
fn workspace_read_grant_requires_a_configured_workspace_root() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin_at(
        temp.path(),
        "reader",
        &manifest_value("com.example.reader", &["workspace.read"]),
        READER_WAT,
    );
    let config = host_config(&[Capability::WorkspaceRead]);
    assert!(config.workspace_root.is_none());
    let mut host = PluginHost::new(config).unwrap();
    let err = host.load_plugin(&dir).unwrap_err();
    assert!(
        matches!(&err, PluginError::InvalidConfig(message) if message.contains("workspace_root")),
        "got {err:?}"
    );

    // Workspace root pointing at a regular file is rejected at host creation.
    let file = temp.path().join("not-a-dir.txt");
    fs::write(&file, "x").unwrap();
    let mut config = host_config(&[]);
    config.workspace_root = Some(file);
    assert!(matches!(
        PluginHost::new(config),
        Err(PluginError::InvalidConfig(_))
    ));

    // Missing workspace root fails at host creation.
    let mut config = host_config(&[]);
    config.workspace_root = Some(temp.path().join("missing-workspace"));
    assert!(matches!(
        PluginHost::new(config),
        Err(PluginError::Io { .. })
    ));
}

#[test]
fn executing_an_unknown_plugin_is_not_found() {
    let host = log_only_host();
    assert!(matches!(
        host.execute("com.example.nope", &json!({})),
        Err(PluginError::PluginNotFound(id)) if id == "com.example.nope"
    ));
}

#[test]
fn multiple_plugins_are_independent() {
    let temp = tempfile::tempdir().unwrap();
    let greeter = write_plugin_at(
        temp.path(),
        "greeter",
        &manifest_value("com.example.greeter", &["log"]),
        GREETER_WAT,
    );
    let echo = write_plugin_at(
        temp.path(),
        "echo",
        &manifest_value("com.example.echo", &["log"]),
        ECHO_WAT,
    );
    let mut host = log_only_host();
    host.load_plugin(&greeter).unwrap();
    host.load_plugin(&echo).unwrap();
    assert_eq!(host.list_plugins().len(), 2);

    let g = host.execute("com.example.greeter", &json!({})).unwrap();
    let e = host
        .execute("com.example.echo", &json!({"k": "v"}))
        .unwrap();
    assert_eq!(g.logs[0].message, "hello from greeter");
    assert_eq!(
        serde_json::from_str::<Value>(&e.logs[0].message).unwrap(),
        json!({"k": "v"})
    );

    host.unload_plugin("com.example.greeter").unwrap();
    assert!(host.is_loaded("com.example.echo"));
    assert!(host.execute("com.example.greeter", &json!({})).is_err());
    let e = host.execute("com.example.echo", &json!({"k": 2})).unwrap();
    assert_eq!(e.output, json!({"ok": true}));
}

// Keep `write_plugin` referenced so the helper list stays obvious to readers.
#[test]
fn helper_write_plugin_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin(
        temp.path(),
        &manifest_value("com.example.helper", &["log"]),
        GREETER_WAT,
    );
    let manifest = realwor_plugins::Manifest::load(&dir).unwrap();
    assert_eq!(manifest.id, "com.example.helper");
}
