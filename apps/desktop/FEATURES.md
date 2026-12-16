# Realwor Desktop — full feature ledger

Last verified: 2026-12-16

This file is the written record of the full target scope. It is intentionally
tracked separately from the milestone reports so the goal is visible even while
the new desktop tree is still untracked in Git.

> `apps/desktop/` is currently untracked (`git status` shows `?? apps/desktop/`).
> `git diff --stat` therefore does **not** show the new engine files; it only
> shows edits to already-tracked files such as root `Cargo.toml` and `README.md`.

## Verify commands

```bash
cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-web
cargo test --workspace
git status --short --untracked-files=all -- apps/desktop
```

Current evidence: `realwor-web` 187 tests passed + 1 ignored live HTTPS test
(passed when run with `--ignored`); `realwor-agent-core` 81 tests
passed (78 unit + 2 integration + 1 doc-test); `realwor-tools` 44 tests passed
(9 unit + 35 integration); `realwor-providers` 38 passed + 1 ignored loopback
test (passed when run with `--ignored`); `realwor-runtime` 32 tests passed
(5 unit + 25 integration + 2 doc-tests); `realwor-store` 13 tests passed;
`realwor-ui` + `realwor-desktop` 130 tests passed; `realwor-diff` 8 tests;
`realwor-updater` 4 tests; `realwor-e2e` 1 cross-crate test; `realwor-plugins`
96 tests; `realwor-terminal` 39 tests; `realwor-git` 3 tests; `realwor-editor`
92 tests; `realwor-installer` 5 tests; verified completed crates 773; last full
desktop workspace run 753 passed + 2 ignored (before update-apply helper and
text shaping); UI browser work is in progress; root workspace 248 tests passed.

## Web engine target (own implementation)

No Electron, Tauri, Node/JS runtime, OpenCode, Servo, Blitz, WebKit, Chromium,
Gecko, or system webview is used.

| Capability | Status | Where / notes |
| --- | --- | --- |
| HTML tokenizer, entities, doctype/comment | Foundation done | `crates/realwor-web/src/html.rs`; not full HTML5 tree construction |
| DOM tree + mutation API | Foundation done | `dom.rs`; core nodes, attributes, parent links, create/append/text |
| CSS parser + selectors + cascade | Foundation done | `css.rs`, `style.rs`; type/class/id/descendant/child; no media/attribute/pseudo yet |
| Layout | Foundation done | `layout.rs`; box model, block flow, text wrapping; inline elements flattened |
| Paint/display list | Done foundation | `paint.rs`; backgrounds/borders/text |
| Software rasterizer + PNG | Done foundation | `render.rs`; alpha blending, bitmap placeholder font |
| GPU / wgpu renderer | Pending | separate backend after display list stabilizes |
| Text shaping + real vector fonts | Done foundation (opt-in) | `FontContext` + cosmic-text/rustybuzz shaping + swash anti-aliased glyphs; layout_with_fonts/build_with_fonts; legacy default unchanged; UI not yet opted in |
| Image loading + rendering | Foundation done | PNG decode/fetch, `<img>` layout, paint + rasterizer blit; no JPEG/GIF/WebP/SVG, CSS background-image, srcset or JS-created image fetch yet |
| JS lexer / AST / parser | Extended | `js/{lexer,ast,parser}.rs`; for/for-of/for-in, objects, function expressions/arrows, try/catch/throw/switch, templates, new/typeof/delete |
| JS interpreter | Extended | env/closures/`this`, arrays/strings methods, Math/JSON, Error constructors, update/compound operators; no Promise/fetch/async/classes/modules yet |
| DOM/JS runtime + `<script>` | Extended | `browser.rs`; document/node APIs, script execution, querySelector, innerHTML, arrow listeners capture objects/this |
| DOM events | Partial | `addEventListener` / host-driven `dispatch_event`; no JS dispatchEvent/bubbling |
| Timers/event loop | Extended | timers + microtask checkpoints after scripts/events/timers; Promise reactions run before the next timer; no async/await |
| URL parser | Done foundation | `url.rs` |
| HTTP/1.1 + HTTPS | Extended | `net.rs` + `Client`: http/https, redirects (301/302/303/307/308), cookie jar, gzip/deflate, custom trust; Content-Length/chunked; no HTTP/2/proxy/brotli |
| Resource loading | Partial | `page.rs`; CSS/<script>/`<img>` fetched over http/https; inline `<style>`, external scripts in document order, PNG images; no fonts/media, caching, JS-created image fetch |
| HTTPS/TLS | Done foundation | rustls + webpki-roots + ring; local TLS tests and ignored live example.com test passed; UI Browser accepts HTTPS |
| `fetch`/Promise | Done foundation | Promise `.then/.catch/.finally`, thenables, microtasks; fetch GET/POST, Response text/json, HTTP/HTTPS trust, validation; synchronous transport |
| Browser UI / browser control | Partial | UI displays realwor-web snapshots incl. PNG images, HTML/URL input, HTTP+HTTPS; engine now has link resolution/navigation requests + form controls, but UI has no click/history/form-input integration yet |

