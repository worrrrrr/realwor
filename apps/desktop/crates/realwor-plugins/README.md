# realwor-plugins

WASM plugin host and capability-gated API for Realwor Desktop. Pure Rust; no
browser engine, no WASI, no async runtime. It hosts core Wasm modules (custom
`realwor_run` ABI) **and** WebAssembly components typed with WIT
(`wit/realwor-plugin.wit`), detects which format an entry is from its binary
header, and routes it accordingly. It includes the manifest/signature/host
layer plus a managed plugin registry and installer (install, enable/disable,
list, uninstall). No UI integration yet.

## What it does

- **Manifest validation** (`plugin.json`): id, name, SemVer version, description,
  entry path, declared capabilities, optional Ed25519 signature. Strict JSON
  (unknown fields rejected), filename-safe ids, relative `.wasm` entries only.
- **Discovery**: scan a plugins directory (`<root>/<plugin>/plugin.json`) and
  return valid plugins plus per-directory issues, without loading anything.
- **Loading**: signature policy, path containment (canonicalized plugin dir and
  entry, symlink escape rejected), module size cap, Wasmtime compilation, static
  ABI validation (only the documented host imports, required exports present
  with the right signatures). Core modules and component binaries use the same
  manifest/entry/signature handling; components are additionally validated
  against `world plugin` and linked against the host world at load. Duplicate
  ids are rejected.
- **Execution**: fresh Wasmtime store/instance per call; JSON in, JSON out; host
  logs and fuel usage returned alongside the output.
- **Capability gating**: `log` and `workspace.read`, deny-by-default, effective
  grant = manifest declaration ∩ host grant. Calling an ungranted import fails
  the execution with `PluginError::CapabilityDenied`.
- **Limits**: fuel, wall-clock timeout via epoch interruption, guest memory
  cap, module size, input size, output size, log retention, workspace read size.
- **Signatures**: Ed25519 via `ed25519-dalek` (pure Rust). Signed manifests are
  always verified against the host trust store; unsigned manifests are rejected
  unless `HostConfig::allow_unsigned` is set. Test-signed manifests are verified
  in the test suite.
- **Clean unload**: drop the compiled module and metadata; later executions
  return `PluginError::PluginNotFound`. Instances never outlive a call.
- **Registry / installer** (`PluginRegistry`): stage-and-rename install from a
  source directory with the same manifest/signature checks, enable/disable
  state persisted in a versioned, atomically-written `registry.json`, strict
  uninstall, and a host that loads only enabled plugins. See "Plugin registry
  and installer" below.

## Plugin layout

```text
plugins/
  com.example.hello/
    plugin.json
    hello.wasm
```

`plugin.json`:

```json
{
  "id": "com.example.hello",
  "name": "Hello",
  "version": "1.0.0",
  "description": "Minimal Realwor plugin",
  "entry": "hello.wasm",
  "capabilities": ["log"],
  "signature": {
    "algorithm": "ed25519",
    "key_id": "example-dev",
    "signature": "<128 hex characters>"
  }
}
```

- `id`: 1–64 chars of `[a-z0-9._-]`, starts/ends alphanumeric, no `..`.
- `version`: strict SemVer (`semver` crate).
- `entry`: relative, `/` separators, no `.`/`..`/roots/prefixes/`:`/backslashes,
  must end in `.wasm`. Resolution canonicalizes both sides and rejects symlinks
  that leave the plugin directory.
- `capabilities` (optional, default `[]`): `"log"`, `"workspace.read"`. Unknown
  names make the manifest invalid.
- `signature` (optional). `algorithm` must be `"ed25519"`.

## Signing

What gets signed (`Manifest::signing_bytes`): the JSON object

```json
{"id":...,"name":...,"version":...,"description":...,"entry":...,"capabilities":[...]}
```

with fields in that exact order, capabilities sorted and de-duplicated. It does
not include the `signature` object, file whitespace, or JSON key order. After
parsing, verification recomputes the canonical bytes, so reordering
capabilities or reformatting the file does not break a valid signature, while
any change to a signed field does.

- Trust anchors live in `HostConfig::trusted_keys` (`TrustedKeys`) keyed by
  `key_id`; signing keys never enter the runtime path.
- `Manifest::sign` / `realwor_plugins::sign_manifest` exist for tests and
  tooling. Keep production signing keys outside the app that loads plugins.
