//! Plugin registry / installer tests: install, enable, list, disable, remove,
//! signature policy, overwrite protection, traversal and atomic failure.
//!
//! All tests use real WAT fixtures assembled to `.wasm`, temp directories, and
//! the public `PluginRegistry` / `PluginHost` API (no mocks).

mod common;

use std::fs;
use std::path::Path;

use common::{
    host_config, manifest_value, signed_manifest, test_signing_key, trusted_host_config,
    verifying_key_hex, write_plugin, ECHO_WAT, GREETER_WAT,
};
use ed25519_dalek::SigningKey;
use realwor_plugins::{
    discover_plugins, Capability, InstallOptions, PluginError, PluginRegistry, TrustedKeys,
    REGISTRY_FILE_NAME, REGISTRY_SCHEMA_VERSION,
};
use serde_json::{json, Value};

const KEY_ID: &str = "registry-key";

fn key() -> SigningKey {
    test_signing_key(7)
}

fn trust(key_id: &str, key: &SigningKey) -> TrustedKeys {
    let mut keys = TrustedKeys::new();
    keys.insert_hex(key_id, &verifying_key_hex(key)).unwrap();
    keys
}

/// Secure install options that trust `KEY_ID` for `key` (unsigned rejected,
/// overwrite refused, capability escalation refused, new plugins disabled).
fn options(key: &SigningKey) -> InstallOptions {
    InstallOptions {
        trusted_keys: trust(KEY_ID, key),
        ..InstallOptions::default()
    }
}

fn signed(manifest: &Value, key: &SigningKey) -> Value {
    signed_manifest(manifest, KEY_ID, key)
}

fn signed_manifest_value(
    id: &str,
    capabilities: &[&str],
    version: &str,
    key: &SigningKey,
) -> Value {
    let mut manifest = manifest_value(id, capabilities);
    manifest["version"] = json!(version);
    signed(&manifest, key)
}

/// Sorted names of everything directly inside `root`.
fn root_entries(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Hidden entries (staging/backup/trash/temp files) directly inside `root`.
fn hidden_leftovers(root: &Path) -> Vec<String> {
    root_entries(root)
        .into_iter()
        .filter(|name| name.starts_with('.'))
        .collect()
}

fn metadata_json(root: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(root.join(REGISTRY_FILE_NAME)).unwrap()).unwrap()
}

/// Relative file paths under `dir`, `/`-separated and sorted.
fn relative_files(dir: &Path) -> Vec<String> {
    fn visit(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(base, &path, out);
            } else {
                let relative = path.strip_prefix(base).unwrap();
                let joined = relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(joined);
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, dir, &mut out);
    out.sort();
    out
}

#[cfg(unix)]
fn try_symlink_file(original: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(original, link).is_ok()
}

#[cfg(windows)]
fn try_symlink_file(original: &Path, link: &Path) -> bool {
    std::os::windows::fs::symlink_file(original, link).is_ok()
}

#[cfg(not(any(unix, windows)))]
fn try_symlink_file(_original: &Path, _link: &Path) -> bool {
    false
}

#[cfg(unix)]
fn try_symlink_dir(original: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(original, link).is_ok()
}

#[cfg(windows)]
fn try_symlink_dir(original: &Path, link: &Path) -> bool {
    std::os::windows::fs::symlink_dir(original, link).is_ok()
}

#[cfg(not(any(unix, windows)))]
fn try_symlink_dir(_original: &Path, _link: &Path) -> bool {
    false
}

/// Create a directory link. On Windows, when symlink privileges are missing,
/// fall back to a directory junction (`mklink /J`), which needs no privilege
/// and is still a reparse point the registry must refuse to follow.
#[cfg(windows)]
fn try_junction_dir(original: &Path, link: &Path) -> bool {
    let created = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(original)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    created && fs::symlink_metadata(link).is_ok()
}

#[cfg(not(windows))]
fn try_junction_dir(_original: &Path, _link: &Path) -> bool {
    false
}

fn try_link_dir(original: &Path, link: &Path) -> bool {
    try_symlink_dir(original, link) || try_junction_dir(original, link)
}

