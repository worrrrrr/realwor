//! The plugin host: Wasmtime engine, capability-gated host imports, resource
//! limits and plugin execution.
//!
//! Two plugin binary formats are hosted, distinguished by their header:
//!
//! * **Core Wasm modules** use the custom ABI documented under
//!   [Host interface (core Wasm ABI)](#host-interface-core-wasm-abi).
//! * **WebAssembly components** implementing `world plugin` from
//!   `wit/realwor-plugin.wit` use the typed WIT ABI documented under
//!   [Host interface (component-model / WIT ABI)](#host-interface-component-model--wit-abi).
//!
//! WASI is not available in either case, so the only side effects a plugin can
//! have are through the host functions below, each guarded by a capability.
//!
//! # Host interface (core Wasm ABI)
//!
//! Core plugins are **core WebAssembly modules**. The only side effects are
//! through the host functions below, each guarded by a capability.
//!
//! Imports, all under module `realwor`:
//!
//! | import | signature | capability |
//! |---|---|---|
//! | `log` | `(level i32, ptr i32, len i32) -> ()` | `log` |
//! | `read_file` | `(path_ptr i32, path_len i32, out_ptr i32, out_cap i32) -> i32` | `workspace.read` |
//!
//! Exports:
//!
//! | export | signature | meaning |
//! |---|---|---|
//! | `memory` | memory | guest linear memory |
//! | `realwor_alloc` | `(size i32) -> (ptr i32)` | allocate `size` bytes in guest memory |
//! | `realwor_run` | `(input_ptr i32, input_len i32) -> (packed i64)` | run the plugin |
//!
//! The host writes the JSON-serialized input into `realwor_alloc(input_len)`
//! and calls `realwor_run`. The returned `i64` packs the result:
//! `pointer = packed as u32` and `length = (packed as u64) >> 32`. The host
//! copies `length` bytes from guest memory and parses them as JSON. A length
//! of zero is treated as JSON `null`.
//!
//! `log` levels are `0=error, 1=warn, 2=info, 3=debug, 4=trace`; values
//! outside `0..=4` are clamped. Messages must be UTF-8 (invalid sequences are
//! replaced). Logging is bounded by `Limits::max_log_entries` and
//! `Limits::max_log_bytes`; excess messages are dropped and
//! `ExecutionResult::logs_truncated` is set.
//!
//! `read_file` resolves `path` strictly inside the host's configured workspace
//! root. `path` must be relative, use `/` separators and contain no `..`,
//! `.`, drive prefixes or `:`; the resolved file is canonicalized and checked
//! to stay under the canonical root before it is opened. Return codes:
//!
//! | code | meaning |
//! |---|---|
//! | `>= 0` | bytes written to `out_ptr` |
//! | `-1` | invalid or escaping path (including symlink escape) |
//! | `-2` | file missing, not a regular file, or I/O error |
//! | `-3` | output buffer too small (or out of bounds) |
//! | `-4` | file is larger than `Limits::max_workspace_read_bytes` |
//!
//! Calling `log` or `read_file` without the effective capability fails the
//! whole execution with
//! [`PluginError::CapabilityDenied`](crate::PluginError::CapabilityDenied).
//! A plugin cannot receive more than the intersection of what its manifest
//! declares and what the host grants.
//!
//! # Host interface (component-model / WIT ABI)
//!
//! A plugin whose binary starts with the component version header (`\0asm`
//! followed by `0x0d 0x00 0x01 0x00`) is hosted as a WebAssembly component
//! targeting `world plugin` in `wit/realwor-plugin.wit`:
//!
//! ```wit
//! package realwor:plugin@0.1.0;
//!
//! interface host {
//!     log: func(level: u8, message: string);
//!     read-file: func(path: string) -> result<string, string>;
//! }
//!
//! world plugin {
//!     import host;
//!     export run: func(input: string) -> result<string, string>;
//! }
//! ```
//!
//! The host links the single interface `realwor:plugin/host@0.1.0` with the
//! same capability checks, log limits, workspace confinement and read-size
//! limit as the core ABI. A component with any other import is rejected at load
//! with [`PluginError::UnsupportedImport`]. The component must export `run`
//! with exactly `(input: string) -> result<string, string>`; a missing or
//! mistyped export is [`PluginError::InvalidAbi`].
//!
//! `run` receives the JSON-serialized input document as its `input` string. An
//! `ok(text)` result must be a JSON document: `text` is checked against
//! `Limits::max_output_bytes` and parsed exactly like core output (an empty
//! string means JSON `null`; invalid JSON is [`PluginError::InvalidOutput`]).
//! An `err(message)` result is reported as [`PluginError::GuestError`].
//! Capability denial inside a host import traps the call (it is not a catchable
//! WIT `err` value), so it maps to [`PluginError::CapabilityDenied`].
//!
//! Component plugins use the same manifest (`plugin.json`), `entry` field,
//! signature policy, module size limit and per-call fresh store as core
//! plugins. Fuel, epoch timeout and memory limits apply the same way; the
//! component's internal core modules and linear memories are subject to them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasmtime::component::{self, InstancePre};
use wasmtime::{
    Caller, Config, Engine, ExternType, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, Trap, ValType,
};

use crate::discovery::{discover_plugins, DiscoveryReport};
use crate::error::PluginError;
use crate::manifest::{Capability, Manifest};
use crate::signature::TrustedKeys;

/// `read_file` return code: invalid or escaping path.
pub const READ_INVALID_PATH: i32 = -1;
/// `read_file` return code: missing file, not a regular file, or I/O error.
pub const READ_IO_ERROR: i32 = -2;
/// `read_file` return code: output buffer too small or out of bounds.
pub const READ_BUFFER_TOO_SMALL: i32 = -3;
/// `read_file` return code: file exceeds the host read limit.
pub const READ_TOO_LARGE: i32 = -4;

const HOST_IMPORT_MODULE: &str = "realwor";
const READ_FILE_MAX_PATH_LEN: usize = 4096;
/// Import interface name linked into every component plugin. It matches
/// `interface host` in `wit/realwor-plugin.wit` for package `realwor:plugin`.
const HOST_COMPONENT_INTERFACE: &str = "realwor:plugin/host@0.1.0";
/// Import interface name without its version, used when validating imports so
/// that a component importing a differently-versioned copy is reported as an
/// unsupported import rather than a linker error.
const HOST_COMPONENT_INTERFACE_BASE: &str = "realwor:plugin/host";
/// Name of the component's required entrypoint export.
const COMPONENT_RUN_EXPORT: &str = "run";