- Fail-closed: unknown `key_id`, non-`ed25519` algorithms, malformed
  hex/length, wrong key, and tampered fields are all errors; `allow_unsigned`
  never bypasses an invalid signature.
- No revocation, transparency log, or key rotation: key distribution is the
  embedder's responsibility.

## Host ABI (core WebAssembly)

Plugins are **core wasm modules**. There is no WASI and no component model, so
the only side effects available are the host functions below. Everything is
declared under import module `realwor`:

| import | signature | capability | notes |
|---|---|---|---|
| `log` | `(level i32, ptr i32, len i32) -> ()` | `log` | levels `0..=4` = error/warn/info/debug/trace, out-of-range clamped; UTF-8, invalid bytes replaced; bounded by log limits |
| `read_file` | `(path_ptr i32, path_len i32, out_ptr i32, out_cap i32) -> i32` | `workspace.read` | returns bytes written or a negative code (below) |

Required exports:

| export | type | meaning |
|---|---|---|
| `memory` | memory | guest linear memory |
| `realwor_alloc` | `(i32) -> i32` | allocate that many bytes; host writes the JSON input there |
| `realwor_run` | `(i32, i32) -> i64` | `(input_ptr, input_len) -> packed output` |

Output encoding: `packed = (len as i64) << 32 | ptr as u32`. The host rejects
`len > max_output_bytes` before reading, checks the range is inside guest
memory, copies `len` bytes, and parses them as JSON. `len == 0` means JSON
`null`. The returned bytes must be valid UTF-8 JSON.

`read_file` return codes: `>= 0` bytes written; `-1` invalid/escaping path;
`-2` missing/non-file/I/O error; `-3` output buffer too small or out of bounds;
`-4` file exceeds `Limits::max_workspace_read_bytes`. Paths must be relative,
use `/`, contain no `.`/`..`/`:`/backslash/NUL components, and must canonicalize
under the configured (canonical) workspace root; symlink escapes yield `-1`.
Calling `log`/`read_file` without the effective capability traps with
`PluginError::CapabilityDenied` (the guest cannot catch it).

Any other import (including any WASI import) is rejected at load time with
`PluginError::UnsupportedImport`. Module exports/imports are checked statically
at load, so ABI violations surface as `PluginError::InvalidAbi` rather than
runtime surprises.

## Host ABI (component model / WIT)

An entry whose first eight bytes are `\0asm` followed by the component version
`0x0d 0x00 0x01 0x00` is loaded as a **WebAssembly component** instead of a
core module. Everything else about the plugin is unchanged: the same
`plugin.json` (same `entry`, capabilities and signature policy), the same
module-size limit, the same limits and a fresh store per call. Detection is by
binary header only.

Components target `world plugin` in [`wit/realwor-plugin.wit`](wit/realwor-plugin.wit):

```wit
package realwor:plugin@0.1.0;

interface host {
    log: func(level: u8, message: string);
    read-file: func(path: string) -> result<string, string>;
}

world plugin {
    import host;
    export run: func(input: string) -> result<string, string>;
}
```

Host side (`wasmtime::component::Component` + `Linker` + explicit dynamic
`func_wrap`, no `bindgen!` code generation required):

- The single interface `realwor:plugin/host@0.1.0` is linked into every
  component. `log` requires the `log` capability; `read-file` requires
  `workspace.read` plus a configured workspace root. Both use the same
  effective-grant check, log retention limits, path confinement, UTF-8 check and
  read-size limit as the core ABI. Calling either without the capability traps
  the call (not a catchable WIT `err`) and surfaces as
  `PluginError::CapabilityDenied`.
- `read-file` returns ordinary failures as WIT `err` strings: `invalid or
  escaping path`, `file is missing or not readable`, `file is not valid UTF-8`,
  `file exceeds the read limit of N bytes`, `workspace is not configured`.
- Any other import is rejected at load with
  `PluginError::UnsupportedImport { module: "component", name }` (for example
  `wasi:cli/environment@0.2.0`); an unknown member of the host interface is
  rejected the same way. WASI is never linked.
- The component must export `run` with exactly
  `(input: string) -> result<string, string>`; a missing or mistyped export is
  `PluginError::InvalidAbi` at load. Imports are resolved and type-checked
  against the host linker once at load using `Linker::instantiate_pre`; a
  component that does not satisfy the host world fails with
  `PluginError::Instantiate`.
