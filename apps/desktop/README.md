# Realwor Desktop (pure Rust)

Native desktop AI coding agent for Realwor. No Electron, Tauri, Node/JS runtime,
OpenCode code, or third-party browser engine (no Servo, Blitz, WebKit, Chromium,
Gecko, or system webview).

## Build goals

- own pure-Rust web engine (`crates/realwor-web`) — HTML, DOM, CSS, layout,
  text, rendering, JavaScript, networking, browser UI/control
- native UI shell with sessions, tabs, panels, editor and diff review
- own agent runtime, tool calls, permissions, session storage, plugins
- full desktop packaging and automated tests

This is a long-running project. The first crate being built is the web engine
foundation; milestones are tracked by real tests and build gates, not by
declaring a demo complete.

## Current foundation

`crates/realwor-web` currently has:

- own HTML tokenizer (tags, attributes, comments, doctypes, malformed `<`)
- entity decoding (named, decimal, hexadecimal)
- initial DOM tree builder with void elements and basic nesting
- own CSS parser: rules, declarations, `!important`, comments, at-rule skipping
- selector matcher: type/universal/class/id compounds, descendant and child
  combinators
- cascade/computed-style foundation: specificity, source order, inline style,
  inheritance and a small default display table
- layout foundation: CSS box model (margin/padding/border), auto/explicit
  widths, heights, block flow, text wrapping, deterministic text metrics and
  flattened inline text runs
- color parser and style-to-display-list conversion (backgrounds, borders, text)
- headless software rasterizer with alpha blending and deterministic 8x8
  bitmap text (placeholder until real shaping/vector fonts)
- PNG snapshot writer; same display list can later be consumed by the GPU
  backend
- JavaScript front-end: lexer (keywords, identifiers, numbers, strings,
  operators, comments, templates), AST and recursive-descent parser for
  declarations, blocks, if/while/for/for-of/for-in, switch, try/catch, objects,
  function expressions/arrows, `new`, arrays and operator precedence
- JavaScript tree-walking interpreter: lexical environments, closures,
  `this`, arithmetic/comparison/assignment/updates, functions/recursion,
  arrays/strings + Math/JSON + common array/string methods, exceptions,
  template literals, a minimal `console.log` host object, Promise/microtasks
  and synchronous `fetch` (Response text/json); no async/await, classes or
  modules yet
- DOM/JS browser runtime: `document.getElementById`, `createElement`,
  `createTextNode`, `body`, node `textContent`/`id`/`className`/`tagName`/
  `children`, `getAttribute`/`setAttribute`/`appendChild`, and `<script>`
  execution that mutates the DOM before layout/rendering
- URL parser (scheme, userinfo, host/IPv6, port, path, query, fragment) and
  browser HTTP client (`http://` over TCP, `https://` over rustls 0.23 with
  pure-Rust `ring` + webpki roots/custom trust; redirects, cookie jar,
  gzip/deflate, Content-Length/chunked; no HTTP/2 or proxy)
- page loading: URL join/resolution plus external stylesheet and `<script src>`
  fetching into document order (scripts still execute via `BrowserRuntime`);
  `<img src>` PNG loading/rendering with a DOM image status, intrinsic/explicit
  sizing and broken-image alt fallback (no JPEG/GIF/WebP/SVG or CSS background
  images)
- opt-in real text shaping/vector fonts: `FontContext`, cosmic-text/rustybuzz
  shaping, swash anti-aliased glyphs, bundled OFL NotoSans, `layout_with_fonts`/
  `build_with_fonts`; legacy layout/render default unchanged, UI adoption pending
- timer/event-loop foundation: `setTimeout`, `clearTimeout`, `setInterval`,
  `clearInterval`, scheduled callback queue, deterministic `run_event_loop`
  draining and microtask checkpoints for Promise/fetch reactions
- DOM event listener foundation: `addEventListener` / `removeEventListener`
  on nodes and host-driven `BrowserRuntime::dispatch_event` with event
  `type`/`target`; DOM bubbling, JS-initiated dispatchEvent, and UI event
  wiring are still pending
- selector queries: `document.querySelector` and `document.querySelectorAll`
  using the engine's CSS selector matcher
- `innerHTML` getter/setter with HTML serialization and fragment parsing
- link resolution / navigation requests (`<a href>`, `location`, click)
  and form controls (`input`/`button`/`textarea`/`select`/`option` DOM
  properties, events, form entries, basic rendering); navigation is
  request-only and no form submission/focus/caret yet
- Promise/microtasks (then/catch/finally, thenables, unhandled rejection
  reporting) and synchronous `fetch` (GET/POST, headers/body/timeout, Response
  `text()`/`json()`, redirects/cookies/compression, HTTP/HTTPS trust,
  local-socket tests)