/// Default fuel budget per execution.
pub const DEFAULT_FUEL: u64 = 10_000_000;
/// Default maximum guest memory size in bytes (64 MiB).
pub const DEFAULT_MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Default maximum plugin module size in bytes (16 MiB).
pub const DEFAULT_MAX_MODULE_BYTES: usize = 16 * 1024 * 1024;
/// Default maximum serialized input size in bytes (1 MiB).
pub const DEFAULT_MAX_INPUT_BYTES: usize = 1024 * 1024;
/// Default maximum output size in bytes (4 MiB).
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// Default maximum number of log entries kept per execution.
pub const DEFAULT_MAX_LOG_ENTRIES: usize = 1024;
/// Default maximum total bytes of log messages kept per execution.
pub const DEFAULT_MAX_LOG_BYTES: usize = 64 * 1024;
/// Default maximum size of a file returned by `read_file` in bytes (1 MiB).
pub const DEFAULT_MAX_WORKSPACE_READ_BYTES: usize = 1024 * 1024;
/// Default wall-clock timeout per execution.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// Default epoch tick (timeout resolution).
pub const DEFAULT_EPOCH_TICK: Duration = Duration::from_millis(10);

/// Resource and policy limits applied to every plugin execution.
///
/// Fuel and epoch deadlines are configured on the engine; a fresh store is
/// created per execution, so each call gets its own full budget. Changing
/// `fuel` or `timeout` after the host exists is not possible.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Fuel units available per execution. One unit is roughly one wasm
    /// instruction. Defaults to [`DEFAULT_FUEL`].
    pub fuel: u64,
    /// Maximum guest linear memory in bytes. Defaults to
    /// [`DEFAULT_MAX_MEMORY_BYTES`].
    pub max_memory_bytes: usize,
    /// Maximum compiled input module size in bytes. Defaults to
    /// [`DEFAULT_MAX_MODULE_BYTES`].
    pub max_module_bytes: usize,
    /// Maximum serialized JSON input size in bytes. Defaults to
    /// [`DEFAULT_MAX_INPUT_BYTES`].
    pub max_input_bytes: usize,
    /// Maximum guest output size in bytes. Defaults to
    /// [`DEFAULT_MAX_OUTPUT_BYTES`].
    pub max_output_bytes: usize,
    /// Maximum number of log entries retained per execution.
    pub max_log_entries: usize,
    /// Maximum total bytes of log messages retained per execution.
    pub max_log_bytes: usize,
    /// Maximum size of one file read through `read_file`.
    pub max_workspace_read_bytes: usize,
    /// Wall-clock timeout per execution, or `None` to disable epoch checks.
    ///
    /// Timeout resolution is `epoch_tick`; the deadline fires after
    /// `ceil(timeout / epoch_tick)` ticks, so the effective timeout can be up
    /// to one tick shorter than requested.
    pub timeout: Option<Duration>,
    /// Interval of the host epoch ticker thread. Clamped to at least 1 ms.
    /// Defaults to [`DEFAULT_EPOCH_TICK`].
    pub epoch_tick: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            fuel: DEFAULT_FUEL,
            max_memory_bytes: DEFAULT_MAX_MEMORY_BYTES,
            max_module_bytes: DEFAULT_MAX_MODULE_BYTES,
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_log_entries: DEFAULT_MAX_LOG_ENTRIES,
            max_log_bytes: DEFAULT_MAX_LOG_BYTES,
            max_workspace_read_bytes: DEFAULT_MAX_WORKSPACE_READ_BYTES,
            timeout: Some(DEFAULT_TIMEOUT),
            epoch_tick: DEFAULT_EPOCH_TICK,
        }
    }
}

/// Host configuration. The defaults are the secure ones: unsigned plugins are
/// rejected, no capabilities are granted and no workspace is exposed.
#[derive(Debug, Clone, Default)]
pub struct HostConfig {
    /// Accept manifests without a signature. Defaults to `false`.
    ///
    /// If a manifest *is* signed, its signature is always verified; enabling
    /// this flag never lets an invalid signature through.
    pub allow_unsigned: bool,
    /// Keys trusted for manifest signature verification.
    pub trusted_keys: TrustedKeys,
    /// Capabilities the host is willing to grant. A plugin receives only the
    /// capabilities that are both declared in its manifest and listed here.
    /// Defaults to empty (deny everything).
    pub granted_capabilities: Vec<Capability>,
    /// Root directory exposed to `read_file`. Must exist and be a directory
    /// when the host is created. Defaults to `None` (no workspace access).
    pub workspace_root: Option<PathBuf>,
    /// Resource limits for every execution.
    pub limits: Limits,
}

/// Log severity used by `realwor.log`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Level 0.
    Error,
    /// Level 1.
    Warn,
    /// Level 2.
    Info,
    /// Level 3.
    Debug,
    /// Level 4.
    Trace,
}

impl LogLevel {
    /// Map a numeric guest level to a level; `None` outside `0..=4`.
    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Error),
            1 => Some(Self::Warn),
            2 => Some(Self::Info),
            3 => Some(Self::Debug),
            4 => Some(Self::Trace),
            _ => None,
        }
    }

    /// Numeric value of the level (`0..=4`).
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Error => 0,
            Self::Warn => 1,
            Self::Info => 2,
            Self::Debug => 3,
            Self::Trace => 4,
        }
    }
}

/// One log record emitted by a plugin through `realwor.log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Severity claimed by the plugin.
    pub level: LogLevel,
    /// Message text (UTF-8, possibly truncated; never interpreted by the
    /// host).
    pub message: String,
}

/// Information about a loaded plugin.
#[derive(Debug, Clone)]
pub struct PluginInfo {
    /// The validated manifest, including declared capabilities and signature
    /// metadata.
    pub manifest: Manifest,
    /// Canonical plugin directory.
    pub plugin_dir: PathBuf,
    /// Canonical entry module path (inside `plugin_dir`).
    pub entry_path: PathBuf,
    /// Effective capabilities: manifest declaration ∩ host grant, sorted.
    pub effective_capabilities: Vec<Capability>,
}