- `execute` passes the JSON serialization of the input value (size-checked
  against `Limits::max_input_bytes`) as `input`. `ok(text)` must be a JSON
  document (empty text means `null`, invalid JSON is
  `PluginError::InvalidOutput`, length over `max_output_bytes` is
  `PluginError::OutputTooLarge`). `err(message)` is reported as
  `PluginError::GuestError(message)` — a runtime error, not a policy error.
- The same fresh store per call is used with fuel, epoch timeout and the
  `StoreLimits` memory cap. Fuel consumed includes component instantiation and
  the `run` call; the component's inner core modules and linear memories are
  subject to the same limits.

Test fixtures in `tests/wat/component_*.wat` are real components written in the
component text format and assembled by the `wat` crate (no prebuilt opaque
binaries). Their inner core modules implement the canonical ABI by hand:
`cabi_realloc`, flattened string parameters, and the `result<string, string>`
return area (a lifted export with indirect results returns a pointer to the
result area; a lowered import takes a trailing return-pointer parameter).
`tests/component.rs` covers echo/roundtrip, log forwarding, workspace reads,
traversal, capability denial, `err` → `GuestError`, invalid JSON, traps, fuel,
epoch timeout, the memory cap, ABI/import validation, lifecycle, coexistence
with core plugins, signing, and a `wit-parser` check that the WIT file matches
the host contract.

## Limits (defaults)

| limit | default |
|---|---|
| fuel per execution | 10,000,000 |
| guest memory | 64 MiB |
| module size | 16 MiB |
| input JSON | 1 MiB |
| output | 4 MiB |
| log entries / total log bytes | 1024 / 64 KiB |
| workspace read | 1 MiB |
| timeout | 5 s (epoch tick 10 ms) |

Fuel exhaustion → `OutOfFuel { fuel }`. Timeout → `Timeout { timeout }`. The
timeout is approximate at `epoch_tick` resolution (a ticker thread increments the
engine epoch; a fresh store gets a deadline of `ceil(timeout / epoch_tick)`
ticks, so it can fire up to one tick early). Fuel is the deterministic primary
limit. Setting `Limits::timeout = None` disables epoch instrumentation entirely
(no ticker thread, no epoch checks); fuel still bounds execution. Logs over
budget are dropped and `logs_truncated` is set; log messages are truncated on a
char boundary when the byte budget is exhausted.

## Public API sketch

```rust
use realwor_plugins::{Capability, HostConfig, PluginHost};

let mut config = HostConfig::default(); // secure defaults: unsigned plugins rejected, no grants, no workspace
config.allow_unsigned = true;           // dev opt-in
config.granted_capabilities = vec![Capability::Log];
let mut host = PluginHost::new(config)?;

let report = host.discover(std::path::Path::new("plugins"))?; // read-only
for plugin in &report.plugins {
    host.load_plugin(&plugin.dir)?;
}
let result = host.execute("com.example.hello", &serde_json::json!({"name": "Realwor"}))?;
println!("{}", result.output);
host.unload_plugin("com.example.hello")?;
```

Main types: `PluginHost`, `HostConfig`, `Limits`, `Manifest`, `Capability`,
`Signature`, `TrustedKeys`, `PluginInfo`, `ExecutionResult`, `LogEntry`,
`LogLevel`, `DiscoveryReport`, `DiscoveredPlugin`, `DiscoveryIssue`,
`PluginError`, `PluginRegistry`, `InstalledPlugin`, `InstallOptions`,
`RegistryListing`, `RegistryIssue`; free functions `discover_plugins`,
`sign_manifest`, `verify_manifest_signature`; error and ABI constants. Full
rustdoc lives in `src/lib.rs`, `src/host.rs` and `src/registry.rs`.

## Plugin registry and installer

`PluginRegistry` manages a plugin directory for the app. Layout:

```text
registry/
  registry.json            <- {"schema_version":1,"plugins":{"<id>":{"enabled":true}}}
  com.example.hello/
    plugin.json            <- copied verbatim from the source
    hello.wasm             <- copied entry (may live in a subdirectory)
```

The directory name of an installed plugin is its manifest `id`. `registry.json`
stores only enabled flags; name/version/capabilities/signature are always read
from the installed `plugin.json`. The metadata file is hidden from discovery
and is rewritten atomically (hidden temp file + `sync_all` + rename).

