//! Manifest schema, validation and entry-path containment tests.

mod common;

use std::fs;
use std::path::Path;

use common::manifest_value;
use realwor_plugins::{Capability, Manifest, PluginError};
use serde_json::json;

fn parse(manifest: &serde_json::Value) -> Result<Manifest, PluginError> {
    Manifest::from_json(&manifest.to_string())
}

fn with_field(
    manifest: &serde_json::Value,
    field: &str,
    value: serde_json::Value,
) -> serde_json::Value {
    let mut copy = manifest.clone();
    copy[field] = value;
    copy
}

#[test]
fn parses_valid_manifest_and_capabilities() {
    let manifest = parse(&manifest_value(
        "com.example.hello",
        &["log", "workspace.read"],
    ))
    .expect("valid manifest");
    assert_eq!(manifest.id, "com.example.hello");
    assert_eq!(manifest.name, "Test Plugin");
    assert_eq!(manifest.version, "1.0.0");
    assert_eq!(manifest.description, "integration test plugin");
    assert_eq!(manifest.entry, "plugin.wasm");
    assert_eq!(
        manifest.capabilities,
        vec![Capability::Log, Capability::WorkspaceRead]
    );
    assert!(manifest.signature.is_none());
}

#[test]
fn capabilities_are_optional_and_default_to_empty() {
    let mut value = manifest_value("com.example.nocaps", &[]);
    value.as_object_mut().unwrap().remove("capabilities");
    let manifest = parse(&value).expect("manifest without capabilities");
    assert!(manifest.capabilities.is_empty());
}

#[test]
fn unknown_top_level_field_is_rejected() {
    let value = with_field(
        &manifest_value("com.example.hello", &[]),
        "extra",
        json!(true),
    );
    assert!(matches!(parse(&value), Err(PluginError::ManifestJson(_))));
}

#[test]
fn unknown_capability_is_rejected() {
    let value = manifest_value("com.example.hello", &["network"]);
    assert!(matches!(parse(&value), Err(PluginError::ManifestJson(_))));
}

#[test]
fn missing_required_fields_are_rejected() {
    for field in ["id", "name", "version", "description", "entry"] {
        let mut value = manifest_value("com.example.hello", &[]);
        value.as_object_mut().unwrap().remove(field);
        assert!(
            matches!(parse(&value), Err(PluginError::ManifestJson(_))),
            "removing `{field}` must fail"
        );
    }
}

#[test]
fn rejects_invalid_ids() {
    let mut bad: Vec<String> = [
        "",
        "UPPER",
        "a..b",
        "-leading",
        "trailing-",
        ".leading",
        "trailing.",
        "has space",
        "a/b",
        "a\\b",
        "a:b",
        "..",
        ".",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    bad.push("a".repeat(65));
    for id in bad {
        let value = manifest_value(&id, &[]);
        assert!(
            matches!(
                parse(&value),
                Err(PluginError::InvalidManifest { field: "id", .. })
            ),
            "id {id:?} must be rejected"
        );
    }

    for id in [
        "a",
        "com.example.hello",
        "plugin-1_test",
        "x.y-z_0",
        &"a".repeat(64),
    ] {
        let value = manifest_value(id, &[]);
        assert!(parse(&value).is_ok(), "id {id:?} must be accepted");
    }
}

#[test]
fn rejects_invalid_versions() {
    for version in ["", "1", "1.0", "v1.0.0", "01.2.3", "1.2.3.4", "latest"] {
        let value = with_field(
            &manifest_value("com.example.hello", &[]),
            "version",
            json!(version),
        );
        assert!(
            matches!(
                parse(&value),
                Err(PluginError::InvalidManifest {
                    field: "version",
                    ..
                })
            ),
            "version {version:?} must be rejected"
        );
    }
    for version in ["0.0.1", "1.2.3", "1.2.3-alpha.1", "1.2.3+build.5"] {
        let value = with_field(
            &manifest_value("com.example.hello", &[]),
            "version",
            json!(version),
        );
        assert!(
            parse(&value).is_ok(),
            "version {version:?} must be accepted"
        );
    }
}

#[test]
fn rejects_traversal_and_non_wasm_entries() {
    let bad_entries = [
        "",
        "../plugin.wasm",
        "sub/../../plugin.wasm",
        "..\\plugin.wasm",
        "sub\\plugin.wasm",
        "/plugin.wasm",
        "C:/plugin.wasm",
        "plugin.txt",
        "./plugin.wasm",
        "sub/../plugin.wasm",
        "plugin.wasm/",
        "a.wasm\u{0}",
    ];
    for entry in bad_entries {
        let value = with_field(
            &manifest_value("com.example.hello", &[]),
            "entry",
            json!(entry),
        );
        assert!(
            matches!(parse(&value), Err(PluginError::InvalidEntryPath(..))),
            "entry {entry:?} must be rejected"
        );
    }

    for entry in ["plugin.wasm", "modules/plugin.wasm", "a/b/c.wasm"] {
        let value = with_field(
            &manifest_value("com.example.hello", &[]),
            "entry",
            json!(entry),
        );
        assert!(parse(&value).is_ok(), "entry {entry:?} must be accepted");
    }
}

#[test]
fn rejects_bad_name_and_description() {
    let base = manifest_value("com.example.hello", &[]);
    let empty_name = with_field(&base, "name", json!("   "));
    assert!(matches!(
        parse(&empty_name),
        Err(PluginError::InvalidManifest { field: "name", .. })
    ));
    let control_name = with_field(&base, "name", json!("bad\nname"));
    assert!(matches!(
        parse(&control_name),
        Err(PluginError::InvalidManifest { field: "name", .. })
    ));
    let long_name = with_field(&base, "name", json!("n".repeat(129)));
    assert!(matches!(
        parse(&long_name),
        Err(PluginError::InvalidManifest { field: "name", .. })
    ));
    let long_description = with_field(&base, "description", json!("d".repeat(4097)));
    assert!(matches!(
        parse(&long_description),
        Err(PluginError::InvalidManifest {
            field: "description",
            ..
        })
    ));
}

#[test]
fn manifest_load_reads_plugin_json_from_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("hello");
    fs::create_dir_all(&dir).unwrap();
    // Manifest::load validates the JSON but does not require the entry yet.
    fs::write(
        dir.join("plugin.json"),
        manifest_value("com.example.hello", &["log"]).to_string(),
    )
    .unwrap();
    fs::write(dir.join("plugin.wasm"), b"not-wasm-yet").unwrap();

    let manifest = Manifest::load(&dir).expect("manifest loads");
    assert_eq!(manifest.id, "com.example.hello");
    let entry = manifest.resolve_entry(&dir).expect("entry resolves");
    assert_eq!(entry, fs::canonicalize(dir.join("plugin.wasm")).unwrap());

    assert!(matches!(
        Manifest::load(&temp.path().join("missing")),
        Err(PluginError::Io { .. })
    ));
}