impl PluginInfo {
    /// Plugin id (same as `manifest.id`).
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// Whether the manifest carried a signature that the loader verified.
    pub fn is_signed(&self) -> bool {
        self.manifest.signature.is_some()
    }

    /// Whether the plugin received the given capability.
    pub fn has_capability(&self, capability: Capability) -> bool {
        self.effective_capabilities.contains(&capability)
    }
}

/// Result of a successful plugin execution.
#[derive(Debug, Clone)]
pub struct ExecutionResult {
    /// Id of the plugin that ran.
    pub plugin_id: String,
    /// Parsed JSON output (`Value::Null` when the guest returned length 0).
    pub output: Value,
    /// Log records emitted during this execution, in emission order.
    pub logs: Vec<LogEntry>,
    /// True when logs were dropped or truncated because a log limit was hit.
    pub logs_truncated: bool,
    /// Fuel consumed by this execution (instantiation plus entrypoint call).
    pub fuel_consumed: u64,
    /// Wall-clock time spent instantiating and calling the plugin.
    pub elapsed: Duration,
}

struct PluginState {
    plugin_id: String,
    effective: BTreeSet<Capability>,
    workspace_root: Option<PathBuf>,
    limits: StoreLimits,
    logs: Vec<LogEntry>,
    log_bytes: usize,
    logs_truncated: bool,
    max_log_entries: usize,
    max_log_bytes: usize,
    max_workspace_read_bytes: usize,
    denied: Option<Capability>,
    fuel_limit: u64,
    timeout: Option<Duration>,
}

/// Compiled plugin artifact. The original binary format decides which host ABI
/// is used at execute time; nothing else about the plugin changes.
enum PluginKind {
    /// Core wasm module using the `realwor_run` ABI.
    Core(Module),
    /// Component-model component implementing `world plugin`. The
    /// [`InstancePre`] owns the compiled component and has already resolved
    /// and type-checked all imports against the component linker.
    Component(InstancePre<PluginState>),
}

struct LoadedPlugin {
    info: PluginInfo,
    effective: BTreeSet<Capability>,
    kind: PluginKind,
}