```rust
use realwor_plugins::{Capability, InstallOptions, PluginRegistry, TrustedKeys};

let mut keys = TrustedKeys::new();
keys.insert_hex("release-key", VERIFYING_KEY_HEX)?;

let mut registry = PluginRegistry::open("plugins-registry")?;
let mut options = InstallOptions::default(); // secure defaults
options.trusted_keys = keys;                 // signed manifests are verified
let installed = registry.install_from_source(source_dir, &options)?;
// installed.enabled == false: fresh installs are disabled by default
registry.set_enabled(&installed.manifest.id, true)?;

let host = registry.open_host(host_config)?; // only enabled plugins are loaded
let result = host.execute(&installed.manifest.id, &serde_json::json!({}))?;

registry.set_enabled(&installed.manifest.id, false)?;
registry.remove(&installed.manifest.id)?;
```

### Install policy

- **Signature verification** is the same as `PluginHost::load_plugin`: a signed
  manifest is verified against `InstallOptions::trusted_keys`; an unsigned one
  requires `allow_unsigned`. A bad signature is never downgraded to "unsigned".
- **Manifest validation** is the existing strict parser: unknown fields,
  invalid ids/SemVer, unknown capabilities and unsafe entry paths are rejected.
- **Entry containment**: `Manifest::resolve_entry` on the canonical source
  directory rejects traversal and symlink escapes; the source `plugin.json`
  itself must be a regular, non-symlink file inside the source directory.
- **Capabilities**: optional `allowed_capabilities` allow-list
  (`CapabilityNotAllowed`); a replacement that adds capabilities versus the
  installed version is refused (`CapabilityEscalation`) unless
  `allow_capability_escalation` is set. Dropping capabilities is always allowed.
- **Size cap**: the entry module must fit `max_module_bytes` (default 16 MiB).
- **No silent overwrite**: an existing id fails with
  `PluginAlreadyInstalled` unless `replace` is set. Replacement only applies to
  a valid installed plugin with the same id (a directory holding a different
  plugin, or a corrupt one, is never clobbered) and preserves the old enabled
  state.
- **Atomic install**: only `plugin.json` and the entry module are copied, into a
  hidden `.staging-*` directory under the registry root. The directory is
  renamed into place, then `registry.json` is updated; if the metadata write
  fails the directory change is rolled back (replacement restores the previous
  copy). Failures before the rename leave no trace, and new installs do not
  inherit stale enabled flags.
- `enable_on_install` (default `false`) enables a fresh install in one step.

### Listing, enable state and hosts

- `list()` returns the usable installed plugins (with `enabled`); `scan()`
  additionally reports invalid directories as `RegistryIssue`s (directory name
  vs manifest id mismatch, broken/symlinked manifests, symlinked plugin dirs,
  unsafe entries). Hidden `.staging-*`/`.backup-*`/`.trash-*` leftovers and
  non-directory files such as `registry.json` are ignored. Directories without
  a `plugin.json` are ignored.
- `set_enabled(id, bool)` rewrites `registry.json` atomically; state survives
  reopening the registry and is the source of truth for hosts. A plugin
  directory present on disk without a metadata entry is treated as disabled.
- `remove(id)` refuses ids that are unsafe (`InvalidManifest`), symlinked or
  mismatched directories; it renames the directory to a hidden trash name,
  drops the metadata entry and only then deletes the moved copy (if the
  metadata write fails the directory is moved back).
- `open_host(config)` creates a `PluginHost` and loads **only enabled**
  plugins; disabled plugins are skipped. `load_enabled_into(&mut host)` does
  the same for an existing host, skipping ids already loaded. The host
  re-validates manifests/signatures and compiles the modules, so its own
  trusted keys / `allow_unsigned` policy still applies (installing unsigned
  and then opening a signature-requiring host fails at load time by design).
  `discover_plugins` pointed directly at the registry root still sees every
  valid plugin directory, enabled or not — use the registry API for the
  filtered view. Disabling is registry policy, not filesystem isolation.
- Registry paths are confined: ids must satisfy `Manifest::validate_id` and
  are not Windows reserved device names (`con`, `nul`, `com1`, ...). Symlinks
  and reparse points at `<registry>/<id>` or its `plugin.json` are refused
  (`RegistryPathEscape` / `InvalidRegistryState`). Metadata is strict,
  versioned JSON (`schema_version`); unknown fields/versions block operations
  fail-closed.