#[test]
fn install_enable_disable_remove_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let source = write_plugin(
        &temp.path().join("src-greeter"),
        &signed(&manifest_value("com.example.greeter", &["log"]), &key),
        GREETER_WAT,
    );
    let mut registry = PluginRegistry::open(&root).unwrap();

    // A fresh install is disabled by default and never enabled implicitly.
    let installed = registry
        .install_from_source(&source, &options(&key))
        .unwrap();
    assert_eq!(installed.id(), "com.example.greeter");
    assert!(installed.signed);
    assert!(!installed.enabled);
    assert_eq!(installed.dir, registry.root().join("com.example.greeter"));
    assert!(installed.dir.join("plugin.json").is_file());
    assert!(installed.dir.join("plugin.wasm").is_file());
    assert!(installed.entry_path().unwrap().is_file());

    // Registry layout and versioned metadata.
    assert_eq!(
        metadata_json(registry.root())["schema_version"],
        json!(REGISTRY_SCHEMA_VERSION)
    );
    assert_eq!(
        metadata_json(registry.root())["plugins"]["com.example.greeter"]["enabled"],
        json!(false)
    );
    assert!(hidden_leftovers(registry.root()).is_empty());

    let listed = registry.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].manifest.version, "1.0.0");
    assert!(!listed[0].enabled);
    assert!(registry.scan().unwrap().issues.is_empty());
    assert_eq!(
        registry.get("com.example.greeter").unwrap().unwrap().id(),
        "com.example.greeter"
    );

    // Disabled plugins are skipped by open_host...
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    assert!(!host.is_loaded("com.example.greeter"));
    assert!(matches!(
        host.execute("com.example.greeter", &json!({})),
        Err(PluginError::PluginNotFound(_))
    ));
    drop(host);
    // ...while raw discovery on the registry root still sees the directory
    // (discovery does not know about the enabled flag).
    assert_eq!(discover_plugins(registry.root()).unwrap().plugins.len(), 1);

    // Enable and run it.
    let enabled = registry.set_enabled("com.example.greeter", true).unwrap();
    assert!(enabled.enabled);
    assert_eq!(
        metadata_json(registry.root())["plugins"]["com.example.greeter"]["enabled"],
        json!(true)
    );
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    assert!(host.is_loaded("com.example.greeter"));
    let result = host.execute("com.example.greeter", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);
    drop(host);

    // Disable again: a fresh host does not load it.
    let disabled = registry.set_enabled("com.example.greeter", false).unwrap();
    assert!(!disabled.enabled);
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    assert!(!host.is_loaded("com.example.greeter"));
    drop(host);

    // Uninstall: directory and metadata entry are gone.
    let removed = registry.remove("com.example.greeter").unwrap();
    assert_eq!(removed.id(), "com.example.greeter");
    assert!(!removed.enabled);
    assert!(!registry.root().join("com.example.greeter").exists());
    assert!(registry.list().unwrap().is_empty());
    let meta = metadata_json(registry.root());
    assert!(meta["plugins"].get("com.example.greeter").is_none());
    assert!(hidden_leftovers(registry.root()).is_empty());

    // Unknown ids are reported as not installed.
    assert!(registry.get("com.example.nope").unwrap().is_none());
    assert!(matches!(
        registry.set_enabled("com.example.nope", true),
        Err(PluginError::PluginNotInstalled(id)) if id == "com.example.nope"
    ));
    assert!(matches!(
        registry.remove("com.example.nope"),
        Err(PluginError::PluginNotInstalled(id)) if id == "com.example.nope"
    ));

    // The removed plugin can be reinstalled, and starts disabled again.
    let reinstalled = registry
        .install_from_source(&source, &options(&key))
        .unwrap();
    assert!(!reinstalled.enabled);

    // A stale metadata entry (directory deleted out of band while enabled)
    // must not enable a freshly installed plugin with the same id.
    registry.set_enabled("com.example.greeter", true).unwrap();
    fs::remove_dir_all(registry.root().join("com.example.greeter")).unwrap();
    let fresh = registry
        .install_from_source(&source, &options(&key))
        .unwrap();
    assert!(
        !fresh.enabled,
        "a fresh install must not inherit a stale enabled flag"
    );
}