/// Stops the epoch ticker thread on drop.
struct EpochTicker {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl EpochTicker {
    fn start(engine: &Engine, tick: Duration) -> Result<Self, PluginError> {
        let tick = tick.max(Duration::from_millis(1));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let engine = engine.clone();
        let handle = thread::Builder::new()
            .name("realwor-plugin-epoch".to_owned())
            .spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    thread::sleep(tick);
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    engine.increment_epoch();
                }
            })
            .map_err(|err| {
                PluginError::InvalidConfig(format!("failed to start epoch ticker thread: {err}"))
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Host that owns a Wasmtime engine and a set of loaded plugins.
///
/// A plugin is compiled when loaded and instantiated in a fresh store for each
/// [`PluginHost::execute`] call. Instances never outlive a call, so state does
/// not leak between executions and unloading simply drops the compiled module.
pub struct PluginHost {
    engine: Engine,
    config: HostConfig,
    workspace_root: Option<PathBuf>,
    linker: Linker<PluginState>,
    component_linker: component::Linker<PluginState>,
    plugins: BTreeMap<String, LoadedPlugin>,
    _ticker: Option<EpochTicker>,
}

impl PluginHost {
    /// Create a host with the given configuration.
    ///
    /// Fails if the workspace root is missing/not a directory, if the engine
    /// cannot be created, or if the timeout ticker thread cannot be spawned.
    pub fn new(config: HostConfig) -> Result<Self, PluginError> {
        let workspace_root = match &config.workspace_root {
            Some(root) => {
                let canonical = root
                    .canonicalize()
                    .map_err(|err| PluginError::io(root, err))?;
                let metadata =
                    fs::metadata(&canonical).map_err(|err| PluginError::io(&canonical, err))?;
                if !metadata.is_dir() {
                    return Err(PluginError::InvalidConfig(format!(
                        "workspace root `{}` is not a directory",
                        canonical.display()
                    )));
                }
                Some(canonical)
            }
            None => None,
        };

        let mut engine_config = Config::new();
        engine_config.consume_fuel(true);
        // Epoch instrumentation is only enabled when a timeout is configured.
        // With epoch interruption enabled, a store whose deadline was never set
        // traps immediately, so toggling this with `timeout` keeps "no timeout"
        // free of epoch checks entirely.
        engine_config.epoch_interruption(config.limits.timeout.is_some());
        let engine = Engine::new(&engine_config).map_err(|err| {
            PluginError::InvalidConfig(format!("failed to create wasmtime engine: {err}"))
        })?;

        let mut linker: Linker<PluginState> = Linker::new(&engine);
        linker
            .func_wrap(HOST_IMPORT_MODULE, "log", host_log)
            .map_err(|err| {
                PluginError::InvalidConfig(format!("failed to define host import `log`: {err}"))
            })?;
        linker
            .func_wrap(HOST_IMPORT_MODULE, "read_file", host_read_file)
            .map_err(|err| {
                PluginError::InvalidConfig(format!(
                    "failed to define host import `read_file`: {err}"
                ))
            })?;

        // Component-model linker. The host interface is always defined (so a
        // component links deterministically); whether the plugin may actually
        // call its functions is decided per execution from the effective
        // capability set, exactly like the core ABI host imports.
        let mut component_linker: component::Linker<PluginState> = component::Linker::new(&engine);
        {
            let mut host = component_linker
                .instance(HOST_COMPONENT_INTERFACE)
                .map_err(|err| {
                    PluginError::InvalidConfig(format!(
                        "failed to define component host interface: {err}"
                    ))
                })?;
            host.func_wrap("log", component_host_log).map_err(|err| {
                PluginError::InvalidConfig(format!(
                    "failed to define component host import `log`: {err}"
                ))
            })?;
            host.func_wrap("read-file", component_host_read_file)
                .map_err(|err| {
                    PluginError::InvalidConfig(format!(
                        "failed to define component host import `read-file`: {err}"
                    ))
                })?;
        }

        let ticker = if config.limits.timeout.is_some() {
            Some(EpochTicker::start(&engine, config.limits.epoch_tick)?)
        } else {
            None
        };

        Ok(Self {
            engine,
            config,
            workspace_root,
            linker,
            component_linker,
            plugins: BTreeMap::new(),
            _ticker: ticker,
        })
    }

    /// The configuration this host was created with.
    pub fn config(&self) -> &HostConfig {
        &self.config
    }

    /// Canonical workspace root exposed to plugins, if any.
    pub fn workspace_root(&self) -> Option<&Path> {
        self.workspace_root.as_deref()
    }

    /// Scan a plugins directory without loading anything. See
    /// [`discover_plugins`].
    pub fn discover(&self, plugins_root: &Path) -> Result<DiscoveryReport, PluginError> {
        discover_plugins(plugins_root)
    }

    /// Validate, verify and compile the plugin in `plugin_dir`, then register
    /// it under its manifest id.
    ///
    /// Steps, in order:
    /// 1. Read and validate `plugin.json` (strict schema, SemVer, id syntax).
    /// 2. Enforce the signature policy: signed manifests are always verified
    ///    against `config.trusted_keys`; unsigned manifests require
    ///    `config.allow_unsigned`.
    /// 3. Resolve the entry inside the plugin directory (canonicalized, no
    ///    traversal or symlink escape) and check the module size limit.
    /// 4. Compile the entry with Wasmtime. A core Wasm binary is compiled as a
    ///    module; a component binary (component version header) is compiled as
    ///    a component instead.
    /// 5. Reject plugins that import anything outside the documented host
    ///    interface or that do not export the required ABI (core:
    ///    `memory`/`realwor_alloc`/`realwor_run`; component: `run` with the
    ///    `world plugin` signature). Component imports are resolved against the
    ///    component linker here, so a component that does not satisfy the host
    ///    world fails at load with [`PluginError::Instantiate`].
    ///
    /// Effective capabilities are `manifest.capabilities ∩
    /// config.granted_capabilities`. Granting `workspace.read` requires a
    /// configured workspace root.
    pub fn load_plugin(&mut self, plugin_dir: &Path) -> Result<PluginInfo, PluginError> {
        let manifest = Manifest::load(plugin_dir)?;

        if manifest.signature.is_some() {
            manifest.verify_signature(&self.config.trusted_keys)?;
        } else if !self.config.allow_unsigned {
            return Err(PluginError::MissingSignature(manifest.id.clone()));
        }

        let plugin_dir = plugin_dir
            .canonicalize()
            .map_err(|err| PluginError::io(plugin_dir, err))?;
        let entry_path = manifest.resolve_entry(&plugin_dir)?;

        let declared: BTreeSet<Capability> = manifest.capabilities.iter().copied().collect();
        let granted: BTreeSet<Capability> =
            self.config.granted_capabilities.iter().copied().collect();
        let effective: BTreeSet<Capability> = declared.intersection(&granted).copied().collect();
        if effective.contains(&Capability::WorkspaceRead) && self.workspace_root.is_none() {
            return Err(PluginError::InvalidConfig(
                "plugin is granted `workspace.read` but the host has no `workspace_root`"
                    .to_owned(),
            ));
        }

        if self.plugins.contains_key(&manifest.id) {
            return Err(PluginError::PluginAlreadyLoaded(manifest.id));
        }

        let bytes = fs::read(&entry_path).map_err(|err| PluginError::io(&entry_path, err))?;
        if bytes.len() > self.config.limits.max_module_bytes {
            return Err(PluginError::ModuleTooLarge {
                size: bytes.len(),
                max: self.config.limits.max_module_bytes,
            });
        }
        let kind = if looks_like_component(&bytes) {
            // Component-model plugin: compile, statically validate the WIT
            // world (imports and `run` signature), then resolve and type-check
            // imports against the component linker once at load time.
            let component =
                component::Component::from_binary(&self.engine, &bytes).map_err(|err| {
                    // Wasmtime's error can include source snippets; keep the
                    // message and its cause chain (alternate formatting) but
                    // strip the trailing newline for cleaner diagnostics.
                    PluginError::Compile(format!("{err:#}").trim().to_owned())
                })?;
            validate_component(&component, &self.engine)?;
            let pre = self
                .component_linker
                .instantiate_pre(&component)
                .map_err(|err| {
                    PluginError::Instantiate(format!(
                        "component does not satisfy the host world: {}",
                        err.to_string().trim()
                    ))
                })?;
            PluginKind::Component(pre)
        } else {
            let module = Module::from_binary(&self.engine, &bytes).map_err(|err| {
                // Wasmtime's error can include source snippets; keep the message
                // and its cause chain (alternate formatting) but strip the
                // trailing newline for cleaner diagnostics.
                PluginError::Compile(format!("{err:#}").trim().to_owned())
            })?;
            validate_module(&module)?;
            PluginKind::Core(module)
        };

        let info = PluginInfo {
            effective_capabilities: effective.iter().copied().collect(),
            manifest: manifest.clone(),
            plugin_dir: plugin_dir.clone(),
            entry_path,
        };
        self.plugins.insert(
            manifest.id.clone(),
            LoadedPlugin {
                info: info.clone(),
                effective,
                kind,
            },
        );
        Ok(info)
    }

    /// Remove a plugin from the host.
    ///
    /// Execution instances are created per call and never outlive
    /// [`PluginHost::execute`], so unloading only has to drop the compiled
    /// module and metadata. Subsequent executions return
    /// [`PluginError::PluginNotFound`].
    pub fn unload_plugin(&mut self, plugin_id: &str) -> Result<PluginInfo, PluginError> {
        self.plugins
            .remove(plugin_id)
            .map(|plugin| plugin.info)
            .ok_or_else(|| PluginError::PluginNotFound(plugin_id.to_owned()))
    }

    /// Info for all loaded plugins, sorted by id.
    pub fn list_plugins(&self) -> Vec<PluginInfo> {
        self.plugins
            .values()
            .map(|plugin| plugin.info.clone())
            .collect()
    }

    /// Info for one loaded plugin.
    pub fn plugin(&self, plugin_id: &str) -> Option<&PluginInfo> {
        self.plugins.get(plugin_id).map(|plugin| &plugin.info)
    }

    /// Whether a plugin with this id is loaded.
    pub fn is_loaded(&self, plugin_id: &str) -> bool {
        self.plugins.contains_key(plugin_id)
    }

    /// Execute a loaded plugin's entrypoint with a JSON input value.
    ///
    /// The call runs in a fresh store with the configured fuel budget, memory
    /// limit and epoch deadline. On success the guest's JSON output, log
    /// entries and fuel usage are returned. On failure the error is one of
    /// [`PluginError::CapabilityDenied`], [`PluginError::OutOfFuel`],
    /// [`PluginError::Timeout`], [`PluginError::InvalidOutput`],
    /// [`PluginError::OutputTooLarge`], [`PluginError::InvalidAbi`],
    /// [`PluginError::GuestError`] (component plugins that return `err`) or
    /// [`PluginError::Trap`].
    pub fn execute(&self, plugin_id: &str, input: &Value) -> Result<ExecutionResult, PluginError> {
        let plugin = self
            .plugins
            .get(plugin_id)
            .ok_or_else(|| PluginError::PluginNotFound(plugin_id.to_owned()))?;
        let limits = &self.config.limits;

        let input_bytes = serde_json::to_vec(input).map_err(|err| {
            PluginError::InvalidInput(format!("failed to serialize plugin input: {err}"))
        })?;
        if input_bytes.len() > limits.max_input_bytes {
            return Err(PluginError::InputTooLarge {
                size: input_bytes.len(),
                max: limits.max_input_bytes,
            });
        }
        let input_len =
            i32::try_from(input_bytes.len()).map_err(|_| PluginError::InputTooLarge {
                size: input_bytes.len(),
                max: i32::MAX as usize,
            })?;

        let state = PluginState {
            plugin_id: plugin.info.manifest.id.clone(),
            effective: plugin.effective.clone(),
            workspace_root: self.workspace_root.clone(),
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.max_memory_bytes)
                .build(),
            logs: Vec::new(),
            log_bytes: 0,
            logs_truncated: false,
            max_log_entries: limits.max_log_entries,
            max_log_bytes: limits.max_log_bytes,
            max_workspace_read_bytes: limits.max_workspace_read_bytes,
            denied: None,
            fuel_limit: limits.fuel,
            timeout: limits.timeout,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(limits.fuel).map_err(|err| {
            PluginError::InvalidConfig(format!("failed to set plugin fuel budget: {err}"))
        })?;
        if let Some(timeout) = limits.timeout {
            store.set_epoch_deadline(deadline_ticks(timeout, limits.epoch_tick));
        }

        let started = Instant::now();
        let map_err =
            |store: &Store<PluginState>, err: wasmtime::Error| map_wasm_error(store.data(), err);

        let output = match &plugin.kind {
            PluginKind::Core(module) => {
                // Instantiation (including any start function) is also subject
                // to fuel, memory limits and the epoch deadline.
                let instance = self
                    .linker
                    .instantiate(&mut store, module)
                    .map_err(|err| map_err(&store, err))?;

                let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| {
                    PluginError::InvalidAbi("module does not export `memory`".to_owned())
                })?;
                let alloc = instance
                    .get_typed_func::<i32, i32>(&mut store, "realwor_alloc")
                    .map_err(|err| {
                        PluginError::InvalidAbi(format!("bad `realwor_alloc` export: {err}"))
                    })?;
                let run = instance
                    .get_typed_func::<(i32, i32), i64>(&mut store, "realwor_run")
                    .map_err(|err| {
                        PluginError::InvalidAbi(format!("bad `realwor_run` export: {err}"))
                    })?;

                let input_ptr = if input_bytes.is_empty() {
                    0
                } else {
                    let ptr = alloc
                        .call(&mut store, input_len)
                        .map_err(|err| map_err(&store, err))?;
                    if ptr <= 0 {
                        return Err(PluginError::InvalidAbi(format!(
                            "`realwor_alloc({input_len})` returned invalid pointer {ptr}"
                        )));
                    }
                    memory
                        .write(&mut store, ptr as usize, &input_bytes)
                        .map_err(|_| {
                            PluginError::InvalidAbi(format!(
                                "`realwor_alloc({input_len})` returned {ptr}, which does not fit {} bytes of input in guest memory",
                                input_bytes.len()
                            ))
                        })?;
                    ptr
                };

                let packed = run
                    .call(&mut store, (input_ptr, input_len))
                    .map_err(|err| map_err(&store, err))?;

                let packed = packed as u64;
                let output_ptr = (packed as u32) as usize;
                let output_len = (packed >> 32) as usize;
                if output_len > limits.max_output_bytes {
                    return Err(PluginError::OutputTooLarge {
                        size: output_len,
                        max: limits.max_output_bytes,
                    });
                }

                if output_len == 0 {
                    Value::Null
                } else {
                    let memory_data = memory.data(&store);
                    let end = output_ptr.checked_add(output_len).ok_or_else(|| {
                        PluginError::InvalidAbi("output pointer arithmetic overflowed".to_owned())
                    })?;
                    let slice = memory_data.get(output_ptr..end).ok_or_else(|| {
                        PluginError::InvalidAbi(format!(
                            "output range {output_ptr}..{end} is outside guest memory"
                        ))
                    })?;
                    let text = std::str::from_utf8(slice).map_err(|err| {
                        PluginError::InvalidOutput(format!("output is not valid UTF-8: {err}"))
                    })?;
                    serde_json::from_str::<Value>(text).map_err(|err| {
                        PluginError::InvalidOutput(format!("output is not valid JSON: {err}"))
                    })?
                }
            }
            PluginKind::Component(pre) => {
                // Instantiation (including any `start` function and lowered
                // host imports) is subject to fuel, memory limits and the
                // epoch deadline, just like core modules.
                let instance = pre
                    .instantiate(&mut store)
                    .map_err(|err| map_err(&store, err))?;
                let run = instance
                    .get_typed_func::<(String,), (Result<String, String>,)>(
                        &mut store,
                        COMPONENT_RUN_EXPORT,
                    )
                    .map_err(|err| PluginError::InvalidAbi(format!("bad `run` export: {err}")))?;
                // JSON is always UTF-8; convert the already-size-checked
                // serialized input into the WIT `string` parameter.
                let input_text = String::from_utf8(input_bytes.clone()).map_err(|err| {
                    PluginError::InvalidInput(format!("input is not valid UTF-8: {err}"))
                })?;
                let (result,) = run
                    .call(&mut store, (input_text,))
                    .map_err(|err| map_err(&store, err))?;
                match result {
                    Err(message) => return Err(PluginError::GuestError(message)),
                    Ok(text) => {
                        if text.len() > limits.max_output_bytes {
                            return Err(PluginError::OutputTooLarge {
                                size: text.len(),
                                max: limits.max_output_bytes,
                            });
                        }
                        if text.is_empty() {
                            Value::Null
                        } else {
                            serde_json::from_str::<Value>(&text).map_err(|err| {
                                PluginError::InvalidOutput(format!(
                                    "output is not valid JSON: {err}"
                                ))
                            })?
                        }
                    }
                }
            }
        };

        let remaining_fuel = store.get_fuel().unwrap_or(0);
        let state = store.data_mut();
        let logs = std::mem::take(&mut state.logs);
        let logs_truncated = state.logs_truncated;

        Ok(ExecutionResult {
            plugin_id: plugin.info.manifest.id.clone(),
            output,
            logs,
            logs_truncated,
            fuel_consumed: limits.fuel.saturating_sub(remaining_fuel),
            elapsed: started.elapsed(),
        })
    }
}

/// Convert a timeout and tick into the number of epoch increments to wait.
fn deadline_ticks(timeout: Duration, tick: Duration) -> u64 {
    let tick_nanos = tick.as_nanos().max(1);
    let ticks = timeout.as_nanos().div_ceil(tick_nanos);
    u64::try_from(ticks).unwrap_or(u64::MAX).max(1)
}

/// Detect the component-model binary header (`\0asm` followed by version
/// `0x0d 0x00 0x01 0x00`).
fn looks_like_component(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[0..4] == b"\0asm" && bytes[4..8] == [0x0d, 0x00, 0x01, 0x00]
}

/// Statically validate the module's imports and exports against the ABI.
fn validate_module(module: &Module) -> Result<(), PluginError> {
    for import in module.imports() {
        let module_name = import.module();
        let name = import.name();
        let (expected_params, expected_results): (&[ValType], &[ValType]) =
            match (module_name, name) {
                (HOST_IMPORT_MODULE, "log") => (&[ValType::I32, ValType::I32, ValType::I32], &[]),
                (HOST_IMPORT_MODULE, "read_file") => (
                    &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
                    &[ValType::I32],
                ),
                _ => {
                    return Err(PluginError::UnsupportedImport {
                        module: module_name.to_owned(),
                        name: name.to_owned(),
                    });
                }
            };
        match import.ty() {
            ExternType::Func(func) => {
                let params: Vec<ValType> = func.params().collect();
                let results: Vec<ValType> = func.results().collect();
                if !same_val_types(&params, expected_params)
                    || !same_val_types(&results, expected_results)
                {
                    return Err(PluginError::InvalidAbi(format!(
                        "host import `{module_name}::{name}` has the wrong signature"
                    )));
                }
            }
            other => {
                return Err(PluginError::InvalidAbi(format!(
                    "host import `{module_name}::{name}` must be a function, found {other:?}"
                )));
            }
        }
    }

    match module.get_export("memory") {
        Some(ExternType::Memory(_)) => {}
        Some(other) => {
            return Err(PluginError::InvalidAbi(format!(
                "export `memory` must be a memory, found {other:?}"
            )));
        }
        None => {
            return Err(PluginError::InvalidAbi(
                "missing required export `memory`".to_owned(),
            ));
        }
    }
    check_export(module, "realwor_alloc", &[ValType::I32], &[ValType::I32])?;
    check_export(
        module,
        "realwor_run",
        &[ValType::I32, ValType::I32],
        &[ValType::I64],
    )?;
    Ok(())
}

/// `ValType` in Wasmtime does not implement `PartialEq` (it uses a subtype
/// relation); compare precisely with `ValType::eq`.
fn same_val_types(actual: &[ValType], expected: &[ValType]) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| ValType::eq(actual, expected))
}

