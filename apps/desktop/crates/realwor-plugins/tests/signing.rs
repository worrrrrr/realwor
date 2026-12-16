//! Ed25519 manifest signature tests: unit-level verification and end-to-end
//! loading through `PluginHost`.

mod common;

use std::fs;

use common::{
    host_config, manifest_value, signed_manifest, test_signing_key, trusted_host_config,
    verifying_key_hex, write_plugin, GREETER_WAT,
};
use ed25519_dalek::SigningKey;
use realwor_plugins::{Capability, Manifest, PluginError, PluginHost, TrustedKeys};
use serde_json::{json, Value};

const KEY_ID: &str = "test-key";

fn key() -> SigningKey {
    test_signing_key(1)
}

fn trust(key: &SigningKey) -> TrustedKeys {
    let mut keys = TrustedKeys::new();
    keys.insert_hex(KEY_ID, &verifying_key_hex(key)).unwrap();
    keys
}

fn parse(value: &Value) -> Manifest {
    Manifest::from_json(&value.to_string()).expect("manifest must parse and validate")
}

fn signed(manifest: &Value, key: &SigningKey) -> Value {
    signed_manifest(manifest, KEY_ID, key)
}

#[test]
fn signed_manifest_verifies_with_trusted_key() {
    let signing_key = key();
    let manifest = parse(&signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    ));
    assert!(manifest.signature.is_some());
    manifest.verify_signature(&trust(&signing_key)).unwrap();
}

#[test]
fn unsigned_manifest_has_no_signature() {
    let manifest = parse(&manifest_value("com.example.unsigned", &["log"]));
    assert!(matches!(
        manifest.verify_signature(&trust(&key())),
        Err(PluginError::MissingSignature(_))
    ));
}

#[test]
fn tampering_any_signed_field_invalidates_the_signature() {
    let signing_key = key();
    let original = signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    );
    let keys = trust(&signing_key);

    let mutations: Vec<(&str, Value)> = vec![
        ("id", json!("com.example.other")),
        ("name", json!("Tampered Name")),
        ("version", json!("2.0.0")),
        ("description", json!("tampered")),
        ("entry", json!("other.wasm")),
        ("capabilities", json!(["log", "workspace.read"])),
    ];
    for (field, value) in mutations {
        let mut tampered = original.clone();
        tampered[field] = value;
        let manifest = parse(&tampered);
        assert!(
            matches!(
                manifest.verify_signature(&keys),
                Err(PluginError::InvalidSignature(_))
            ),
            "tampering `{field}` must invalidate the signature, got {:?}",
            manifest.verify_signature(&keys)
        );
    }
}

#[test]
fn signer_with_another_key_is_rejected() {
    let signing_key = key();
    let other_key = test_signing_key(2);
    let manifest = parse(&signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    ));
    let mut keys = TrustedKeys::new();
    // Same key id, different public key.
    keys.insert_hex(KEY_ID, &verifying_key_hex(&other_key))
        .unwrap();
    assert!(matches!(
        manifest.verify_signature(&keys),
        Err(PluginError::InvalidSignature(_))
    ));
}

#[test]
fn unknown_key_id_is_rejected() {
    let signing_key = key();
    let manifest = parse(&signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    ));
    let mut keys = TrustedKeys::new();
    keys.insert_hex("some-other-key", &verifying_key_hex(&signing_key))
        .unwrap();
    assert!(matches!(
        manifest.verify_signature(&keys),
        Err(PluginError::UnknownSigningKey(id)) if id == KEY_ID
    ));
    assert!(matches!(
        manifest.verify_signature(&TrustedKeys::new()),
        Err(PluginError::UnknownSigningKey(_))
    ));
}

#[test]
fn unsupported_algorithm_is_rejected_even_with_a_trusted_key() {
    let signing_key = key();
    let mut value = signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    );
    value["signature"]["algorithm"] = json!("rsa-pss");
    let manifest = parse(&value);
    assert!(matches!(
        manifest.verify_signature(&trust(&signing_key)),
        Err(PluginError::UnsupportedSignatureAlgorithm(algorithm)) if algorithm == "rsa-pss"
    ));
}