#[test]
fn signature_policy_is_enforced_at_install() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let other = test_signing_key(8);
    let mut registry = PluginRegistry::open(&root).unwrap();

    // Unsigned source with default (secure) options: rejected, nothing written.
    let unsigned_source = write_plugin(
        &temp.path().join("unsigned"),
        &manifest_value("com.example.unsigned", &["log"]),
        GREETER_WAT,
    );
    assert!(matches!(
        registry.install_from_source(&unsigned_source, &options(&key)),
        Err(PluginError::MissingSignature(id)) if id == "com.example.unsigned"
    ));
    assert!(registry.list().unwrap().is_empty());
    assert!(registry.scan().unwrap().issues.is_empty());
    assert!(!registry.root().join("com.example.unsigned").exists());
    assert!(!registry.metadata_path().exists());
    assert!(hidden_leftovers(registry.root()).is_empty());

    // Explicit development opt-in works...
    let dev_options = InstallOptions {
        allow_unsigned: true,
        ..InstallOptions::default()
    };
    let installed = registry
        .install_from_source(&unsigned_source, &dev_options)
        .unwrap();
    assert!(!installed.signed);
    // ...but a host that requires signatures rejects it again at load time.
    registry.set_enabled("com.example.unsigned", true).unwrap();
    assert!(matches!(
        registry.open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log])),
        Err(PluginError::MissingSignature(id)) if id == "com.example.unsigned"
    ));
    let host = registry.open_host(host_config(&[Capability::Log])).unwrap();
    assert!(host.is_loaded("com.example.unsigned"));
    host.execute("com.example.unsigned", &json!({})).unwrap();
    drop(host);

    // A tampered signed manifest is rejected, even with allow_unsigned and the
    // correct trusted key: a bad signature is never downgraded to "unsigned".
    let mut tampered = signed(&manifest_value("com.example.tampered", &["log"]), &key);
    tampered["name"] = json!("Changed after signing");
    let tampered_source = write_plugin(&temp.path().join("tampered"), &tampered, GREETER_WAT);
    let mut lenient = options(&key);
    lenient.allow_unsigned = true;
    assert!(matches!(
        registry.install_from_source(&tampered_source, &lenient),
        Err(PluginError::InvalidSignature(id)) if id == "com.example.tampered"
    ));
    assert!(!registry.root().join("com.example.tampered").exists());

    // Signed by a key id that is not in the trust store.
    let untrusted_source = write_plugin(
        &temp.path().join("untrusted"),
        &signed_manifest(
            &manifest_value("com.example.untrusted", &["log"]),
            "attacker",
            &other,
        ),
        GREETER_WAT,
    );
    let mut with_trust = options(&key);
    with_trust.allow_unsigned = true;
    assert!(matches!(
        registry.install_from_source(&untrusted_source, &with_trust),
        Err(PluginError::UnknownSigningKey(id)) if id == "attacker"
    ));
    assert!(!registry.root().join("com.example.untrusted").exists());

    // The installer's capability allow-list is enforced.
    let workspace_source = write_plugin(
        &temp.path().join("workspace"),
        &signed(
            &manifest_value("com.example.workspace", &["log", "workspace.read"]),
            &key,
        ),
        GREETER_WAT,
    );
    let mut restricted = options(&key);
    restricted.allowed_capabilities = Some(vec![Capability::Log]);
    assert!(matches!(
        registry.install_from_source(&workspace_source, &restricted),
        Err(PluginError::CapabilityNotAllowed { plugin, capability })
            if plugin == "com.example.workspace" && capability == Capability::WorkspaceRead
    ));
    assert!(!registry.root().join("com.example.workspace").exists());

    // Unknown capability names never reach the registry (strict manifest).
    let unknown_cap_source = write_plugin(
        &temp.path().join("unknown-cap"),
        &manifest_value("com.example.network", &["network"]),
        GREETER_WAT,
    );
    assert!(matches!(
        registry.install_from_source(&unknown_cap_source, &dev_options),
        Err(PluginError::ManifestJson(_))
    ));
    assert!(!registry.root().join("com.example.network").exists());
}