## Desktop AI coding agent target

| Capability | Status | Notes |
| --- | --- | --- |
| Native UI shell | Done foundation | `realwor-ui` + `realwor-desktop`: egui 0.38 + eframe 0.38.1 over wgpu (pure Rust) |
| Multi-session tabs + parallel agents | Core done | session tabs + per-session worker threads; sessions/history now persisted through RedbStore |
| Streaming tool calls | Core done | provider adapters + runtime streaming loop + live UI event display |
| Diff review + line comments + apply/revert | Done foundation | `realwor-diff` + UI diff panel: hunks/line numbers/colors, comments, apply/revert with hash/context checks and workspace confinement; comments session-only; no staging UI/rename support |
| Native editor + file tree | Done foundation | explorer + document-backed editor: syntax highlighting, undo/redo, search/replace, auto-indent, bracket match, comments, dirty-close prompt, save via WriteFileTool; no LSP/multi-cursor/code folding |
| Concrete agent tools | Done foundation | `realwor-tools`: read/write/edit/list/glob/grep/shell/git with workspace confinement and tests |
| Terminal/PTY | Done foundation | `realwor-terminal` ConPTY/Unix PTY + VT screen wired into the interactive UI terminal (start/restart/kill/close, scrollback, resize, key/paste input); no selection/copy, mouse reporting or reflow |
| Permission modes + approval flow | Core done | policy + runtime allow/ask/deny gate + approval modal + FIFO queue |
| Session history/search/persistence | Done foundation | redb connected to UI; startup restores sessions/messages/runs/events; sidebar search is linear scan, no Tantivy index |
| Provider/model settings | Done foundation | OpenAI-compatible / Anthropic / Ollama + settings UI; settings.json persists kind/endpoint/model/permission/workspace; API keys memory-only; live network validation pending |
| WASM plugin API | Done foundation | Wasmtime 51 core modules + Component Model/WIT, signing, limits, registry/install/enable/disable/remove + trusted-key UI + explicit Run UI |
| Git integration | Core done | `realwor-git`: status/diff/stage/unstage/commit/branch/log typed API; UI still uses read-only GitTool |
| Packaging + updater | Partial | `realwor-updater` manifest/version/hash/staged install/rollback + Settings→Updates check/download/stage UI; staged update is not auto-installed; signed installer/auto-apply pending |
| Unit/integration/E2E tests | Partial | 584 verified tests incl. headless egui_kittest view tests, real-PTY terminal tests and cross-crate real tool/runtime/redb E2E; OS-level screenshot/E2E pending |

## Agent core (implemented)

`apps/desktop/crates/realwor-agent-core` is now implemented (81 tests):

- typed ids: `SessionId`, `RunId`, `MessageId`, `ToolCallId`,
  `PermissionRequestId`
- `Session` / `Run` / `RunStatus` transition rules and `Usage`
- messages with text, tool-call and tool-result content
- object-safe `Provider` contract (synchronous streaming with cancellation and
  stream sink; default `complete()` aggregation)
- object-safe `Tool` contract with JSON Schema params and cancellation-aware
  `ToolContext`
- permission policy: ReadOnly / WorkspaceWrite / FullAccess ceiling, deny-wins
  rules, allow/deny/allow-always, canonical path containment, Windows
  junction/verbatim path handling
- `AgentEvent` / `EventRecord`, `SessionStore` / `EventStore` traits and
  `InMemoryStore`
- cooperative `CancellationToken`, error types, deterministic timestamp helper

Provider network adapters, concrete tools, persistent storage, runtime loop,
UI and OS sandboxing remain separate pending work. The permission layer is a
policy layer, not an OS sandbox (documented by the implementation).

## Concrete tools (implemented)

`apps/desktop/crates/realwor-tools` now implements eight `Tool`s (44 tests):
`read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`, `shell`,
`git`, plus `all_tools()` / `tool_specs()`.

