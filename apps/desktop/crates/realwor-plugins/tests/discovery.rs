//! Plugin discovery tests.

mod common;

use std::fs;

use common::{
    manifest_value, signed_manifest, test_signing_key, trusted_host_config, write_plugin_at,
    ECHO_WAT, GREETER_WAT,
};
use realwor_plugins::{discover_plugins, Capability, PluginError, PluginHost};
use serde_json::json;

#[test]
fn discovery_reports_valid_plugins_and_issues() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("plugins");
    fs::create_dir_all(&root).unwrap();

    // Valid, unsigned.
    write_plugin_at(
        &root,
        "alpha",
        &manifest_value("com.example.alpha", &["log"]),
        GREETER_WAT,
    );
    // Valid, signed (discovery records that a signature exists but does not
    // verify it).
    let key = test_signing_key(3);
    write_plugin_at(
        &root,
        "beta",
        &signed_manifest(
            &manifest_value("com.example.beta", &["log"]),
            "discovery-key",
            &key,
        ),
        ECHO_WAT,
    );
    // Hidden directory: skipped.
    write_plugin_at(
        &root,
        ".hidden",
        &manifest_value("com.example.hidden", &[]),
        GREETER_WAT,
    );
    // Directory without a manifest: ignored.
    fs::create_dir_all(root.join("no-manifest")).unwrap();
    // Stray file at the plugins root: ignored.
    fs::write(root.join("stray.txt"), "not a plugin").unwrap();
    // Broken JSON.
    fs::create_dir_all(root.join("broken-json")).unwrap();
    fs::write(root.join("broken-json").join("plugin.json"), "{ not json").unwrap();
    // Entry traversal.
    let mut traversal = manifest_value("com.example.badentry", &[]);
    traversal["entry"] = json!("../outside.wasm");
    write_plugin_at(&root, "bad-entry", &traversal, GREETER_WAT);
    // Entry file missing.
    fs::create_dir_all(root.join("missing-entry")).unwrap();
    fs::write(
        root.join("missing-entry").join("plugin.json"),
        manifest_value("com.example.missing", &[]).to_string(),
    )
    .unwrap();
    // Duplicate id of `alpha`.
    write_plugin_at(
        &root,
        "duplicate",
        &manifest_value("com.example.alpha", &[]),
        ECHO_WAT,
    );
    // Signed, then tampered: discovery lists it because it does not check
    // signatures; loading must reject it.
    let mut tampered = signed_manifest(
        &manifest_value("com.example.tampered", &["log"]),
        "discovery-key",
        &key,
    );
    tampered["name"] = json!("Changed after signing");
    write_plugin_at(&root, "tampered", &tampered, GREETER_WAT);

    let report = discover_plugins(&root).expect("plugins root is readable");
    let ids: Vec<&str> = report
        .plugins
        .iter()
        .map(|plugin| plugin.manifest.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "com.example.alpha",
            "com.example.beta",
            "com.example.tampered"
        ],
        "valid plugins sorted by id; hidden dir ignored; duplicate dropped"
    );
    let beta = report
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == "com.example.beta")
        .unwrap();
    assert!(beta.signed);
    let alpha = report
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id == "com.example.alpha")
        .unwrap();
    assert!(!alpha.signed);

    assert_eq!(
        report.issues.len(),
        4,
        "expected issues for bad-entry, broken-json, duplicate and missing-entry: {:#?}",
        report.issues
    );
    let messages = report
        .issues
        .iter()
        .map(|issue| issue.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(messages.contains("duplicate plugin id `com.example.alpha`"));
    assert!(messages.contains("InvalidEntryPath") || messages.contains("not allowed"));
    assert!(messages.contains("EntryNotFound") || messages.contains("not found"));
    assert!(report
        .issues
        .iter()
        .all(|issue| issue.to_string().contains(&issue.message)));

    // Discovery is separate from loading. The host verifies signatures; the
    // tampered plugin must fail to load even though discovery listed it.
    let mut config = trusted_host_config("discovery-key", &key, &[Capability::Log]);
    config.allow_unsigned = true;
    let mut host = PluginHost::new(config).unwrap();
    for plugin in &report.plugins {
        match plugin.manifest.id.as_str() {
            "com.example.tampered" => assert!(matches!(
                host.load_plugin(&plugin.dir),
                Err(PluginError::InvalidSignature(_))
            )),
            _ => {
                host.load_plugin(&plugin.dir).expect("valid plugin loads");
            }
        }
    }
    assert!(host.is_loaded("com.example.alpha"));
    assert!(host.is_loaded("com.example.beta"));
    assert!(!host.is_loaded("com.example.tampered"));

    let result = host
        .execute("com.example.beta", &json!({"hello": "world"}))
        .unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert!(result.logs[0].message.contains("hello"));
}

#[test]
fn discovery_of_empty_and_missing_roots() {
    let temp = tempfile::tempdir().unwrap();
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let report = discover_plugins(&empty).unwrap();
    assert!(report.plugins.is_empty());
    assert!(report.issues.is_empty());

    let missing = temp.path().join("does-not-exist");
    assert!(matches!(
        discover_plugins(&missing),
        Err(PluginError::Io { .. })
    ));
}

#[test]
fn host_discover_delegates_to_free_function() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("plugins");
    write_plugin_at(
        &root,
        "one",
        &manifest_value("com.example.one", &[]),
        GREETER_WAT,
    );
    let host = PluginHost::new(common::host_config(&[])).unwrap();
    let report = host.discover(&root).unwrap();
    assert_eq!(report.plugins.len(), 1);
    assert_eq!(report.plugins[0].manifest.id, "com.example.one");
}
