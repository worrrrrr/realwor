//! # realwor-plugins
//!
//! WASM plugin host and capability-gated API for Realwor Desktop.
//!
//! This crate is the foundation of the desktop plugin system: it validates
//! plugin manifests, verifies optional Ed25519 signatures, discovers plugins in
//! a directory, compiles/instantiates core WebAssembly modules with
//! [Wasmtime](https://wasmtime.dev), and runs their entrypoint inside a
//! sandbox whose only host surface is a small, explicitly granted capability
//! API.
//!
//! ## Security model
//!
//! * **Deny by default.** A plugin receives only the capabilities that are
//!   both declared in `plugin.json` and granted by the host. Calling a host
//!   function without the effective capability fails the whole execution with
//!   [`PluginError::CapabilityDenied`].
//! * **No ambient authority.** WASI, networking, clocks and direct filesystem
//!   access are not linked into plugin instances. Core Wasm plugins may import
//!   only `realwor.log` and `realwor.read_file`; component-model plugins may
//!   import only the `realwor:plugin/host` interface (`log` and `read-file`).
//!   Any other import is rejected at load time with
//!   [`PluginError::UnsupportedImport`].
//! * **Signatures are fail-closed.** Signed manifests are verified with
//!   Ed25519 (`ed25519-dalek`, pure Rust) against the host trust store. By
//!   default the host also rejects unsigned plugins; set
//!   [`HostConfig::allow_unsigned`] to opt in to them during development.
//!   Invalid signatures are never ignored.
//! * **Resource limits.** Every execution gets a fuel budget (CPU), a guest
//!   memory cap, a wall-clock timeout (epoch interruption), bounded log
//!   retention and bounded input/output/file-read sizes. See [`Limits`].
//! * **Path containment.** The manifest `entry` must be a relative `.wasm`
//!   path; the manifest id is filename-safe; entry resolution canonicalizes
//!   both the plugin directory and the entry and rejects symlink escapes.
//!   `read_file` paths are relative, canonicalized and must stay under the
//!   configured workspace root.
//! * **Isolation per call.** Each [`PluginHost::execute`] creates a fresh
//!   store and instance, so no state survives between calls and unloading
//!   drops the compiled module.
//!
//! ## Plugin layout
//!
//! ```text
//! plugins/
//!   hello/
//!     plugin.json
//!     hello.wasm
//! ```
//!
//! `plugin.json` (unknown fields are rejected; see [`Manifest`]):
//!
//! ```json
//! {
//!   "id": "com.example.hello",
//!   "name": "Hello",
//!   "version": "1.0.0",
//!   "description": "Minimal Realwor plugin",
//!   "entry": "hello.wasm",
//!   "capabilities": ["log"],
//!   "signature": {
//!     "algorithm": "ed25519",
//!     "key_id": "example-dev",
//!     "signature": "<128 hex characters>"
//!   }
//! }
//! ```
//!
//! `signature` is optional. The signature covers the canonical bytes of the
//! unsigned fields ([`Manifest::signing_bytes`]), not the raw file, and is
//! verified only when `key_id` names a key in [`HostConfig::trusted_keys`].
//!
//! ## Plugin registry
//!
//! [`PluginRegistry`] adds the install/management layer an app needs. It is
//! pure Rust and has no UI integration yet:
//!
//! ```text
//! registry/
//!   registry.json          <- versioned enabled/disabled state (atomic writes)
//!   com.example.hello/
//!     plugin.json          <- copied verbatim from the source
//!     hello.wasm           <- copied entry module
//! ```
//!
//! [`PluginRegistry::install_from_source`] applies the same manifest and
//! signature policy as [`PluginHost::load_plugin`] (via
//! [`InstallOptions`]), validates and confines the entry path, copies only
//! `plugin.json` and the entry into a hidden staging directory, and renames it
//! into place before updating the metadata file. Existing installs are only
//! replaced with [`InstallOptions::replace`]; adding capabilities in a
//! replacement additionally requires
//! [`InstallOptions::allow_capability_escalation`]. New plugins start
//! disabled unless [`InstallOptions::enable_on_install`] is set.
//!
//! [`PluginRegistry::set_enabled`] persists the enabled flag in `registry.json`
//! (schema version [`REGISTRY_SCHEMA_VERSION`]), [`PluginRegistry::list`] /
//! [`PluginRegistry::scan`] report installed plugins, [`PluginRegistry::remove`]
//! uninstalls one, and [`PluginRegistry::open_host`] creates a [`PluginHost`]
//! containing only the enabled plugins. Disabled plugins are skipped by
//! `open_host`; the low-level [`discover_plugins`] function, given the registry
//! root directly, still reports every valid plugin directory. See the
//! [`registry`] module for the full safety properties and limitations.
//!
//! ## Host ABI
//!
//! Two binary formats are hosted, detected from the entry file's header, and
//! both use the same manifest, entry, signature policy and limits:
//!
//! * **Core WebAssembly modules** (not WASI programs): the host imports under
//!   module `realwor` are `log` and `read_file`; the guest must export
//!   `memory`, `realwor_alloc(i32) -> i32` and `realwor_run(i32, i32) -> i64`.
//!   Input is JSON; the returned `i64` packs `(length << 32) | pointer` to a
//!   JSON output in guest memory. The complete ABI, import/export signatures
//!   and `read_file` return codes are documented on the [`host`] module.
//! * **WebAssembly components** implementing `world plugin` from
//!   `wit/realwor-plugin.wit`: the host imports are the interface
//!   `realwor:plugin/host@0.1.0` (`log(level: u8, message: string)` and
//!   `read-file(path: string) -> result<string, string>`) and the component
//!   must export `run(input: string) -> result<string, string>`. `run` receives
//!   the JSON input as a string; `ok(text)` must contain a JSON output
//!   document and `err(message)` becomes [`PluginError::GuestError`]. The
//!   capability rules, workspace confinement, log limits, fuel, epoch timeout
//!   and memory cap are identical to the core path; see the [`host`] module
//!   for details.
//!
//! ## Example
//!
//! ```no_run
//! use std::path::Path;
//! use realwor_plugins::{Capability, HostConfig, PluginHost};
//! use serde_json::json;
//!
//! # fn main() -> Result<(), realwor_plugins::PluginError> {
//! let mut config = HostConfig::default();
//! config.allow_unsigned = true; // dev mode; prefer signatures in production
//! config.granted_capabilities = vec![Capability::Log];
//!
//! let mut host = PluginHost::new(config)?;
//! let report = host.discover(Path::new("plugins"))?;
//! for plugin in &report.plugins {
//!     host.load_plugin(&plugin.dir)?;
//! }
//! let result = host.execute("com.example.hello", &json!({ "name": "Realwor" }))?;
//! println!("output: {}", result.output);
//! println!("fuel used: {}", result.fuel_consumed);
//! for log in &result.logs {
//!     println!("[{:?}] {}", log.level, log.message);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Limitations
//!
//! * **No WASI, networking, or clock** in either ABI. Component plugins are
//!   typed with WIT (`wit/realwor-plugin.wit`) and can only call the two
//!   capability-gated host functions. The component-model feature of Wasmtime
//!   is enabled, which adds Wasmtime's WIT parser, component encoder and
//!   bindgen macro dependencies and increases cold build time; the async,
//!   component-model-async, GC, pooling allocator, cache and profiling
//!   features remain disabled.
//! * **Same limits for both ABIs, with one nuance.** A component's `ok` string
//!   is lifted into host memory before its length is checked against
//!   `Limits::max_output_bytes`; the component's linear memory is still capped
//!   by `Limits::max_memory_bytes`, so the transient allocation is bounded by
//!   that cap. Core output is length-checked in guest memory first.
//! * **No legacy component-model features.** Only synchronous functions,
//!   `string` and `result` (the world's types) are used. Resources, async,
//!   streams/futures and GC types are not exposed by the host world.
//! * **No async or threads.** Plugin calls are synchronous and
//!   single-threaded. Plugins cannot spawn threads (the `threads` feature is
//!   off), use WASI, or access the network or clock.
//! * **Per-call instances.** A plugin cannot keep in-memory state between
//!   `execute` calls. Persistent storage would need a future host capability.
//! * **Wall-clock timeouts are approximate.** They use epoch interruption with
//!   a ticker thread at [`Limits::epoch_tick`] resolution and can fire up to
//!   one tick early. Fuel is the deterministic primary limit.
//! * **Guest CPU isolation is in-process.** The sandbox is Wasmtime's, not OS
//!   process isolation; a Wasmtime or host-import bug is in scope for the
//!   threat model. Host callbacks only read/write guest memory within bounds.
//! * **`read_file` follows a TOCTOU window** between canonicalization and
//!   opening (the host process itself is trusted; plugins cannot create
//!   symlinks through the API). `read_file` rejects `..`, absolute paths,
//!   backslashes, `:` and symlink escapes.
//! * **Signature trust is only as good as the host's key list.** There is no
//!   revocation, transparency log, or key rotation mechanism; key distribution
//!   is the embedder's responsibility.
//! * **No UI integration.** The registry/installer is a pure-Rust backend;
//!   wiring it into the desktop UI is a follow-up. It copies only `plugin.json`
//!   and the entry module, has no cross-process lock and does not clean up
//!   hidden `.staging-*`/`.backup-*`/`.trash-*` leftovers from a crash.