- workspace path confinement via canonicalization (including Windows junction
  checks), atomic writes, unique-match edit semantics
- bounded output, timeout and cancellation handling for shell; read-only git
  status/diff/log
- limitations: no OS sandbox; shell kills only direct child; outside-workspace
  reads are rejected; glob/grep do not follow symlinks/junctions and do not
  implement `.gitignore` filtering; path checks are not TOCTOU-proof

## Provider adapters (implemented)

`apps/desktop/crates/realwor-providers` implements concrete synchronous
`Provider`s (38 tests + 1 opt-in loopback test):

- OpenAI-compatible Chat Completions (SSE, tool-call deltas, usage, JSON
  fallback)
- Anthropic Messages (SSE content blocks, tool_use/input_json_delta, usage,
  error events)
- Ollama native `/api/chat` (NDJSON, tool calls, options, usage)
- `MockProvider`, `ProviderConfig`, transport seam and `UreqTransport`
  (`ureq` + `rustls` with pure-Rust `ring`; no OpenSSL/native-tls)
- cooperative cancellation, error mapping, no automatic retries

Limitations: no live API validation (all fixtures synthetic/offline; loopback
only for HTTP); cancellation cannot preempt a worker blocked in socket/TLS I/O;
OpenAI legacy function_call/multimodal/n>1, Anthropic thinking/server tools, and
Ollama images/thinking are not covered; HTTP-date Retry-After, proxy/custom CA
settings are not implemented.

## Runtime loop (implemented)

`apps/desktop/crates/realwor-runtime` implements the synchronous agent loop
(32 tests: 5 unit + 25 integration + 2 doc-tests):

- `AgentRuntime` drives `Provider::stream_chat` (never `complete`) and emits
  `AgentEvent`s: text deltas, tool calls/results, permissions, run lifecycle
- tool registry with permission plans and `ApprovalHandler`; deny-wins policy,
  baseline policy check, allow/ask/deny events, and fail-closed default handler
- max-step loop, cancellation checks, terminal `RunFinished`, error tool
  results, and run/message/event persistence through `RunStore`
- IDs from provider are preserved; runtime-invented ids are deterministic

Limitations: no retries/rate-limit backoff, no token budgeting, tools execute
sequentially on the calling thread, no JSON Schema validation in the runtime
(delegated to tools), store writes happen at message/tool completion not
per-delta, approval handlers cannot be interrupted mid-call, and
outside-workspace reads still need a policy decision because `realwor-tools`
self-confines.

## Persistent store (implemented)

`apps/desktop/crates/realwor-store` implements durable `SessionStore` and
`EventStore` with `redb` 5.0.1 (13 tests):

- opens/creates a DB, persists sessions/runs/messages/events across reopen;
- session ordering, run/message insertion order, per-run event sequence and
  `list_events_since`, full session-deletion cascade;
- `close()` surfaces close errors; corrupted/second-open paths return store
  errors; `Send + Sync`;
- `search_messages` is a bounded, case-insensitive **linear substring scan**
  (not a full-text index), newest-first, cap 50 by default.

Limitations: one live writer handle per database file (redb exclusive-writer
default), parent directories must exist, no schema migration/versioning, no
event pruning/compaction, no per-run delete API, linear search cost.

## Native UI shell (implemented foundation)

`apps/desktop/crates/realwor-ui` + `realwor-desktop` (130 tests: 4 desktop unit
+ 41 UI unit + 9 diff review + 11 editor + 2 editor view + 8 persistence +
6 plugin registry/install + 6 plugin keys/runs + 1 plugin run view + 2
plugin/update view + 22 state/command + 4 real-PTY terminal + 4 updater + 10
headless view tests):

- stack: egui 0.38 + eframe 0.38.1 over wgpu (pure Rust; no webview/Electron/
  Tauri/Node/Servo/CEF/OpenCode). GPUI 0.3 was not chosen because the egui
  stack was verified on this Windows host; GPUI/gpui-kit can be revisited.
- panels: top bar, workspace/session sidebar, explorer, tab strip
  (Chat/Browser/Editor/Diff/Terminal/Files/Settings), chat timeline + composer,
  browser preview, editor, diff, terminal, settings, approval modal
- real integration: runtime + MockProvider + real tools, per-session worker
  threads, approval FIFO queue, explorer via ListDirTool, editor save via
  WriteFileTool, diff via GitTool, browser via realwor-web PageLoader +
  BrowserRuntime + software rasterizer; Browser accepts HTTP and HTTPS