- unit tests for tokenization, entities, DOM parsing, CSS parsing, selectors,
  cascade, layout, painting, rasterization, JS front-end and interpreter
  plus HTTP/HTTPS semantics, page loading, PNG images, Promise/fetch and JS DOM
  APIs (187 tests + 1 ignored live HTTPS test)

`crates/realwor-agent-core` currently has the agent domain model and contracts
(81 tests: 78 unit + 2 integration + 1 doc-test):

- typed ids, session/run/message content, run state transitions and usage
- object-safe provider streaming contract (synchronous with cooperative
  cancellation; no network adapters yet)
- object-safe tool contract with JSON Schema parameters
- permission policy (ReadOnly / WorkspaceWrite / FullAccess, deny-wins rules,
  allow-always, canonical path containment, Windows junction handling)
- `AgentEvent` / event store traits, in-memory store, cancellation token

Verified desktop workspace tests: 306 passed, 1 ignored (the opt-in provider
loopback socket). Run all desktop tests with
`cargo test --manifest-path apps/desktop/Cargo.toml`.

`crates/realwor-tools` implements the concrete agent tools (44 tests):
`read_file`, `write_file`, `edit_file`, `list_dir`, `glob`, `grep`, `shell`,
`git`, with workspace confinement, cancellation, bounded outputs and JSON
schemas. Shell/git are not OS-sandboxed; outside-workspace reads are rejected.

`crates/realwor-providers` implements OpenAI-compatible, Anthropic and Ollama
provider adapters plus a mock provider and transport seam (38 tests, 1 ignored
loopback test). It uses `ureq` + `rustls` with the pure-Rust `ring` provider;
no OpenSSL/native-tls. All provider fixtures are synthetic/offline; no live API
calls were made.

`crates/realwor-runtime` implements the synchronous streaming agent loop,
tool dispatch, permission/approval gate, cancellation, max-step guard and
run/message/event persistence (32 tests: 5 unit + 25 integration + 2 doc-tests).

Verified total for completed crates: 773 tests (web 187 + agent-core 81 +
tools 44 + providers 38 + runtime 32 + store 13 + ui+desktop 130 + diff 8 +
updater 4 + e2e 1 + plugins 96 + terminal 39 + git 3 + editor 92 + installer 5).
Last full desktop workspace run: **753 passed, 2 ignored** (before update-apply
helper and text shaping); UI browser work is in progress.

`crates/realwor-store` implements durable SessionStore/EventStore with
`redb` 5.0.1 (13 tests). Search is a linear substring scan, not a full-text
index; redb allows one live writer handle per DB file by default.

`crates/realwor-ui` + `crates/realwor-desktop` implement the native shell
(130 tests: 4 desktop unit + 41 UI unit + 9 diff review + 11 editor + 2 editor
view + 8 persistence + 6 plugin registry/install + 6 plugin keys/runs + 1
plugin run view + 2 plugin/update view + 22 state/command + 4 real-PTY
terminal + 4 updater + 10 headless view tests):

- stack: **egui 0.38 + eframe 0.38.1 over wgpu** (pure Rust; no webview,
  Electron, Tauri, Node, Servo, CEF, or OpenCode). GPUI 0.3 was rejected for
  the first shell because the egui stack was the verified build on this
  Windows host; GPUI/gpui-kit can be revisited later.
- workspace picker, sessions, tabs (Chat/Browser/Editor/Diff/Terminal/Files/
  Settings), chat timeline + composer, explorer, editor, diff review, terminal,
  provider settings, approval modal with FIFO queue
- real integration: runtime loop with MockProvider/real tools, approval modal,
  parallel per-session worker threads, file tree via `ListDirTool`, editor save
  via `WriteFileTool`, diff via `GitTool`, browser preview via `realwor-web`
  (`PageLoader` → `BrowserRuntime` → layout/paint → software rasterizer);
  Browser accepts HTTP and HTTPS; engine links/forms exist but the UI has not
  yet wired click navigation or form input
- interactive terminal: real PTY per Terminal tab, ANSI colors/attrs, monospace
  grid, cursor, scrollback, resize, keyboard/paste, Ctrl+C, start/restart/
  kill/close, non-blocking worker polling and bounded shutdown
- editor: document-backed typing with syntax highlighting (Rust/JS/TS/JSON/
  TOML/Markdown), line-number gutter, undo/redo, Ctrl+F literal find/replace,
  auto-indent, bracket matching, comment toggle, dirty badge and unsaved-close
  prompt; save via WriteFileTool. No LSP/multi-cursor.
- diff review: working-tree/staged hunks with colors, session comments,
  apply/revert with SHA-256/context checks and workspace-confined writes