fn check_export(
    module: &Module,
    name: &str,
    expected_params: &[ValType],
    expected_results: &[ValType],
) -> Result<(), PluginError> {
    let Some(export) = module.get_export(name) else {
        return Err(PluginError::InvalidAbi(format!(
            "missing required export `{name}`"
        )));
    };
    let ExternType::Func(func) = export else {
        return Err(PluginError::InvalidAbi(format!(
            "export `{name}` must be a function"
        )));
    };
    let params: Vec<ValType> = func.params().collect();
    let results: Vec<ValType> = func.results().collect();
    if !same_val_types(&params, expected_params) || !same_val_types(&results, expected_results) {
        return Err(PluginError::InvalidAbi(format!(
            "export `{name}` has the wrong signature (expected {expected_params:?} -> {expected_results:?}, found {params:?} -> {results:?})"
        )));
    }
    Ok(())
}

/// Statically validate a component plugin against `world plugin` from
/// `wit/realwor-plugin.wit`.
///
/// Only the `realwor:plugin/host` import interface (with its `log` and
/// `read-file` functions) and the `run` export are part of the world. Unknown
/// imports are [`PluginError::UnsupportedImport`]; a missing or mistyped `run`
/// export is [`PluginError::InvalidAbi`]. Import function signatures are
/// additionally type-checked when the component linker resolves the imports
/// (or, for a component that imports the host interface but never calls it, at
/// instantiation), so a mismatched host import fails the load as well.
fn validate_component(
    component: &component::Component,
    engine: &Engine,
) -> Result<(), PluginError> {
    let ty = component.component_type();

    for (name, import) in ty.imports(engine) {
        let base = name.split('@').next().unwrap_or(name);
        if base != HOST_COMPONENT_INTERFACE_BASE {
            return Err(PluginError::UnsupportedImport {
                module: "component".to_owned(),
                name: name.to_owned(),
            });
        }
        let component::types::ComponentItem::ComponentInstance(instance) = import.ty else {
            return Err(PluginError::InvalidAbi(format!(
                "component import `{name}` must be the `realwor:plugin/host` interface instance"
            )));
        };
        for (export_name, export) in instance.exports(engine) {
            let known = matches!(export_name, "log" | "read-file")
                && matches!(export.ty, component::types::ComponentItem::ComponentFunc(_));
            if !known {
                return Err(PluginError::UnsupportedImport {
                    module: name.to_owned(),
                    name: export_name.to_owned(),
                });
            }
        }
    }

    let Some(run) = ty.get_export(engine, COMPONENT_RUN_EXPORT) else {
        return Err(PluginError::InvalidAbi(format!(
            "component does not export `{COMPONENT_RUN_EXPORT}`"
        )));
    };
    let component::types::ComponentItem::ComponentFunc(func) = &run.ty else {
        return Err(PluginError::InvalidAbi(format!(
            "component export `{COMPONENT_RUN_EXPORT}` must be a function"
        )));
    };
    let params: Vec<(&str, component::Type)> = func.params().collect();
    let params_ok =
        params.len() == 1 && params[0].0 == "input" && params[0].1 == component::Type::String;
    let results: Vec<component::Type> = func.results().collect();
    let results_ok = results.len() == 1
        && matches!(
            &results[0],
            component::Type::Result(result)
                if result.ok() == Some(component::Type::String)
                    && result.err() == Some(component::Type::String)
        );
    if !params_ok || !results_ok {
        return Err(PluginError::InvalidAbi(format!(
            "component export `{COMPONENT_RUN_EXPORT}` must have type `(input: string) -> result<string, string>`"
        )));
    }
    Ok(())
}