#[test]
fn malformed_signatures_are_rejected() {
    let signing_key = key();
    let original = signed(
        &manifest_value("com.example.signed", &["log"]),
        &signing_key,
    );
    let keys = trust(&signing_key);

    for bad in ["zz".to_owned(), "abcd".to_owned(), "ab".repeat(32)] {
        let mut value = original.clone();
        value["signature"]["signature"] = json!(bad);
        let manifest = parse(&value);
        assert!(
            matches!(
                manifest.verify_signature(&keys),
                Err(PluginError::MalformedSignature(_))
            ),
            "signature `{bad}` must be malformed"
        );
    }

    // Structurally broken signature object.
    let mut missing_signature_field = original.clone();
    missing_signature_field["signature"]
        .as_object_mut()
        .unwrap()
        .remove("signature");
    assert!(matches!(
        Manifest::from_json(&missing_signature_field.to_string()),
        Err(PluginError::ManifestJson(_))
    ));
}

#[test]
fn signature_is_independent_of_capability_order() {
    let signing_key = key();
    let signed_value = signed(
        &manifest_value("com.example.signed", &["log", "workspace.read"]),
        &signing_key,
    );
    let mut reordered = signed_value.clone();
    reordered["capabilities"] = json!(["workspace.read", "log"]);
    let manifest = parse(&reordered);
    manifest.verify_signature(&trust(&signing_key)).unwrap();
}

#[test]
fn signature_covers_canonical_bytes_not_file_formatting_or_key_order() {
    let signing_key = key();
    let signed_value = signed(
        &manifest_value("com.example.signed", &["log", "workspace.read"]),
        &signing_key,
    );
    let signature = serde_json::to_string(&signed_value["signature"]).unwrap();

    // Different object key order, whitespace, and capability order.
    let raw = format!(
        r#"{{
            "signature": {signature},
            "capabilities": ["workspace.read", "log"],
            "entry": "plugin.wasm",
            "description": "integration test plugin",
            "version": "1.0.0",
            "name": "Test Plugin",
            "id": "com.example.signed"
        }}"#
    );
    let manifest = Manifest::from_json(&raw).expect("reformatted manifest parses");
    manifest.verify_signature(&trust(&signing_key)).unwrap();
}

#[test]
fn host_loads_signed_plugin_and_runs_it() {
    let signing_key = key();
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin(
        &temp.path().join("signed"),
        &signed(
            &manifest_value("com.example.signed", &["log"]),
            &signing_key,
        ),
        GREETER_WAT,
    );

    let mut host = PluginHost::new(trusted_host_config(
        KEY_ID,
        &signing_key,
        &[Capability::Log],
    ))
    .unwrap();
    let info = host.load_plugin(&dir).expect("signed plugin loads");
    assert!(info.is_signed());
    assert_eq!(info.effective_capabilities, vec![Capability::Log]);

    let result = host.execute("com.example.signed", &json!({})).unwrap();
    assert_eq!(result.output, json!({"ok": true}));
    assert_eq!(result.logs.len(), 1);
}

#[test]
fn host_rejects_unsigned_plugins_by_default() {
    let signing_key = key();
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin(
        &temp.path().join("unsigned"),
        &manifest_value("com.example.unsigned", &["log"]),
        GREETER_WAT,
    );

    // Default policy: signatures required (allow_unsigned == false).
    let mut host = PluginHost::new(trusted_host_config(
        KEY_ID,
        &signing_key,
        &[Capability::Log],
    ))
    .unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::MissingSignature(id)) if id == "com.example.unsigned"
    ));
    assert!(!host.is_loaded("com.example.unsigned"));

    // Explicit development opt-in accepts unsigned plugins.
    let mut dev_host = PluginHost::new(host_config(&[Capability::Log])).unwrap();
    dev_host.load_plugin(&dir).expect("unsigned plugin allowed");
    dev_host
        .execute("com.example.unsigned", &json!({}))
        .unwrap();
}