- interactive terminal: real PTY per Terminal tab, ANSI 16/256/24-bit colors and
  attrs, monospace cell grid, cursor, scrollback wheel/Page keys, resize,
  keyboard/paste (bracketed paste), Ctrl+C mapped correctly; start/restart/
  kill/close controls; worker-thread polling and bounded shutdown
- diff review workflow: working-tree/staged diffs through realwor-git parsed
  with realwor-diff; per-file hunks/line numbers/colors, path filter, collapsed
  large diffs, comments (add/edit/delete/resolve, file/line anchors), apply/
  revert with base/result SHA-256 preflight and `WriteFileTool`/confined delete,
  conflict display, reverted-patch retention and re-apply, workspace scoping
- editor integration: document-backed editing with lexical syntax highlighting
  (Rust/JS/TS/JSON/TOML/Markdown), line-number gutter, undo/redo, Ctrl+F
  literal find/replace (case/whole-word, replace-all as one undo step),
  auto-indent, bracket-match highlight, comment toggle, dirty/save/reload and
  unsaved-close prompt; save through WriteFileTool
- plugin management (Settings → Plugins): registry under `<data-dir>/plugins`,
  list id/name/version/enabled/capabilities/signature status, install from a
  source directory with unsigned opt-in and replace protection, enable/disable/
  remove, registry errors/success messages; trusted Ed25519 keys (id + hex
  public key) validated/persisted and passed to install/host; explicit Run of
  an enabled plugin with JSON input, output JSON, captured logs, fuel/wall time
  and classified errors via a worker thread; installing/enabling never executes
- updater (Settings → Updates): persisted manifest URL, current version/target
  (build-time target triple), Check (worker thread), available version/notes/
  asset/SHA-256, Download, Stage to `<data-dir>/updates` with verification and
  rollback, Discard; staged update is **not auto-installed** and the running
  executable is never replaced
- durable persistence: `--data-dir` (or per-user default) opens
  `<data-dir>/realwor.redb` before the window; sessions, user turns, runs,
  messages and events are stored/replayed on startup; `settings.json` persists
  provider kind/endpoint/model/permission/workspace. API keys and allow-always
  rules stay in memory only. Sidebar history search uses the linear store scan.
- headless rendered screenshots: `crates/realwor-ui/docs/shell-chat.png`,
  `shell-browser.png`, `shell-approval.png`, `shell-editor.png`

Visibly pending: LSP/diagnostics/completion, forms/navigation UI integration,
OS sandboxing, signed installer, automatic staged-update apply, per-capability
plugin grants, persisted plugin run logs and key rotation/revocation.

## Diff engine (implemented core)

`apps/desktop/crates/realwor-diff` (8 tests) provides:

- unified-diff parser for multiple files/hunks, create/delete `/dev/null`,
  missing-trailing-newline markers, CRLF-preserving application
- context-checked `apply` and reverse `revert`; optional SHA-256 old/new hash
  checks; no filesystem I/O (caller owns workspace confinement)
- `ReviewSet` with anchored comments (file/side/line), resolve/remove

Limitations: no diff generation (GitTool supplies diffs), no fuzzy matching/
offset search, no conflict markers/3-way merge. UI integration now covers
apply/revert/comments; comments are session-only (not persisted), renames are
rejected, binary/mode-only diffs are ignored, and there is no staging UI or
side-by-side view.

## Updater and packaging (implemented core)

`apps/desktop/crates/realwor-updater` (4 tests):

- manifest JSON parse/validation, semver ordering, target asset selection
- SHA-256 + optional size verification, `ureq` + `rustls` + pure-Rust `ring`
- staged install with `.old` backup and rollback; local HTTP manifest/asset test

`apps/desktop/packaging/package.ps1` builds a portable zip with
`package-info.json` (version/target/sha256/size). With `-AssetBaseUrl` it also
copies the raw `.exe` beside the zip and emits `update-manifest-<version>.json`
whose asset SHA-256/size matches `realwor-updater`'s manifest schema. Verified
with the debug binary and `-SkipBuild`; the release build path and a signed
MSI/NSIS installer are not verified. Settings→Updates now checks/downloads/
stages with verification; automatic staged-update apply and release signing
remain pending.

`-IncludeInstaller` adds `realwor-installer.exe` to the bundle. The
`realwor-installer` crate (3 installer tests + 2 update-apply tests) is a
pure-Rust per-user installer:
copy payload exe/docs, write a marker + `.cmd`/`.sh` launcher, optionally copy
the launcher to Desktop/Start Menu, atomic-ish staging + backup/restore, and
marker-checked uninstall. It is unsigned, does not modify the registry or
request elevation, and is not an MSI/NSIS installer.