/// Translate a Wasmtime error into a `PluginError`, preferring capability
/// denial (recorded by the host function) and known traps.
fn map_wasm_error(state: &PluginState, err: wasmtime::Error) -> PluginError {
    if let Some(capability) = state.denied {
        return PluginError::CapabilityDenied {
            plugin: state.plugin_id.clone(),
            capability,
        };
    }
    let trap = err.downcast_ref::<Trap>().copied().or_else(|| {
        err.chain()
            .find_map(|cause| cause.downcast_ref::<Trap>().copied())
    });
    match trap {
        Some(Trap::OutOfFuel) => PluginError::OutOfFuel {
            fuel: state.fuel_limit,
        },
        Some(Trap::Interrupt) => PluginError::Timeout {
            timeout: state.timeout.unwrap_or_default(),
        },
        Some(_) => PluginError::Trap(err.to_string()),
        None => PluginError::Trap(err.to_string()),
    }
}

fn deny(caller: &mut Caller<'_, PluginState>, capability: Capability) -> wasmtime::Error {
    caller.data_mut().denied = Some(capability);
    wasmtime::Error::msg(format!(
        "capability `{capability}` was not granted to this plugin"
    ))
}

fn guest_memory(caller: &mut Caller<'_, PluginState>) -> Result<Memory, wasmtime::Error> {
    caller
        .get_export("memory")
        .and_then(|export| export.into_memory())
        .ok_or_else(|| wasmtime::Error::msg("plugin does not export `memory`"))
}