### Registry limitations

- Single-writer assumption: no cross-process lock. Atomic renames prevent
  partial files/directories but not lost updates to `registry.json` under
  concurrent writers.
- Crash recovery: a process killed mid-operation may leave a hidden
  `.staging-*`, `.backup-*`, `.trash-*` directory or `.registry.json.tmp-*`
  file; these are ignored but not automatically cleaned up.
- Files are `sync_all`ed before rename; directory syncing is best effort on
  Unix and skipped on Windows.
- No compilation at install time; an installed invalid module fails
  `open_host` (it stays installed until removed).
- Only `plugin.json` and the entry module are copied; other source files are
  ignored. A host that already compiled a plugin keeps running it after
  `remove` until unloaded/dropped.
- No signature revocation/key rotation; trust is the caller's key list.

## Dependencies

Direct: `wasmtime 51.0.1` (currently stable; features `cranelift`, `runtime`,
`std`, `wat`, `component-model`; default features such as async,
component-model-async, GC, pooling allocator, cache, profiling, threads are
disabled), `serde 1`/`serde_json 1`, `thiserror 2`, `ed25519-dalek 2` (pure
Rust), `hex 0.4`, `semver 1`. Dev only: `tempfile 3`, `wat 1`,
`wit-parser 0.263.0` (already a transitive dependency of Wasmtime's
`component-model` feature; used by the WIT contract test).

