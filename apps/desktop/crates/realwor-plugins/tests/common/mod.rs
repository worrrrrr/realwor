#![allow(dead_code)]

//! Shared helpers for the plugin integration tests.
//!
//! All WAT fixtures are assembled with the `wat` crate (the same text-format
//! encoder Wasmtime uses) and written to disk as real `.wasm` binaries, then
//! loaded through the public `PluginHost` API.

use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use realwor_plugins::{Capability, HostConfig, LogEntry, LogLevel, Manifest, PluginInfo};
use serde_json::{json, Value};

pub const GREETER_WAT: &str = include_str!("../wat/greeter.wat");
pub const ECHO_WAT: &str = include_str!("../wat/echo.wat");
pub const READER_WAT: &str = include_str!("../wat/reader.wat");
pub const ESCAPE_READER_WAT: &str = include_str!("../wat/escape_reader.wat");
pub const ABSOLUTE_READER_WAT: &str = include_str!("../wat/absolute_reader.wat");
pub const SPIN_WAT: &str = include_str!("../wat/spin.wat");
pub const TRAP_WAT: &str = include_str!("../wat/trap.wat");
pub const BAD_JSON_WAT: &str = include_str!("../wat/bad_json.wat");
pub const HUGE_OUTPUT_WAT: &str = include_str!("../wat/huge_output.wat");
pub const SPAM_WAT: &str = include_str!("../wat/spam.wat");
pub const GROW_WAT: &str = include_str!("../wat/grow.wat");

/// Unsigned manifest value with a `.wasm` entry named `plugin.wasm`.
pub fn manifest_value(id: &str, capabilities: &[&str]) -> Value {
    json!({
        "id": id,
        "name": "Test Plugin",
        "version": "1.0.0",
        "description": "integration test plugin",
        "entry": "plugin.wasm",
        "capabilities": capabilities,
    })
}

/// Write `plugin.wasm` (assembled from WAT) and `plugin.json` into `dir`.
pub fn write_plugin(dir: &Path, manifest: &Value, wat_source: &str) -> PathBuf {
    let wasm = wat::parse_str(wat_source).expect("WAT fixture must assemble");
    write_raw_plugin(dir, manifest, &wasm)
}

/// Write arbitrary entry bytes and a manifest into `dir`.
pub fn write_raw_plugin(dir: &Path, manifest: &Value, wasm_bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(dir).expect("create plugin dir");
    fs::write(dir.join("plugin.wasm"), wasm_bytes).expect("write plugin.wasm");
    fs::write(
        dir.join("plugin.json"),
        serde_json::to_string_pretty(manifest).expect("serialize manifest"),
    )
    .expect("write plugin.json");
    dir.to_path_buf()
}

/// Create a plugin directory under `root` and write a WAT plugin there.
pub fn write_plugin_at(root: &Path, dir_name: &str, manifest: &Value, wat_source: &str) -> PathBuf {
    write_plugin(&root.join(dir_name), manifest, wat_source)
}

/// Deterministic Ed25519 signing key derived from a single-byte seed.
pub fn test_signing_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

/// Hex-encoded verifying key for the given signing key.
pub fn verifying_key_hex(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

/// Sign an (unsigned) manifest value with `key_id`/`key`, returning the
/// manifest JSON including the `signature` object.
pub fn signed_manifest(manifest: &Value, key_id: &str, key: &SigningKey) -> Value {
    let mut parsed =
        Manifest::from_json(&manifest.to_string()).expect("test manifest must validate");
    parsed.sign(key_id, key).expect("signing test manifest");
    serde_json::to_value(&parsed).expect("serialize signed manifest")
}

/// Host config that accepts unsigned plugins and grants the given
/// capabilities.
pub fn host_config(granted: &[Capability]) -> HostConfig {
    HostConfig {
        allow_unsigned: true,
        granted_capabilities: granted.to_vec(),
        ..HostConfig::default()
    }
}

/// Host config that requires signatures and trusts one key.
pub fn trusted_host_config(key_id: &str, key: &SigningKey, granted: &[Capability]) -> HostConfig {
    let mut config = HostConfig {
        granted_capabilities: granted.to_vec(),
        ..HostConfig::default()
    };
    config
        .trusted_keys
        .insert_hex(key_id, &verifying_key_hex(key))
        .expect("valid test verifying key");
    config
}

pub fn log_message(info: &PluginInfo) -> String {
    format!(
        "plugin {} effective capabilities {:?}",
        info.id(),
        info.effective_capabilities
    )
}

pub fn assert_log(logs: &[LogEntry], level: LogLevel, message: &str) {
    assert!(
        logs.iter()
            .any(|entry| entry.level == level && entry.message == message),
        "expected log {level:?} `{message}`, got {logs:?}"
    );
}