fn read_guest(
    caller: &mut Caller<'_, PluginState>,
    ptr: usize,
    len: usize,
) -> Result<Vec<u8>, wasmtime::Error> {
    let memory = guest_memory(caller)?;
    let data = memory.data(&*caller);
    let end = ptr
        .checked_add(len)
        .ok_or_else(|| wasmtime::Error::msg("guest memory range overflow"))?;
    let slice = data
        .get(ptr..end)
        .ok_or_else(|| wasmtime::Error::msg("guest memory access out of bounds"))?;
    Ok(slice.to_vec())
}

fn i32_to_usize(value: i32) -> Option<usize> {
    if value < 0 {
        None
    } else {
        Some(value as usize)
    }
}

fn truncate_to_char_boundary(text: &mut String, max: usize) {
    if text.len() <= max {
        return;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

/// Record one log message, applying the per-execution entry and byte limits.
/// Shared by the core ABI `realwor.log` import and the component-model
/// `host.log` import so both enforce identical retention and truncation rules.
fn push_log(state: &mut PluginState, level: i32, mut message: String) {
    if state.logs.len() >= state.max_log_entries || state.log_bytes >= state.max_log_bytes {
        state.logs_truncated = true;
        return;
    }
    let bytes_left = state.max_log_bytes - state.log_bytes;
    if message.len() > bytes_left {
        truncate_to_char_boundary(&mut message, bytes_left);
        state.logs_truncated = true;
    }
    state.log_bytes += message.len();
    state.logs.push(LogEntry {
        level: LogLevel::from_i32(level).unwrap_or(LogLevel::Info),
        message,
    });
}

/// Host implementation of `realwor.log`.
fn host_log(
    mut caller: Caller<'_, PluginState>,
    level: i32,
    ptr: i32,
    len: i32,
) -> Result<(), wasmtime::Error> {
    if !caller.data().effective.contains(&Capability::Log) {
        return Err(deny(&mut caller, Capability::Log));
    }
    let (Some(ptr), Some(len)) = (i32_to_usize(ptr), i32_to_usize(len)) else {
        return Err(wasmtime::Error::msg(
            "realwor.log received a negative pointer or length",
        ));
    };

    let (entries_left, bytes_left) = {
        let state = caller.data();
        (
            state.max_log_entries.saturating_sub(state.logs.len()),
            state.max_log_bytes.saturating_sub(state.log_bytes),
        )
    };
    if entries_left == 0 || bytes_left == 0 {
        caller.data_mut().logs_truncated = true;
        return Ok(());
    }

    let to_read = len.min(bytes_left);
    let bytes = read_guest(&mut caller, ptr, to_read)?;
    let valid_utf8 = std::str::from_utf8(&bytes).is_ok();
    let message = String::from_utf8_lossy(&bytes).into_owned();
    if to_read < len || !valid_utf8 {
        caller.data_mut().logs_truncated = true;
    }
    push_log(caller.data_mut(), level, message);
    Ok(())
}

/// Host implementation of the component import `host.log`.
fn component_host_log(
    mut store: wasmtime::StoreContextMut<'_, PluginState>,
    (level, message): (u8, String),
) -> Result<(), wasmtime::Error> {
    if !store.data().effective.contains(&Capability::Log) {
        store.data_mut().denied = Some(Capability::Log);
        return Err(wasmtime::Error::msg(
            "capability `log` was not granted to this plugin",
        ));
    }
    push_log(store.data_mut(), i32::from(level), message);
    Ok(())
}

/// Host implementation of the component import `host.read-file`.
///
/// Capability denial is a trap (it cannot be caught as a WIT `err` value), so
/// it still surfaces as [`PluginError::CapabilityDenied`]. Ordinary read
/// failures are returned as the WIT `result` error string so the guest can
/// decide what to do with them.
fn component_host_read_file(
    mut store: wasmtime::StoreContextMut<'_, PluginState>,
    (path,): (String,),
) -> Result<(Result<String, String>,), wasmtime::Error> {
    if !store.data().effective.contains(&Capability::WorkspaceRead) {
        store.data_mut().denied = Some(Capability::WorkspaceRead);
        return Err(wasmtime::Error::msg(
            "capability `workspace.read` was not granted to this plugin",
        ));
    }
    let (workspace_root, max_bytes) = {
        let state = store.data();
        (state.workspace_root.clone(), state.max_workspace_read_bytes)
    };
    let result = match workspace_root {
        None => Err("workspace is not configured".to_owned()),
        Some(root) => match read_workspace_file(&root, &path, max_bytes) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => Ok(text),
                Err(_) => Err("file is not valid UTF-8".to_owned()),
            },
            Err(ReadFileError::InvalidPath) => Err("invalid or escaping path".to_owned()),
            Err(ReadFileError::Io) => Err("file is missing or not readable".to_owned()),
            Err(ReadFileError::TooLarge) => {
                Err(format!("file exceeds the read limit of {max_bytes} bytes"))
            }
        },
    };
    Ok((result,))
}