The same crate now provides `realwor-update-apply` (5 installer tests in
total): it reads the UI's `<data-dir>/updates/staged-update.bin` +
`staged-update.json`, verifies size/SHA-256, retries while the target exe is
locked, swaps the binary with a `.old` backup, and removes the staged record.
`-IncludeInstaller` packages this helper too. The UI does not yet spawn it;
automatic apply-on-exit/restart remains pending.

## Cross-crate E2E (implemented)

`apps/desktop/crates/realwor-e2e` has one integration test that runs the real
`MockProvider` + real `ReadFileTool` + `AgentRuntime` + `RedbStore`, verifies
the tool result is stored, then reopens the database and verifies messages,
runs and events survived. It does not launch the GUI binary or use a live
provider.

## HTTPS/TLS (implemented core)

`realwor-web` now supports `https://` (157 tests + 1 ignored live test):

- `http_get`/`fetch_url` dispatch by scheme; TCP for http, rustls 0.23 with
  pure-Rust `ring` for https; Mozilla roots via `webpki-roots`; custom
  `TrustStore::Custom`/`from_der` seam; `PageLoader` has a `trust` field and
  loads HTTPS documents/CSS/scripts.
- local self-signed CA/leaf tests with `rcgen` cover SNI (DNS vs IP), wrong-host
  rejection, untrusted CA rejection, TLS handshake timeout, chunked/Content-
  Length bodies, HTTP parse errors and scheme rejection; the ignored live
  `https://example.com` test passed when run manually.

Limitations: no proxy/CONNECT, HTTP/2, Basic
auth from userinfo, system cert store, client certs/mTLS, CRL/OCSP, connection
pooling, or whole-request deadline; IP literals use no SNI; IDN is not
punycoded. The UI Browser now accepts `https://`; images/forms/navigation are
still pending.

## Browser HTTP semantics (implemented)

`realwor-web` now has `Client` (document/script/image/fetch use it):

- redirects 301/302/303/307/308, default limit 10: relative/path/scheme-
  relative/absolute Location resolution; loop detection; 303 → GET for
  non-GET/HEAD; 301/302 POST → GET (other methods preserved); 307/308 preserve
  method+body; body headers dropped when body is; cross-origin
  Authorization/Proxy-Authorization/Cookie/Host dropped; final URL exposed in
  `LoadedPage.base_url` and fetch `Response.url`
- cookie jar: Set-Cookie parsing (Path/Domain/Expires/Max-Age/Secure/HttpOnly),
  domain/path matching, expiry, longer-path/creation ordering, shared between
  PageLoader document/CSS/script/image and fetch when the same `Client`/jar is
  used; `BrowserRuntime::with_client` / `set_fetch_client` seam (the UI still
  creates a fresh jar and has not opted in)
- gzip/deflate decode exactly once per `Content-Encoding`; `Accept-Encoding:
  gzip, deflate`; malformed/unsupported encoding errors; low-level
  `http_get`/`fetch_url`/`send` keep raw single-request/no-decode behavior
- `flate2` 1.1 (miniz_oxide backend) added; no new lockfile package

Limitations: no HTTP/2, chunked trailers, CORS, proxy, brotli/zstd,
redirect manual/error, `document.cookie`, public-suffix list, SameSite,
cookie size/count limits, decoded-body cap or Content-Length rewrite; Secure
cookies are accepted from HTTP responses; redirect POST rewriting only covers
POST on 301/302.

## WASM plugin host (implemented core)

`apps/desktop/crates/realwor-plugins` (96 tests):

- strict manifest (safe id/paths, SemVer, relative `.wasm` entry) and discovery
- Ed25519-signed manifests (`ed25519-dalek`), fail-closed trust keys,
  canonical signed payload; unsigned opt-in only
- Wasmtime 51 core wasm modules with explicit host imports: `log` and
  capability-gated `workspace.read`; undeclared/ungranted imports denied
- Component Model/WIT: `realwor:plugin@0.1.0` world (host `log`/`read-file`,
  exported `run(string) -> result<string,string>`), header-detected routing,
  same fuel/epoch/memory/log/read limits + capability gate, validation of
  imports/export signature, component fixtures + registry install→enable→run
- fuel + epoch timeout + guest memory/input/output/log caps; fresh store and
  instance per call; unload/reload behavior