- plugin management (Settings → Plugins): registry list with enabled/capability/
  signature status, install from source dir with unsigned opt-in and replace
  protection, enable/disable/remove; trusted Ed25519 keys validated/persisted;
  explicit Run with JSON input, output JSON, captured logs, timing and
  classified errors (worker thread); install/enable never executes
- updater (Settings → Updates): persisted manifest URL, current version/target,
  Check, available notes/asset/SHA-256, Download and Stage into
  `<data-dir>/updates`; staged update is not auto-installed and the running
  executable is never replaced
- durable persistence: `--data-dir` opens `<data-dir>/realwor.redb` before the
  window; sessions, turns, runs, messages and events are restored on startup;
  `settings.json` persists provider config (without API keys), permission mode
  and workspace; history search is a linear store scan
- screenshots: `crates/realwor-ui/docs/shell-chat.png`,
  `shell-browser.png`, `shell-approval.png`, `shell-editor.png`

Visibly pending in the UI (not simulated): LSP/diagnostics/completion,
forms/navigation in browser, OS sandboxing, signed installer, automatic
staged-update apply, per-capability plugin grants, persisted plugin run logs
and key rotation/revocation.

`crates/realwor-diff` parses/applies/reverts unified diffs with context checks,
optional SHA-256 base/result checks and review comments (8 tests). The UI Diff
panel now lists hunks, adds session comments and applies/reverts with hash and
workspace checks; comments are not persisted yet.

`crates/realwor-updater` handles update manifests, semantic version comparison,
asset selection, SHA-256 verification, staged install and rollback (4 tests).
`realwor-update-apply` (in the installer crate) verifies the UI-staged record,
retries on a locked target, swaps the binary with a `.old` backup and removes
the staged record (2 tests). It is not yet spawned automatically by the UI.
`packaging/package.ps1` produced a portable debug zip with `package-info.json`,
an `update-manifest-<version>.json` for `realwor-updater` when
`-AssetBaseUrl` is passed, and (with `-IncludeInstaller`) a pure-Rust
`realwor-installer.exe`. The installer copies the payload, writes a marker/
launcher, optionally copies the launcher to Desktop/Start Menu, and supports
marker-checked uninstall (3 tests). It is unsigned, per-user, does not modify
the registry or request elevation; the release build path and a signed
MSI/NSIS installer are not verified.

`crates/realwor-e2e` runs the real MockProvider + ReadFileTool + AgentRuntime +
RedbStore and verifies persistence across reopen (1 test).

`crates/realwor-plugins` implements a core-Wasm + Component-Model plugin host
+ registry (96 tests):
strict manifests/discovery, Ed25519-signed manifests, capability-gated
`log`/`workspace.read` imports, fuel/epoch/memory/output limits, and real WAT
fixtures. `PluginRegistry` supports install (signature/capability/size checks,
staging/rollback), enable/disable, remove, list and host loading. Component
Model/WIT is supported via a `realwor:plugin@0.1.0` world (sync string/result
only). Plugin management UI now covers trusted keys and explicit execution.

`crates/realwor-terminal` implements the interactive PTY + VT screen core
(39 tests): portable-pty sessions (ConPTY on Windows), input/resize/kill/wait,
terminal snapshot, ANSI screen model and real-PTY integration tests. It is now
wired into the interactive UI Terminal tab (legacy one-shot runner remains as
a secondary mode); selection/copy, mouse reporting and reflow are still pending.

`crates/realwor-git` adds safe typed Git operations (status/diff/stage/unstage/
commit/branch creation/checkout/log) over the git CLI with path/branch argument
validation and 3 tests. The UI GitTool remains read-only.

`crates/realwor-editor` is a zero-dependency editor core (92 tests), now wired
into the UI Editor tab: UTF-8-safe
buffer, CRLF handling, undo/redo groups, multi-selection, literal search/
replace, auto-indent, bracket matching, comment toggle and lexical syntax
highlighting for Rust/JS/TS/JSON/TOML/Markdown. It is not yet wired into the
UI editor (still a plain text area); no LSP.

Run the app:

```bash
cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-desktop -- --workspace <dir>
```

Run its tests with:

```bash
cargo test --manifest-path apps/desktop/Cargo.toml
```

Render the current demo page to PNG:

```bash
cargo run --manifest-path apps/desktop/Cargo.toml --example snapshot
```

Execute a page's `<script>` elements and render the mutated DOM:

```bash
cargo run --manifest-path apps/desktop/Cargo.toml --example browser_demo
```

The root `realwor` workspace excludes `apps/desktop` so the existing workspace
tests stay unchanged while the desktop project grows independently.