enum ReadFileError {
    InvalidPath,
    Io,
    TooLarge,
}

/// Resolve `relative` under `workspace_root` and prove containment.
fn resolve_workspace_path(workspace_root: &Path, relative: &str) -> Result<PathBuf, ReadFileError> {
    if relative.is_empty()
        || relative.len() > READ_FILE_MAX_PATH_LEN
        || relative.contains('\0')
        || relative.contains('\\')
        || relative.contains(':')
    {
        return Err(ReadFileError::InvalidPath);
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return Err(ReadFileError::InvalidPath);
    }
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => cleaned.push(part),
            _ => return Err(ReadFileError::InvalidPath),
        }
    }
    if cleaned.as_os_str().is_empty() {
        return Err(ReadFileError::InvalidPath);
    }

    let candidate = workspace_root.join(&cleaned);
    let target = candidate.canonicalize().map_err(|_| ReadFileError::Io)?;
    if !target.starts_with(workspace_root) {
        return Err(ReadFileError::InvalidPath);
    }
    let metadata = fs::metadata(&target).map_err(|_| ReadFileError::Io)?;
    if !metadata.is_file() {
        return Err(ReadFileError::Io);
    }
    Ok(target)
}

fn read_workspace_file(
    workspace_root: &Path,
    relative: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, ReadFileError> {
    let path = resolve_workspace_path(workspace_root, relative)?;
    let file = fs::File::open(&path).map_err(|_| ReadFileError::Io)?;
    let metadata = file.metadata().map_err(|_| ReadFileError::Io)?;
    if metadata.len() > max_bytes as u64 {
        return Err(ReadFileError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadFileError::Io)?;
    if bytes.len() > max_bytes {
        return Err(ReadFileError::TooLarge);
    }
    Ok(bytes)
}

/// Host implementation of `realwor.read_file`.
fn host_read_file(
    mut caller: Caller<'_, PluginState>,
    path_ptr: i32,
    path_len: i32,
    out_ptr: i32,
    out_cap: i32,
) -> Result<i32, wasmtime::Error> {
    if !caller.data().effective.contains(&Capability::WorkspaceRead) {
        return Err(deny(&mut caller, Capability::WorkspaceRead));
    }
    let (Some(path_ptr), Some(path_len)) = (i32_to_usize(path_ptr), i32_to_usize(path_len)) else {
        return Ok(READ_INVALID_PATH);
    };
    if path_len > READ_FILE_MAX_PATH_LEN {
        return Ok(READ_INVALID_PATH);
    }
    let path_bytes = match read_guest(&mut caller, path_ptr, path_len) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(READ_INVALID_PATH),
    };
    let Ok(relative) = String::from_utf8(path_bytes) else {
        return Ok(READ_INVALID_PATH);
    };
    let (Some(out_ptr), Some(out_cap)) = (i32_to_usize(out_ptr), i32_to_usize(out_cap)) else {
        return Ok(READ_BUFFER_TOO_SMALL);
    };
    let (workspace_root, max_bytes) = {
        let state = caller.data();
        (state.workspace_root.clone(), state.max_workspace_read_bytes)
    };
    let Some(workspace_root) = workspace_root else {
        return Ok(READ_INVALID_PATH);
    };
    match read_workspace_file(&workspace_root, &relative, max_bytes) {
        Ok(bytes) => {
            if bytes.len() > out_cap {
                return Ok(READ_BUFFER_TOO_SMALL);
            }
            let memory = guest_memory(&mut caller)?;
            let Some(end) = out_ptr.checked_add(bytes.len()) else {
                return Ok(READ_BUFFER_TOO_SMALL);
            };
            let written = {
                let data = memory.data_mut(&mut caller);
                match data.get_mut(out_ptr..end) {
                    Some(destination) => {
                        destination.copy_from_slice(&bytes);
                        true
                    }
                    None => false,
                }
            };
            if written {
                Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
            } else {
                Ok(READ_BUFFER_TOO_SMALL)
            }
        }
        Err(ReadFileError::InvalidPath) => Ok(READ_INVALID_PATH),
        Err(ReadFileError::Io) => Ok(READ_IO_ERROR),
        Err(ReadFileError::TooLarge) => Ok(READ_TOO_LARGE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_ticks_rounds_up_and_never_returns_zero() {
        assert_eq!(
            deadline_ticks(Duration::from_millis(100), Duration::from_millis(10)),
            10
        );
        assert_eq!(
            deadline_ticks(Duration::from_millis(101), Duration::from_millis(10)),
            11
        );
        assert_eq!(deadline_ticks(Duration::ZERO, Duration::from_millis(10)), 1);
    }

    #[test]
    fn component_header_detection() {
        let component = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
        let core = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        assert!(looks_like_component(&component));
        assert!(!looks_like_component(&core));
        assert!(!looks_like_component(b"\0asm"));
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        let mut text = "héllo".to_owned(); // 'é' is two bytes: h(1) é(2) l...
        truncate_to_char_boundary(&mut text, 2);
        assert_eq!(text, "h");
        assert!(std::str::from_utf8(text.as_bytes()).is_ok());
    }
}