- real WAT fixtures covering capability denial, traversal/symlink/size limits,
  fuel exhaustion, infinite-loop timeout, traps, output limits and invalid ABI
- registry/installer: `PluginRegistry::open`, `install_from_source` (signature/
  capability/size checks, staging + rename, rollback), `set_enabled`, `remove`,
  `list`/`scan`/`get`, `open_host`/`load_enabled_into`; enabled state in
  versioned `registry.json`; disabled plugins skipped; path/junction/reserved-
  name defenses and atomic metadata writes

Limitations: Component Model uses hand-written canonical-ABI fixtures (not
WIT-generated), only sync `string`/`result` functions (no resources, async,
streams/futures or WASI); no threads/network; stateless per-call instances;
epoch timeout is approximate; in-process sandbox only; `read_file` has a TOCTOU
window;
signing trust is a configured key store; Settings→Plugins manages the registry,
trusted keys and explicit plugin execution, but has no per-capability grant UI,
key rotation/revocation or persisted run logs.
Registry has a single-writer assumption (no cross-process lock), crash leftovers
are not auto-cleaned, and rollback after filesystem refusal is best-effort.
Wasmtime's Cranelift runtime compiles a small C helper with `cc` (MSVC required
here); core-only cold debug build ~136 s and ~2.2 GB artifacts; enabling
component-model adds the WIT stack and can make cold builds much longer
(measured ~16 min while waiting on shared target locks; warm relinks 14–25 s).

## Interactive PTY terminal core (implemented)

`apps/desktop/crates/realwor-terminal` (39 tests: 28 unit + 8 real-PTY
integration + 3 doc-tests):

- `PtySession`: spawn ConPTY on Windows / PTY on Unix via `portable-pty 0.9`;
  write input, close input, resize, kill, cancel, wait/timeout, shutdown report,
  bounded `Drop`; `Send + Sync`
- `TerminalScreen` (vte 0.15 + owned screen model): UTF-8, wide CJK cells,
  cursor movement, erase/insert/delete/scroll regions, alt screen, SGR
  16/256/24-bit colors, scrollback, OSC title, replies (CPR/DSR/DA/window
  size) needed by Windows ConPTY
- tests include real ConPTY `cmd.exe` commands, interactive input, ENV/cwd,
  exit status, resize observed by child, kill, close-input, shutdown/drop

Limitations: the core is now wired into the UI terminal panel (the legacy
one-shot runner remains as a secondary mode); no selection/copy, mouse
reporting, sixel/kitty graphics, split panes or reflow on resize; combining/
zero-width marks and grapheme clusters limited; direct child kill only;
detached threads after timed-out shutdown reported via `ShutdownReport`; Unix
tests were not runnable on this Windows host.

## Git write operations (implemented core)

`apps/desktop/crates/realwor-git` (3 tests) exposes typed operations over the
git CLI: status (porcelain + branch), diff (worktree/staged, optional path),
stage/unstage, commit (message via stdin), current branch, branch listing,
branch creation/checkout, and log summaries. Paths are repository-relative and
`..`/absolute paths are rejected; branch names reject leading `-`/`..`/NUL;
no arbitrary command string is accepted. Missing git and command failures are
typed errors.

Limitations: no merge/rebase/cherry-pick/push/pull, no conflict resolution, no
worktree/submodule handling, no OS-level git credential integration; UI still
uses the read-only GitTool and does not yet expose these writes.

## JavaScript language (extended)

`realwor-web` JS front-end/interpreter/interpreter runtime (92 tests total):

- control flow: C-style `for` (block-scoped per-iteration), `for...of` over
  arrays/strings, `for...in` over objects/arrays/strings, `break`/`continue`,
  `switch`/fallthrough, `try`/`catch`/`finally`, `throw`
- objects: literals, shorthand/method shorthand, dot/bracket get/set,
  `delete`, `in`, `hasOwnProperty`, `Object.keys/values/entries`,
  `Array.isArray`
- functions: declarations, function expressions, arrows (expression/block,
  lexical `this`), method receiver `this`, closures, `new`/Error constructors
- operators: prefix/postfix `++`/`--`, compound assignment, `typeof`, `in`,
  `delete`, short-circuit; template literals with `${}` interpolation
- built-ins: Math basics, JSON stringify/parse, parseInt/parseFloat/Number/
  String/Boolean/isNaN/isFinite, common array methods, common string methods
- DOM integration tests use the new syntax (objects, arrows, array methods,
  event listeners) against the real DOM runtime