Enabling `component-model` adds Wasmtime's WIT toolchain to the build:
`wit-parser`, `wit-component`, `wasm-metadata`, `wasmprinter`,
`wasm-encoder`, `wasmparser`, `wasmtime-internal-wit-bindgen`,
`wasmtime-internal-component-macro` (proc-macro, pulled in by the feature even
though this crate uses the dynamic linker API instead of `bindgen!`),
`encoding_rs`, `indexmap`, `semver`, `id-arena`, `curve25519-dalek` (via
`wasmtime-component-util`'s signing support), and their transitive
dependencies. No async/GC/pooling/cache/profiling features were enabled.

No OpenSSL and no C code is added by this crate, and Ed25519 is pure Rust. One
native-build caveat comes from Wasmtime itself: with the `cranelift` + `runtime`
features (native compiler backend), Wasmtime's build script compiles its small
`src/runtime/vm/helpers.c` through the `cc` crate, so a working C compiler is
required at build time (MSVC on this Windows machine; the build succeeded). The
dependency graph is ~100 packages.

Compile cost measured on this machine (Windows, debug, shared target dir):

- `cargo check -p realwor-plugins` after enabling `component-model`:
  **~71 s** (new WIT crates plus the component-model rebuild of Wasmtime).
- `cargo test -p realwor-plugins --no-run` after enabling `component-model`:
  **16m19s wall** in the session that introduced this feature. That run also
  waited on the shared target-dir lock while other workspace crates were being
  compiled concurrently, so treat it as an upper bound rather than a clean
  cold measurement. Before this change the core-only cold build was ~136 s
  (~2.2 GB of target artifacts, dominated by Wasmtime/Cranelift). Incremental
  rebuilds of the crate and its test fixtures are a few seconds; once the
  dependency graph is built, `cargo test` runs quickly.
  With the dependency graph warm in this session, a rebuild that relinked the
  test binaries after source/fixture edits took **14–25 s** (again on the
  shared target dir); incremental `cargo check` is ~1 s and the test bodies
  themselves run in under a second (the registry suite takes ~12 s because of
  its filesystem fault-injection cases).

Most of the cost is Wasmtime and the WIT crates. The async, GC, pooling
allocator, cache, profiling and threads features remain off; enabling them
would cost more.

## Limitations (explicit, not faked)

- **Two ABIs, one limited WIT world.** Core wasm uses the `realwor_run` ABI
  above; components use `world plugin` (`log`, `read-file`, `run` only).
  Resources, async, streams/futures, GC types and every WASI interface are not
  linked. `PluginError::UnsupportedComponent` is retained for API compatibility
  but is no longer produced by this host: component binaries are hosted, and a
  malformed component produces `Compile`/`InvalidAbi`/`Instantiate` instead.
- **Component output size check happens after lifting.** A component's `ok`
  string is lifted into host memory by Wasmtime before
  `Limits::max_output_bytes` is checked; the guest linear memory holding it is
  still capped by `Limits::max_memory_bytes`, so the transient allocation is
  bounded by that cap. Core output is length-checked before leaving guest
  memory.
- **Component plugins need a matching world.** The host links exactly
  `realwor:plugin/host@0.1.0`; components importing other interfaces (including
  WASI) fail to load. The component's `run` signature is validated statically
  at load, and imports are type-checked once against the host linker.
- **No WASI, threads, networking, or clock.** Plugins (both kinds) cannot spawn
  threads (`threads` feature off), access the network or read files except
  through `workspace.read`. `read_file`/`read-file` does not expose directory
  listing.
- **Stateless per call.** No in-memory state survives between `execute` calls;
  persistent storage would require a future host capability.
- **In-process sandbox.** Isolation is Wasmtime's, not OS process isolation. A
  Wasmtime or host-import bug is in scope for the threat model. Host callbacks
  bounds-check all guest memory accesses.
- **TOCTOU window in `read_file`** between canonicalization and open: the host
  process/user is trusted and plugins cannot create symlinks through this API,
  but a concurrent local process could swap a path. Not a plugin-only attack.
- **Timeout accuracy** is bounded by `epoch_tick`; fuel is deterministic.
- **Signature trust** is only the host's key list (no revocation/rotation).
- **No UI integration.** The registry/installer is a pure-Rust backend with no
  GUI wiring. It has no cross-process lock and does not clean up hidden
  staging/backup/trash leftovers from a crash (see "Registry limitations").

## Tests

Run with:

```text
cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-plugins
```

The suite uses real WAT fixtures (`tests/wat/*.wat`) assembled with `wat` and
loaded from disk as `.wasm` binaries through `PluginHost` — no mocks of Wasmtime
and no network. Coverage:

- `tests/manifest.rs`: schema, ids, SemVer, entry traversal/containment,
  symlink escape, canonical signing bytes.
- `tests/signing.rs`: Ed25519 sign/verify, tamper detection per field, unknown
  key/algorithms, malformed signatures, host policy (unsigned rejected by
  default, tampered rejected even with `allow_unsigned`).
- `tests/discovery.rs`: sorted discovery, hidden dirs, broken manifests, missing
  entries, traversal entries, duplicate ids, discovery-vs-verification split.
- `tests/execution.rs`: call + JSON I/O, input transfer, capability gating
  (undeclared vs ungranted), workspace read success/denial/traversal/absolute/
  symlink escape, read limits, fuel exhaustion, epoch timeout, traps, invalid
  JSON, oversized output, memory cap, log caps, ABI/import validation, invalid
  component header (an empty component fails `InvalidAbi` for missing `run`),
  duplicate load/unload/reload, per-call isolation.
- `tests/component.rs`: component-model fixtures (`tests/wat/component_*.wat`,
  hand-written component text assembled with `wat`) covering echo/roundtrip
  with Unicode, `log` forwarding and denial (declared-only and granted-only),
  workspace read success, traversal rejection, missing/oversized file WIT
  errors, read capability denial, `err` → `GuestError`, invalid JSON output,
  trap, fuel exhaustion, epoch timeout, memory cap on inner core modules,
  header-only/wrong-export/unknown-import/size-limit load failures, lifecycle,
  coexistence with core plugins in one host, manifest/signature policy, and a
  `wit-parser` check that `wit/realwor-plugin.wit` matches the host contract
  (`realwor:plugin/host@0.1.0`, `log`/`read-file` signatures, `run` signature).
- `tests/registry.rs`: install → enable → run → disable → remove roundtrip,
  signature policy (unsigned opt-in, tampered, untrusted key, unknown
  capability, capability allow-list), replace requires opt-in and preserves
  enabled state, capability-escalation refusal/opt-in, failed installs and
  failed replacements leaving no partial state (including a Windows-only
  fault injection that makes the metadata rewrite fail after the directory
  swap and checks both install and replacement are rolled back), symlinked
  entry/manifest and registry-directory escapes (Windows falls back to
  directory junctions when symlink privileges are unavailable), unsafe/reserved
  ids, id/directory mismatch and
  corrupt directories, disabled plugins skipped by `open_host` /
  `load_enabled_into`, reopen persistence, versioned/strict metadata, nested
  entry copy.
- Unit tests in `src/host.rs` and `src/signature.rs`; one doctest.