#[test]
fn replace_requires_opt_in_and_preserves_enabled_state() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    let v1_source = write_plugin(
        &temp.path().join("v1"),
        &signed_manifest_value("com.example.upgrade", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    let mut install_options = options(&key);
    install_options.enable_on_install = true;
    let v1 = registry
        .install_from_source(&v1_source, &install_options)
        .unwrap();
    assert!(v1.enabled);
    let v1_wasm = fs::read(v1_source.join("plugin.wasm")).unwrap();
    assert_eq!(fs::read(v1.dir.join("plugin.wasm")).unwrap(), v1_wasm);

    // Without `replace`: refused; the installed copy and state are untouched.
    let v2_manifest = signed_manifest_value("com.example.upgrade", &["log"], "2.0.0", &key);
    let v2_source = write_plugin(&temp.path().join("v2"), &v2_manifest, ECHO_WAT);
    assert!(matches!(
        registry.install_from_source(&v2_source, &options(&key)),
        Err(PluginError::PluginAlreadyInstalled(id)) if id == "com.example.upgrade"
    ));
    let still = registry.get("com.example.upgrade").unwrap().unwrap();
    assert_eq!(still.manifest.version, "1.0.0");
    assert!(still.enabled);
    assert_eq!(fs::read(still.dir.join("plugin.wasm")).unwrap(), v1_wasm);
    assert!(hidden_leftovers(registry.root()).is_empty());

    // Explicit replace: new version, directory replaced, enabled state kept
    // even though `enable_on_install` is false.
    let mut replace_options = options(&key);
    replace_options.replace = true;
    let v2 = registry
        .install_from_source(&v2_source, &replace_options)
        .unwrap();
    assert_eq!(v2.manifest.version, "2.0.0");
    assert!(v2.enabled);
    assert_eq!(
        fs::read(v2.dir.join("plugin.wasm")).unwrap(),
        fs::read(v2_source.join("plugin.wasm")).unwrap()
    );
    assert_eq!(registry.list().unwrap().len(), 1);
    assert!(hidden_leftovers(registry.root()).is_empty());
    assert_eq!(
        metadata_json(registry.root())["plugins"]["com.example.upgrade"]["enabled"],
        json!(true)
    );

    // The replacement is what runs now.
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    let result = host.execute("com.example.upgrade", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    drop(host);
}

#[test]
fn capability_escalation_on_replace_is_rejected_unless_explicitly_allowed() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    let v1_source = write_plugin(
        &temp.path().join("v1"),
        &signed_manifest_value("com.example.escalate", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    registry
        .install_from_source(&v1_source, &options(&key))
        .unwrap();

    // Upgrading from ["log"] to ["log", "workspace.read"] is refused by default.
    let v2_source = write_plugin(
        &temp.path().join("v2"),
        &signed_manifest_value(
            "com.example.escalate",
            &["log", "workspace.read"],
            "2.0.0",
            &key,
        ),
        ECHO_WAT,
    );
    let mut replace_options = options(&key);
    replace_options.replace = true;
    match registry.install_from_source(&v2_source, &replace_options) {
        Err(PluginError::CapabilityEscalation { plugin, added }) => {
            assert_eq!(plugin, "com.example.escalate");
            assert_eq!(added, vec![Capability::WorkspaceRead]);
        }
        other => panic!("expected CapabilityEscalation, got {other:?}"),
    }
    let still = registry.get("com.example.escalate").unwrap().unwrap();
    assert_eq!(still.manifest.version, "1.0.0");
    assert_eq!(still.manifest.capabilities, vec![Capability::Log]);

    // Explicit opt-in allows the escalation.
    replace_options.allow_capability_escalation = true;
    let v2 = registry
        .install_from_source(&v2_source, &replace_options)
        .unwrap();
    assert_eq!(v2.manifest.version, "2.0.0");
    assert_eq!(
        v2.manifest.capabilities,
        vec![Capability::Log, Capability::WorkspaceRead]
    );

    // Dropping a capability is not an escalation and needs no opt-in.
    let v3_source = write_plugin(
        &temp.path().join("v3"),
        &signed_manifest_value("com.example.escalate", &[], "3.0.0", &key),
        GREETER_WAT,
    );
    let mut plain_replace = options(&key);
    plain_replace.replace = true;
    let v3 = registry
        .install_from_source(&v3_source, &plain_replace)
        .unwrap();
    assert_eq!(v3.manifest.version, "3.0.0");
    assert!(v3.manifest.capabilities.is_empty());
}

#[cfg(windows)]
#[test]
fn metadata_write_failure_rolls_back_install_and_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    // A valid, enabled installation.
    let v1_source = write_plugin(
        &temp.path().join("v1"),
        &signed_manifest_value("com.example.rollback", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    let mut install_options = options(&key);
    install_options.enable_on_install = true;
    registry
        .install_from_source(&v1_source, &install_options)
        .unwrap();
    let before = metadata_json(registry.root());
    let metadata_path = registry.metadata_path();

    // Make registry.json read-only: on Windows rewriting it fails at the final
    // rename, which happens *after* the plugin directory has been swapped into
    // place. (On Unix a read-only file in a writable directory can still be
    // replaced by rename, so this fault injection is Windows-specific.)
    let mut readonly = fs::metadata(&metadata_path).unwrap().permissions();
    readonly.set_readonly(true);
    fs::set_permissions(&metadata_path, readonly).unwrap();

    // Fresh install of a second plugin fails and is rolled back.
    let second_source = write_plugin(
        &temp.path().join("second"),
        &signed_manifest_value("com.example.second", &["log"], "1.0.0", &key),
        ECHO_WAT,
    );
    let fresh = registry.install_from_source(&second_source, &options(&key));
    assert!(
        matches!(fresh, Err(PluginError::Io { .. })),
        "expected the metadata rename to fail, got {fresh:?}"
    );
    assert!(!registry.root().join("com.example.second").exists());
    assert_eq!(metadata_json(registry.root()), before);
    assert!(hidden_leftovers(registry.root()).is_empty());

    // Replacement of the first plugin fails and restores the previous copy.
    let v2_source = write_plugin(
        &temp.path().join("v2"),
        &signed_manifest_value("com.example.rollback", &["log"], "2.0.0", &key),
        ECHO_WAT,
    );
    let mut replace_options = options(&key);
    replace_options.replace = true;
    let replaced = registry.install_from_source(&v2_source, &replace_options);
    assert!(
        matches!(replaced, Err(PluginError::Io { .. })),
        "expected the metadata rename to fail, got {replaced:?}"
    );
    assert_eq!(metadata_json(registry.root()), before);
    assert!(hidden_leftovers(registry.root()).is_empty());

    // Restore write permissions so the tempdir can be cleaned up.
    #[allow(clippy::permissions_set_readonly_false)]
    {
        let mut writable = fs::metadata(&metadata_path).unwrap().permissions();
        writable.set_readonly(false);
        fs::set_permissions(&metadata_path, writable).unwrap();
    }

    // The original installation is intact, still enabled and runnable.
    let listed = registry.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id(), "com.example.rollback");
    assert_eq!(listed[0].manifest.version, "1.0.0");
    assert!(listed[0].enabled);
    assert_eq!(
        fs::read(listed[0].dir.join("plugin.wasm")).unwrap(),
        fs::read(v1_source.join("plugin.wasm")).unwrap()
    );
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    let result = host.execute("com.example.rollback", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
}

#[test]
fn failed_installs_leave_no_partial_state() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    let lenient = InstallOptions {
        allow_unsigned: true,
        ..InstallOptions::default()
    };

    // Missing entry module.
    let missing_dir = temp.path().join("missing-entry");
    fs::create_dir_all(&missing_dir).unwrap();
    fs::write(
        missing_dir.join("plugin.json"),
        manifest_value("com.example.missing", &["log"]).to_string(),
    )
    .unwrap();
    assert!(matches!(
        registry.install_from_source(&missing_dir, &lenient),
        Err(PluginError::EntryNotFound(_))
    ));

    // Traversal and absolute entry paths.
    let mut traversal = manifest_value("com.example.traversal", &[]);
    traversal["entry"] = json!("../outside.wasm");
    let traversal_dir = write_plugin(&temp.path().join("traversal"), &traversal, GREETER_WAT);
    assert!(matches!(
        registry.install_from_source(&traversal_dir, &lenient),
        Err(PluginError::InvalidEntryPath(_, _))
    ));
    let mut absolute = manifest_value("com.example.absolute", &[]);
    absolute["entry"] = json!("/tmp/outside.wasm");
    let absolute_dir = write_plugin(&temp.path().join("absolute"), &absolute, GREETER_WAT);
    assert!(matches!(
        registry.install_from_source(&absolute_dir, &lenient),
        Err(PluginError::InvalidEntryPath(_, _))
    ));

    // Garbage manifest JSON.
    let bad_dir = temp.path().join("bad-json");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(bad_dir.join("plugin.json"), "{ not json").unwrap();
    assert!(matches!(
        registry.install_from_source(&bad_dir, &lenient),
        Err(PluginError::ManifestJson(_))
    ));

    // Source that is not a directory.
    let file_source = temp.path().join("not-a-dir");
    fs::write(&file_source, "just a file").unwrap();
    assert!(matches!(
        registry.install_from_source(&file_source, &lenient),
        Err(PluginError::InvalidInstallSource(_))
    ));

    // Module larger than the configured cap.
    let big_dir = write_plugin(
        &temp.path().join("big"),
        &manifest_value("com.example.big", &["log"]),
        GREETER_WAT,
    );
    let mut tiny = lenient.clone();
    tiny.max_module_bytes = 8;
    assert!(matches!(
        registry.install_from_source(&big_dir, &tiny),
        Err(PluginError::ModuleTooLarge { .. })
    ));

    // Nothing was created by any of the failures.
    assert!(registry.list().unwrap().is_empty());
    assert!(registry.scan().unwrap().issues.is_empty());
    assert!(!registry.metadata_path().exists());
    assert!(root_entries(registry.root()).is_empty());

    // A failed replacement leaves the previous installation, its enabled state
    // and its module bytes untouched.
    let v1_source = write_plugin(
        &temp.path().join("v1"),
        &signed_manifest_value("com.example.atomic", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    let mut install_options = options(&key);
    install_options.enable_on_install = true;
    let v1 = registry
        .install_from_source(&v1_source, &install_options)
        .unwrap();
    let installed_wasm = fs::read(v1.dir.join("plugin.wasm")).unwrap();

    let mut tampered = signed_manifest_value("com.example.atomic", &["log"], "2.0.0", &key);
    tampered["name"] = json!("Tampered after signing");
    let bad_source = write_plugin(&temp.path().join("bad"), &tampered, ECHO_WAT);
    let mut replace_options = options(&key);
    replace_options.replace = true;
    assert!(matches!(
        registry.install_from_source(&bad_source, &replace_options),
        Err(PluginError::InvalidSignature(_))
    ));
    let after = registry.get("com.example.atomic").unwrap().unwrap();
    assert_eq!(after.manifest.version, "1.0.0");
    assert!(after.enabled);
    assert_eq!(
        fs::read(after.dir.join("plugin.wasm")).unwrap(),
        installed_wasm
    );
    assert!(hidden_leftovers(registry.root()).is_empty());

    // The surviving install is still loadable and runnable.
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    let result = host.execute("com.example.atomic", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    drop(host);
}

#[test]
fn install_rejects_entry_and_manifest_symlink_escapes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let mut registry = PluginRegistry::open(&root).unwrap();
    let lenient = InstallOptions {
        allow_unsigned: true,
        ..InstallOptions::default()
    };

    // Entry module is a symlink (or, on Windows without symlink privileges, a
    // directory junction) pointing outside the source directory.
    let outside_wasm = temp.path().join("outside.wasm");
    fs::write(&outside_wasm, wat::parse_str(GREETER_WAT).unwrap()).unwrap();
    let outside_dir = temp.path().join("outside-entry-dir");
    fs::create_dir_all(&outside_dir).unwrap();
    let dir = write_plugin(
        &temp.path().join("symlink-entry"),
        &manifest_value("com.example.symlinkentry", &["log"]),
        GREETER_WAT,
    );
    fs::remove_file(dir.join("plugin.wasm")).unwrap();
    if try_symlink_file(&outside_wasm, &dir.join("plugin.wasm"))
        || try_link_dir(&outside_dir, &dir.join("plugin.wasm"))
    {
        assert!(matches!(
            registry.install_from_source(&dir, &lenient),
            Err(PluginError::EntryEscape { .. })
        ));
        assert!(!registry.root().join("com.example.symlinkentry").exists());
        assert!(registry.list().unwrap().is_empty());
        assert!(!registry.metadata_path().exists());
    } else {
        eprintln!("skipping symlinked entry test: cannot create file symlinks on this system");
    }

    // A symlinked source manifest is refused even if it points at a valid one.
    let manifest_target = temp.path().join("plugin.json.target");
    fs::write(
        &manifest_target,
        manifest_value("com.example.symlinkmanifest", &["log"]).to_string(),
    )
    .unwrap();
    let manifest_dir = temp.path().join("symlink-manifest");
    fs::create_dir_all(&manifest_dir).unwrap();
    fs::write(
        manifest_dir.join("plugin.wasm"),
        wat::parse_str(GREETER_WAT).unwrap(),
    )
    .unwrap();
    let outside_manifest_dir = temp.path().join("outside-manifest-dir");
    fs::create_dir_all(&outside_manifest_dir).unwrap();
    if try_symlink_file(&manifest_target, &manifest_dir.join("plugin.json"))
        || try_link_dir(&outside_manifest_dir, &manifest_dir.join("plugin.json"))
    {
        assert!(matches!(
            registry.install_from_source(&manifest_dir, &lenient),
            Err(PluginError::InvalidInstallSource(_))
        ));
        assert!(!registry.root().join("com.example.symlinkmanifest").exists());
    } else {
        eprintln!("skipping symlinked manifest test: cannot create file symlinks on this system");
    }
}

#[test]
fn registry_operations_refuse_symlink_escapes_and_unsafe_ids() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let mut registry = PluginRegistry::open(&root).unwrap();

    // An outside plugin directory that a symlink at <registry>/evil points to.
    let outside = temp.path().join("outside-evil");
    write_plugin(&outside, &manifest_value("evil", &["log"]), GREETER_WAT);
    let source = write_plugin(
        &temp.path().join("evil-source"),
        &manifest_value("evil", &["log"]),
        GREETER_WAT,
    );
    if try_link_dir(&outside, &registry.root().join("evil")) {
        // Install refuses to write through the symlink, even with replace.
        let lenient = InstallOptions {
            allow_unsigned: true,
            replace: true,
            ..InstallOptions::default()
        };
        assert!(matches!(
            registry.install_from_source(&source, &lenient),
            Err(PluginError::RegistryPathEscape(_))
        ));
        // Scan reports the symlink and never lists the outside plugin.
        let listing = registry.scan().unwrap();
        assert!(listing.plugins.is_empty());
        assert!(
            listing
                .issues
                .iter()
                .any(|issue| issue.message.contains("symlink")),
            "expected a symlink issue, got {:?}",
            listing.issues
        );
        // Remove and enable/disable refuse to follow it.
        assert!(matches!(
            registry.remove("evil"),
            Err(PluginError::RegistryPathEscape(_))
        ));
        assert!(matches!(
            registry.set_enabled("evil", true),
            Err(PluginError::RegistryPathEscape(_))
        ));
        assert!(registry.get("evil").is_err());
        // The outside plugin was never touched and no metadata was written.
        assert!(outside.join("plugin.json").is_file());
        assert!(outside.join("plugin.wasm").is_file());
        assert!(!registry.metadata_path().exists());
    } else {
        eprintln!("skipping registry symlink test: cannot create directory symlinks");
    }

    // Path-like and reserved ids never escape the registry directory.
    let outside_other = temp.path().join("outside-other");
    write_plugin(
        &outside_other,
        &manifest_value("other", &["log"]),
        GREETER_WAT,
    );
    for bad_id in [
        "../outside-other",
        "..",
        "a/b",
        "a\\b",
        "",
        "con",
        "CON",
        "nul.example",
        "com1",
        "has space",
    ] {
        assert!(
            matches!(
                registry.remove(bad_id),
                Err(PluginError::InvalidManifest { field: "id", .. })
            ),
            "remove({bad_id:?}) must reject the id"
        );
        assert!(
            matches!(
                registry.set_enabled(bad_id, true),
                Err(PluginError::InvalidManifest { field: "id", .. })
            ),
            "set_enabled({bad_id:?}) must reject the id"
        );
        assert!(
            matches!(
                registry.get(bad_id),
                Err(PluginError::InvalidManifest { field: "id", .. })
            ),
            "get({bad_id:?}) must reject the id"
        );
    }
    assert!(outside_other.join("plugin.json").is_file());

    // A source plugin whose manifest id is a Windows device name is refused.
    let reserved_source = write_plugin(
        &temp.path().join("reserved-source"),
        &manifest_value("con", &["log"]),
        GREETER_WAT,
    );
    let lenient = InstallOptions {
        allow_unsigned: true,
        ..InstallOptions::default()
    };
    assert!(matches!(
        registry.install_from_source(&reserved_source, &lenient),
        Err(PluginError::InvalidManifest { field: "id", .. })
    ));
    assert!(!registry.root().join("con").exists());
}

#[test]
fn scan_reports_unmanaged_or_corrupt_directories() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    // A valid plugin whose manifest id does not match its directory name.
    let misplaced_dir = root.join("com.example.claimed");
    write_plugin(
        &misplaced_dir,
        &manifest_value("com.example.actual", &["log"]),
        GREETER_WAT,
    );
    // A hidden staging leftover (what a crashed install could leave) is ignored.
    write_plugin(
        &root.join(".staging-leftover"),
        &manifest_value("com.example.leftover", &["log"]),
        GREETER_WAT,
    );
    // A directory with a broken manifest.
    let broken_dir = root.join("com.example.broken");
    fs::create_dir_all(&broken_dir).unwrap();
    fs::write(broken_dir.join("plugin.json"), "{}").unwrap();
    // A directory without a manifest is ignored, not an issue.
    fs::create_dir_all(root.join("not-a-plugin")).unwrap();

    let listing = registry.scan().unwrap();
    assert!(listing.plugins.is_empty(), "{:?}", listing.plugins);
    let messages = listing
        .issues
        .iter()
        .map(|issue| issue.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        messages.contains("does not match registry directory `com.example.claimed`"),
        "{messages}"
    );
    assert!(messages.contains("com.example.broken"), "{messages}");
    assert!(
        !messages.contains("leftover"),
        "hidden staging directories must be ignored: {messages}"
    );
    assert!(
        !messages.contains("not-a-plugin"),
        "directories without a manifest must be ignored: {messages}"
    );
    assert!(registry.list().unwrap().is_empty());

    // Operations on a mismatched directory refuse to guess which id is right.
    assert!(matches!(
        registry.set_enabled("com.example.claimed", true),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(matches!(
        registry.remove("com.example.claimed"),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(misplaced_dir.join("plugin.json").is_file());

    // A directory with no manifest reads as "not installed".
    assert!(matches!(
        registry.set_enabled("not-a-plugin", true),
        Err(PluginError::PluginNotInstalled(_))
    ));

    // Invalid directories are skipped when opening a host; they never block
    // or get loaded as plugins.
    let host = registry.open_host(host_config(&[])).unwrap();
    assert!(host.list_plugins().is_empty());
    drop(host);

    // Installing an id whose registry directory holds a different plugin is
    // refused, even with replace: unrelated data is never clobbered.
    let source = write_plugin(
        &temp.path().join("claimed-source"),
        &signed_manifest_value("com.example.claimed", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    let mut replace_options = options(&key);
    replace_options.replace = true;
    assert!(matches!(
        registry.install_from_source(&source, &replace_options),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(misplaced_dir.join("plugin.json").is_file());

    // A corrupted directory with the target id is also never replaced.
    let corrupt_source = write_plugin(
        &temp.path().join("corrupt-source"),
        &signed_manifest_value("com.example.broken", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    assert!(matches!(
        registry.install_from_source(&corrupt_source, &replace_options),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(broken_dir.join("plugin.json").is_file());
}

#[test]
fn open_host_loads_only_enabled_plugins() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let mut registry = PluginRegistry::open(&root).unwrap();

    let enabled_source = write_plugin(
        &temp.path().join("enabled"),
        &signed_manifest_value("com.example.enabled", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    let disabled_source = write_plugin(
        &temp.path().join("disabled"),
        &signed_manifest_value("com.example.disabled", &["log"], "1.0.0", &key),
        ECHO_WAT,
    );
    registry
        .install_from_source(&enabled_source, &options(&key))
        .unwrap();
    registry
        .install_from_source(&disabled_source, &options(&key))
        .unwrap();
    registry.set_enabled("com.example.enabled", true).unwrap();

    let mut host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    let loaded: Vec<String> = host
        .list_plugins()
        .iter()
        .map(|info| info.id().to_owned())
        .collect();
    assert_eq!(loaded, vec!["com.example.enabled".to_owned()]);
    assert!(host.execute("com.example.enabled", &json!({})).is_ok());
    assert!(matches!(
        host.execute("com.example.disabled", &json!({})),
        Err(PluginError::PluginNotFound(_))
    ));

    // Enabling a plugin later and calling load_enabled_into adds only the new
    // one; already-loaded ids are skipped.
    registry.set_enabled("com.example.disabled", true).unwrap();
    let added = registry.load_enabled_into(&mut host).unwrap();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].id(), "com.example.disabled");
    assert!(registry.load_enabled_into(&mut host).unwrap().is_empty());
    assert!(host.is_loaded("com.example.disabled"));
    assert!(host.execute("com.example.disabled", &json!({})).is_ok());
}

#[test]
fn enable_state_persists_across_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("registry");
    let key = key();
    let source = write_plugin(
        &temp.path().join("persist-source"),
        &signed_manifest_value("com.example.persist", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );

    {
        let mut registry = PluginRegistry::open(&root).unwrap();
        registry
            .install_from_source(&source, &options(&key))
            .unwrap();
        assert!(
            registry
                .set_enabled("com.example.persist", true)
                .unwrap()
                .enabled
        );
    }

    // A new handle (as after an app restart) sees the persisted state.
    let reopened = PluginRegistry::open(&root).unwrap();
    let listed = reopened.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].enabled);
    let meta = metadata_json(reopened.root());
    assert_eq!(meta["schema_version"], json!(REGISTRY_SCHEMA_VERSION));
    assert_eq!(
        meta["plugins"]["com.example.persist"]["enabled"],
        json!(true)
    );
    drop(reopened);

    // Toggle off in another handle and reopen again; toggling twice also
    // exercises the atomic replace of an existing metadata file.
    {
        let mut registry = PluginRegistry::open(&root).unwrap();
        assert!(
            !registry
                .set_enabled("com.example.persist", false)
                .unwrap()
                .enabled
        );
        assert!(
            !registry
                .set_enabled("com.example.persist", false)
                .unwrap()
                .enabled
        );
    }
    let reopened = PluginRegistry::open(&root).unwrap();
    assert!(!reopened.list().unwrap()[0].enabled);
    let host = reopened
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    assert!(!host.is_loaded("com.example.persist"));
    drop(host);
    assert!(hidden_leftovers(reopened.root()).is_empty());
}

#[test]
fn registry_metadata_is_versioned_and_strict() {
    let temp = tempfile::tempdir().unwrap();
    let key = key();

    // Future schema version.
    let future = temp.path().join("future");
    fs::create_dir_all(&future).unwrap();
    fs::write(
        future.join(REGISTRY_FILE_NAME),
        json!({"schema_version": 99, "plugins": {}}).to_string(),
    )
    .unwrap();
    assert!(matches!(
        PluginRegistry::open(&future),
        Err(PluginError::UnsupportedRegistryVersion { found: 99, supported })
            if supported == REGISTRY_SCHEMA_VERSION
    ));

    // Corrupt JSON.
    let corrupt = temp.path().join("corrupt");
    fs::create_dir_all(&corrupt).unwrap();
    fs::write(corrupt.join(REGISTRY_FILE_NAME), "{ not json").unwrap();
    assert!(matches!(
        PluginRegistry::open(&corrupt),
        Err(PluginError::InvalidRegistryState(_))
    ));

    // Unknown fields, missing version, bad ids and bad state are rejected.
    let cases = [
        (
            "unknown-field",
            json!({"schema_version": 1, "plugins": {}, "surprise": true}),
        ),
        ("missing-version", json!({"plugins": {}})),
        (
            "bad-id",
            json!({"schema_version": 1, "plugins": {"../escape": {"enabled": true}}}),
        ),
        (
            "bad-state",
            json!({"schema_version": 1, "plugins": {"com.example.x": {"enabled": "yes"}}}),
        ),
    ];
    for (name, content) in cases {
        let dir = temp.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(REGISTRY_FILE_NAME), content.to_string()).unwrap();
        assert!(
            matches!(
                PluginRegistry::open(&dir),
                Err(PluginError::InvalidRegistryState(_))
            ),
            "{name} metadata must be rejected"
        );
    }

    // A metadata file that becomes corrupt after open blocks every operation
    // (fail-closed) without touching installed plugin files.
    let root = temp.path().join("blocked");
    let mut registry = PluginRegistry::open(&root).unwrap();
    let source = write_plugin(
        &temp.path().join("source"),
        &signed_manifest_value("com.example.blocked", &["log"], "1.0.0", &key),
        GREETER_WAT,
    );
    registry
        .install_from_source(&source, &options(&key))
        .unwrap();
    fs::write(registry.metadata_path(), "{ not json").unwrap();
    assert!(matches!(
        registry.list(),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(matches!(
        registry.scan(),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(matches!(
        registry.set_enabled("com.example.blocked", true),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(matches!(
        registry.install_from_source(&source, &options(&key)),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(matches!(
        registry.remove("com.example.blocked"),
        Err(PluginError::InvalidRegistryState(_))
    ));
    assert!(registry
        .root()
        .join("com.example.blocked")
        .join("plugin.json")
        .is_file());
}

#[test]
fn install_supports_nested_entry_and_copies_only_manifest_and_entry() {
    let temp = tempfile::tempdir().unwrap();
    let key = key();
    let mut registry = PluginRegistry::open(temp.path().join("registry")).unwrap();

    let source = temp.path().join("nested-source");
    fs::create_dir_all(source.join("bin")).unwrap();
    let mut manifest = manifest_value("com.example.nested", &["log"]);
    manifest["entry"] = json!("bin/plugin.wasm");
    manifest["version"] = json!("1.0.0");
    let manifest = signed(&manifest, &key);
    fs::write(
        source.join("bin/plugin.wasm"),
        wat::parse_str(GREETER_WAT).unwrap(),
    )
    .unwrap();
    fs::write(
        source.join("plugin.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    // Files that are not the manifest or the entry must not be installed.
    fs::write(source.join("notes.txt"), "not part of the plugin").unwrap();
    fs::write(source.join("bin/extra.txt"), "also not part").unwrap();

    let installed = registry
        .install_from_source(&source, &options(&key))
        .unwrap();
    assert_eq!(
        installed.entry_path().unwrap(),
        installed.dir.join("bin").join("plugin.wasm")
    );
    assert_eq!(
        relative_files(&installed.dir),
        vec!["bin/plugin.wasm".to_owned(), "plugin.json".to_owned()]
    );

    registry.set_enabled("com.example.nested", true).unwrap();
    let host = registry
        .open_host(trusted_host_config(KEY_ID, &key, &[Capability::Log]))
        .unwrap();
    let result = host.execute("com.example.nested", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
}