Limitations: no async/await, XMLHttpRequest, URL, Date,
Map/Set, RegExp, BigInt, generators, classes/prototypes/instanceof, getters/
setters, spread/rest/destructuring/default params, labels, do...while, ternary,
optional chaining/nullish, modules, call/apply/bind. `var` is effectively
block-scoped, `const` reassignment is not enforced, no hoisting/TDZ, limited
ASI, object key order is lexicographic (HashMap), arrays are not sparse,
`sort` is insertion sort, no `window`/`alert`/`localStorage`.

## Promise, microtasks and fetch (implemented)

`realwor-web` now supports Promise/fetch (`js/promise.rs`, `js/fetch.rs`,
interpreter/browser integration; 131 web tests):

- `new Promise(executor)` (also without `new`), `Promise.resolve/reject`,
  `.then(onFulfilled, onRejected)`, `.catch`, `.finally`, thenable assimilation,
  first-settle-wins, self-resolution TypeError, handler throw → derived
  rejection, non-function pass-through; unhandled rejection reported once via
  console capture
- microtask queue in `Interpreter`; checkpoints after `eval`/`run_scripts`
  (even on throw), after each timer callback in `run_event_loop`, and after
  `dispatch_event`; `max_tasks` counts timer callbacks only
- global `fetch(url, options?)`: GET/POST, method token validation, headers
  with CR/LF rejection, string body (GET/HEAD rejected), `timeout` option;
  any HTTP status resolves (`ok` = 200–299); network/scheme/validation errors
  reject with TypeError-like objects
- Response: `ok`, `status`, `statusText`, `url`, `headers.get`,
  `text()`/`json()` returning Promises; JSON parse errors reject
- HTTP/HTTPS via existing trust store; runtime custom trust with
  `with_trust`/`set_fetch_trust`; local HTTP + self-signed HTTPS tests; DOM
  updates in microtasks and microtask-vs-timer ordering tests

Limitations: no `Promise.all/race/allSettled`, no async/await; `.finally` does
not await a returned promise; no subclasses/unhandled-rejection event API.
`fetch` transport is **synchronous** on the JS thread (bounded per-operation
timeout, default 15 s; a trickling server can exceed it; bodies buffered
unbounded) — no AbortController, redirects, CORS, credentials, binary bodies,
FormData/Blob or streaming. Indirect thenable cycles are only partially guarded.

## Browser image support (implemented)

`realwor-web` now loads and renders PNG `<img>` elements end-to-end
(`image.rs` + DOM image status + layout `BoxKind::Image` + paint
`DisplayItem::Image` + rasterizer blit):

- `PageLoader` resolves/fetches `<img src>` over HTTP/HTTPS after CSS/scripts
  (images cannot starve critical resources), caps bytes/pixels and records
  per-node `ImageStatus::{Loaded, Failed}`; failures never fail the page
- PNG decoding: palette/1-2-4-bit grayscale, 16-bit downstrip, `tRNS` alpha,
  first APNG frame; default 8 MiB / 16 MP limits
- layout: CSS width/height, HTML hints, intrinsic dimensions, aspect-ratio
  preservation, alt-text/placeholder fallback, inline atomic images that wrap
  with text, block via `display:block`, margins/borders/padding
- raster: nearest-neighbor scaling, clipping, source-over alpha; broken-image
  placeholder + outline + alt text; vertical glyph clipping
- HTTP response reader has a limited fetch path that aborts after the size cap
- demo: `examples/image_demo.rs` serves HTML/CSS/JS/PNG over local HTTP and
  renders to PNG; verified 520x362 with 1 image, 0 broken

Limitations: **PNG only** (JPEG/GIF/WebP/SVG/BMP become broken images);
no CSS `background-image`, `srcset`/`<picture>`, `data:` URLs, lazy loading,
min/max sizing, object-fit, float or color/gamma/EXIF; images are fetched
before script execution (JS-created/re-pointed `<img>` is not fetched);
no cache; one request per image; inline images are top-aligned (not baseline);
percentage heights treated as auto; nearest-neighbor scaling.

## Text shaping and vector fonts (implemented, opt-in)

`realwor-web` now has `font.rs` + `LayoutEngine::layout_with_fonts` +
`DisplayList::build_with_fonts` + `Frame::draw_shaped_text` (187 tests):

- `FontContext` (empty/system/font file or bytes, add fonts); cosmic-text
  0.14.2/rustybuzz shaping (advance/GPOS kerning/ligatures/UTF-8 clusters,
  script fallback, bidi within a run), swash anti-aliased coverage, metrics
  from ttf-parser, baseline computed from ascent/descent