#![forbid(unsafe_code)]

pub mod discovery;
pub mod error;
pub mod host;
pub mod manifest;
pub mod registry;
pub mod signature;

pub use discovery::{discover_plugins, DiscoveredPlugin, DiscoveryIssue, DiscoveryReport};
pub use error::PluginError;
pub use host::{
    ExecutionResult, HostConfig, Limits, LogEntry, LogLevel, PluginHost, PluginInfo,
    DEFAULT_EPOCH_TICK, DEFAULT_FUEL, DEFAULT_MAX_INPUT_BYTES, DEFAULT_MAX_LOG_BYTES,
    DEFAULT_MAX_LOG_ENTRIES, DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_MODULE_BYTES,
    DEFAULT_MAX_OUTPUT_BYTES, DEFAULT_MAX_WORKSPACE_READ_BYTES, DEFAULT_TIMEOUT,
    READ_BUFFER_TOO_SMALL, READ_INVALID_PATH, READ_IO_ERROR, READ_TOO_LARGE,
};
pub use manifest::{
    Capability, Manifest, MANIFEST_FILE_NAME, MAX_DESCRIPTION_LEN, MAX_ENTRY_LEN, MAX_ID_LEN,
    MAX_NAME_LEN, SIGNATURE_ALGORITHM,
};
pub use registry::{
    InstallOptions, InstalledPlugin, PluginRegistry, RegistryIssue, RegistryListing,
    MAX_MANIFEST_BYTES, REGISTRY_FILE_NAME, REGISTRY_SCHEMA_VERSION,
};
pub use signature::{sign_manifest, verify_manifest_signature, Signature, TrustedKeys};