#[test]
fn host_rejects_tampered_signed_manifest_even_when_unsigned_is_allowed() {
    let signing_key = key();
    let temp = tempfile::tempdir().unwrap();
    let mut tampered = signed(
        &manifest_value("com.example.tampered", &["log"]),
        &signing_key,
    );
    tampered["name"] = json!("Tampered after signing");
    let dir = write_plugin(&temp.path().join("tampered"), &tampered, GREETER_WAT);

    let mut host = PluginHost::new(trusted_host_config(
        KEY_ID,
        &signing_key,
        &[Capability::Log],
    ))
    .unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::InvalidSignature(id)) if id == "com.example.tampered"
    ));

    // `allow_unsigned` must never downgrade a bad signature to "unsigned".
    let mut config = trusted_host_config(KEY_ID, &signing_key, &[Capability::Log]);
    config.allow_unsigned = true;
    let mut host = PluginHost::new(config).unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::InvalidSignature(_))
    ));
}

#[test]
fn host_rejects_plugin_signed_by_an_untrusted_key() {
    let trusted_key = key();
    let untrusted_key = test_signing_key(9);
    let temp = tempfile::tempdir().unwrap();
    // Signed by a key whose id is not in the host trust store at all.
    let dir = write_plugin(
        &temp.path().join("untrusted"),
        &signed_manifest(
            &manifest_value("com.example.untrusted", &["log"]),
            "attacker-key",
            &untrusted_key,
        ),
        GREETER_WAT,
    );

    let mut host = PluginHost::new(trusted_host_config(
        KEY_ID,
        &trusted_key,
        &[Capability::Log],
    ))
    .unwrap();
    assert!(matches!(
        host.load_plugin(&dir),
        Err(PluginError::UnknownSigningKey(id)) if id == "attacker-key"
    ));
}

#[test]
fn trusted_key_store_validates_key_ids_and_key_lengths() {
    let signing_key = key();
    let hex_key = verifying_key_hex(&signing_key);
    let mut keys = TrustedKeys::new();
    assert!(keys.insert_hex("", &hex_key).is_err());
    assert!(keys.insert_hex("has space", &hex_key).is_err());
    assert!(keys.insert_hex(KEY_ID, "not-hex").is_err());
    assert!(keys.insert_hex(KEY_ID, "abcd").is_err());
    assert!(keys.is_empty());
    keys.insert_hex(KEY_ID, &hex_key).unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys.key_ids().collect::<Vec<_>>(), vec![KEY_ID]);
    assert!(keys.get(KEY_ID).is_some());
    assert!(keys.remove(KEY_ID).is_some());
    assert!(keys.is_empty());
}

#[test]
fn signing_a_manifest_with_invalid_key_id_fails() {
    let key = key();
    let mut manifest = parse(&manifest_value("com.example.signed", &["log"]));
    assert!(matches!(
        manifest.sign("bad key id", &key),
        Err(PluginError::InvalidManifest {
            field: "signature.key_id",
            ..
        })
    ));
    assert!(manifest.signature.is_none());
}

#[test]
fn signed_manifest_round_trips_through_plugin_json_on_disk() {
    let signing_key = key();
    let temp = tempfile::tempdir().unwrap();
    let dir = write_plugin(
        &temp.path().join("roundtrip"),
        &signed(
            &manifest_value("com.example.roundtrip", &["log"]),
            &signing_key,
        ),
        GREETER_WAT,
    );
    let raw = fs::read_to_string(dir.join("plugin.json")).unwrap();
    let manifest = Manifest::from_json(&raw).unwrap();
    manifest.verify_signature(&trust(&signing_key)).unwrap();

    // Re-serializing and re-parsing preserves the signature.
    let round_tripped = Manifest::from_json(&serde_json::to_string(&manifest).unwrap()).unwrap();
    round_tripped
        .verify_signature(&trust(&signing_key))
        .unwrap();
}