- `ShapedText`/`ShapedGlyph`/`GlyphRaster`; layout boxes carry shaped runs;
  line breaking uses shaped per-character advances (existing character-based
  rules), final runs shaped as a whole; paint emits `DisplayItem::ShapedText`;
  rasterizer handles vector coverage and missing-glyph bitmap fallback
- bundled OFL `NotoSans-Regular.ttf` (+ `OFL.txt`) for deterministic tests;
  `examples/text_demo.rs` rendered vector text (237 font faces, 17 shaped items)
- **opt-in**: legacy `LayoutEngine::layout`/`DisplayList::build` unchanged;
  empty `FontContext` is pixel-identical to the old pipeline; the UI has not
  adopted the font API yet

Limitations: no word/UAX #14 wrapping or hyphenation, no kerning in wrap
measurement, no shaping across inline boundaries, bidi box order remains LTR;
no synthetic bold/italic, color/emoji rendered as monochrome alpha; per-run
coverage (no atlas/cache); no letter-spacing/text-transform/text-decoration/
text-shadow; font fallback ordering beyond first `font-family` not implemented.

## Native editor core (implemented)

`apps/desktop/crates/realwor-editor` (92 tests: 82 integration + 10 doc-tests,
zero dependencies, no unsafe):

- UTF-8-safe `TextBuffer`; LF/CRLF detection/normalization with atomic CRLF;
  line/column/offset mapping; `EditorDocument` revisions and content-hash dirty
  state (undoing back to saved text is clean again)
- undo/redo with groups, bounded history, redo clearing, selection snapshots;
  multi-selection adjustment through edits
- literal search/replace (case-sensitive/insensitive, whole-word), cached
  revision-aware `SearchSession`, replace-next/all as one undo step
- auto-indent, bracket matching, line-comment toggle
- lexical syntax highlighting for Rust, JavaScript/TypeScript, JSON, TOML and
  Markdown with 23 token kinds; spans cover every byte exactly once

Limitations: no filesystem I/O/file watcher/atomic save/encoding detection; no
LSP/diagnostics/completion/hover; literal search only; auto-indent and
bracket/comment logic are lexical; highlighting is not a parser (JSX/TSX, TS
generics, template interpolation, Markdown subset limited); the core is wired
into the UI editor, but LSP is still absent.

## Links, navigation requests and form controls (implemented subset)

`realwor-web` now has (169 tests):

- link resolution: `<a href>` relative/root/protocol-relative/fragment/query
  targets resolved against the final page URL; unsupported schemes
  (`mailto:`, `javascript:`, `data:`, `ftp:`) and malformed HTTP URLs rejected;
  `Document::links()/href_for()/queue_navigation()/take_navigation()`;
  `a.href` get/set and `document.querySelectorAll('a')`; JS `location`
  (`href/protocol/host/hostname/port/pathname/search/hash/origin`, `assign`,
  `replace`) queues navigation; host click or JS `click()` on an anchor queues
  navigation; `preventDefault()` cancels; `PageLoader::load_link` follows
  through the HTTP client (redirects/cookies/trust)
- form controls: `input` (text/password/checkbox/radio/submit/reset/button/
  hidden + text-like types), `button`, `textarea`, `select`, `option`;
  JS properties `value/checked/selected/selectedIndex/disabled/name/type/
  placeholder/href`; dirty values, radio group behavior, click/input/change
  events, `defaultPrevented`/`preventDefault`; form data helpers
  `Document::form_entries` / `BrowserRuntime::form_entries`; layout/paint
  boxes with labels/placeholders and checkbox/radio markers

Limitations: navigation is **request-only** — the host must drain
`take_navigation_request()` and load the target (no automatic page swap,
history/back/reload, POST submission or `form.submit()`); no event bubbling;
forms have no focus/caret/keyboard typing, `defaultValue`/`defaultChecked`,
fieldset disabled inheritance, form owner association, reset action,
validation, `FormData` or inline `onclick`; no `<base href>`; navigation
components other than href refresh only via host `set_base_url`; select is a
subset; controls are simple boxes with no native dropdown/caret pseudo-classes;
link text is not styled blue/underlined.

## Policy

A feature is marked complete only after:

1. code exists in `apps/desktop` under its own crate/module;
2. tests or a runnable headless check prove the behaviour;
3. the exact command and result are reported;
4. existing root tests remain green (currently 248).