#[test]
fn resolve_entry_rejects_missing_and_directory_entries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("plugin");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        manifest_value("com.example.hello", &[]).to_string(),
    )
    .unwrap();

    let manifest = Manifest::load(&dir).unwrap();
    assert!(matches!(
        manifest.resolve_entry(&dir),
        Err(PluginError::EntryNotFound(_))
    ));

    fs::create_dir(dir.join("plugin.wasm")).unwrap();
    assert!(matches!(
        manifest.resolve_entry(&dir),
        Err(PluginError::EntryNotFile(_))
    ));
}

#[cfg(any(unix, windows))]
fn try_symlink_file(original: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(original, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(original, link).is_ok()
    }
}

#[test]
fn resolve_entry_rejects_symlink_escape() {
    let temp = tempfile::tempdir().unwrap();
    let outside = temp.path().join("outside.wasm");
    fs::write(&outside, b"outside").unwrap();

    let dir = temp.path().join("plugin");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.json"),
        manifest_value("com.example.hello", &[]).to_string(),
    )
    .unwrap();

    if !try_symlink_file(&outside, &dir.join("plugin.wasm")) {
        eprintln!("skipping symlink escape test: cannot create file symlinks on this system");
        return;
    }

    let manifest = Manifest::load(&dir).unwrap();
    match manifest.resolve_entry(&dir) {
        Err(PluginError::EntryEscape { entry, target, .. }) => {
            assert_eq!(entry, "plugin.wasm");
            assert_eq!(
                target,
                fs::canonicalize(&outside).unwrap(),
                "the escaping target must be reported"
            );
        }
        other => panic!("expected EntryEscape, got {other:?}"),
    }
}

#[test]
fn signing_bytes_are_canonical_and_exclude_signature() {
    let a = parse(&manifest_value(
        "com.example.hello",
        &["workspace.read", "log"],
    ))
    .unwrap();
    let b = parse(&manifest_value(
        "com.example.hello",
        &["log", "log", "workspace.read"],
    ))
    .unwrap();
    assert_eq!(
        a.signing_bytes(),
        b.signing_bytes(),
        "capability order and duplicates must not change the signed bytes"
    );
    assert!(!a.signing_bytes().windows(9).any(|w| w == &b"signature"[..]));

    let mut signed = a.clone();
    signed
        .sign("test-key", &common::test_signing_key(7))
        .unwrap();
    assert_eq!(
        a.signing_bytes(),
        signed.signing_bytes(),
        "the signature field itself must not be covered by the signature"
    );
}
