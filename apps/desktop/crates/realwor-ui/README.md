# realwor-ui

Native desktop shell for the Realwor AI coding agent, built on **egui 0.38 +
eframe 0.38 over wgpu** (pure Rust; DX12/Vulkan on Windows). No webview,
Electron, Tauri, Node.js, Chromium, Servo or system browser engine is used.

`realwor-desktop` is a thin binary that opens durable state with
`realwor_ui::AppState::open` and launches `RealworApp`, which is constructed
around that state.

## Layout

| Path | Contents |
| --- | --- |
| `src/state.rs` | `AppState`: sessions, tabs, timeline, approval dialog state, commands (`UiAction`), durable-session loading/rebuilding, search. No drawing code. |
| `src/storage.rs` | Data directory resolution, `SharedStore` (`Arc<Mutex<RedbStore>>` implementing `SessionStore` + `EventStore`), and the `settings.json` document. |
| `src/agent.rs` | Worker-thread bridge: real `realwor-runtime::AgentRuntime` (`run_with_store` when persistent), `realwor-providers`, 8 `realwor-tools` with permission plans, blocking `ApprovalHandler` wired to the modal, one-shot shell and HTTP fetch workers. |
| `src/workspace.rs` | File tree (`list_dir`), editor buffers (`write_file` on save), git diff (`git`), terminal tab state (mode + legacy one-shot runner), browser state (realwor-web snapshots). |
| `src/terminal.rs` | Interactive PTY runtime around `realwor-terminal`: background spawn worker, snapshot/scrollback polling, non-blocking close/reaper, key and paste encoding, ANSI palette and cell-style mapping, viewport mapping. |
| `src/provider.rs` | Provider/model/API-key/permission-mode settings. Everything except API keys is persisted in `settings.json`. |
| `src/plugins.rs` | Plugin management and explicit execution state around `realwor_plugins::PluginRegistry` rooted at `<data-dir>/plugins`: install from a local source directory, list, enable/disable, remove, registry issues; trusted Ed25519 signing public keys (validated, persisted in `settings.json`); worker-thread Run of one enabled plugin through the real `PluginHost` with classified errors, output JSON and captured logs. Installing/enabling never executes code. |
| `src/update.rs` | Update check/download/stage state around `realwor_updater`: persisted manifest URL, worker-thread check/download, SHA-256 verification, staged bytes and record under `<data-dir>/updates`, startup reload of a staged update. |
| `src/theme.rs`, `src/widgets.rs` | Dark palette and reusable widgets. |
| `src/panels/` | Sidebar, Explorer/Files, Chat, Browser, Editor, Diff, Terminal, Settings (including the Plugins and Updates sections), tab strip, approval modal. |
| `src/app.rs` | `RealworApp` (`eframe::App`): `logic()` pumps worker messages and flushes settings, `ui()` draws panels and applies actions. |

## Persistence (data directory)

The desktop binary runs with a **data directory**:

* `--data-dir <path>` (or `-d <path>`) selects it.
* Without the flag the per-user application data directory is used:
  * Windows: `%APPDATA%\Realwor` (fallback `%USERPROFILE%\AppData\Roaming\Realwor`)
  * macOS: `~/Library/Application Support/Realwor`
  * Linux/other Unix: `$XDG_DATA_HOME/realwor` (fallback `~/.local/share/realwor`)
  * Last resort: `./.realwor`
* The directory is created on first open. Its exact paths are shown in the
  Settings tab under **Diagnostics**.

The data directory holds:

| File | Contents |
| --- | --- |
| `realwor.redb` | A `realwor-store::RedbStore` (redb, ACID, pure Rust) holding sessions, runs, transcript messages and per-run event streams. |
| `settings.json` | Provider kind, per-provider endpoint (base URL + model), permission mode, workspace root, the optional update manifest URL and trusted plugin signing public keys (`plugin_trusted_keys`, key id → hex public key). Schema version `1`. **Never API keys or private keys.** |
| `plugins/` | The managed plugin registry (`PluginRegistry`): `registry.json` plus one directory per installed plugin (`plugin.json` + entry `.wasm`). Created on open. |
| `updates/` | A staged, verified update download (`staged-update.bin` + `staged-update.json`). Created when an update is staged. |

**What is persisted, and when**

* **Sessions.** Creating a session upserts its `Session` record (with UI-only
  fields such as the `s1` short handle, run counter, auto-title flag and last
  run summary in `Session.metadata`). Title changes and run start/finish upsert
  it again.
* **Messages.** The user turn is written before the worker starts. The runtime
  writes every produced assistant/tool message itself: the worker calls
  `AgentRuntime::run_with_store(spec, &mut store, &mut sink)` with
  `SharedStore`, which implements the runtime's `RunStore` (`SessionStore` +
  `EventStore`) by locking the redb store **per operation** — the lock is never
  held across provider or tool work, so a worker blocked on a model call cannot
  stall the UI thread's persistence writes.
* **Runs and events.** Run lifecycle records and every `AgentEvent` (text
  deltas, tool calls/results, permission requested/resolved, errors, run
  finished) are appended by the runtime through the same store, with per-run
  sequence numbers assigned by `RedbStore`. Infrastructure failures where no
  runtime outcome exists (worker spawn failure, provider/policy setup error,
  panic) mark the run failed in the store from the UI side.
* **Settings.** Provider kind, endpoints, model, permission mode, workspace,
  the update manifest URL and the trusted plugin signing public keys
  (`plugin_trusted_keys`) are saved to `settings.json` on change: after every `UiAction`, after direct
  edits in the Settings tab (flushed at the end of the frame), and on workspace
  change. Writes go to a temp file and are renamed into place.
* **API keys are memory-only.** `SettingsFile` has no key field and is never
  given one; a restart starts with empty keys even though the other settings
  return. No OS keychain is implemented.

**Startup (restart-style reopen)**

`AppState::open(data_dir, workspace_override)` opens the store and settings,
then:

* loads every session in store order; messages from `list_messages`, runs from
  `list_runs`, events from `list_events`;
* rebuilds each session's chat timeline by replaying the stored event stream
  through the same `SessionView::apply_event` the live path uses, using each
  record's timestamp. Runs without events fall back to the canonical
  transcript, and a run that was still active when the process stopped has no
  worker any more (session status `Idle`, `active_run` none);
* selects the newest session and opens its chat tab, plus Browser and Settings;
  `run_counter`, short handles, usage, titles and errors are restored so new
  runs continue at `run_s1_r2`-style ids without colliding;
* restores `settings.json` (if `--workspace` was not passed, the saved
  workspace is used; otherwise the current directory). A CLI `--workspace`
  wins and is saved for the next launch. The update manifest URL is restored
  and a previously staged update under `<data-dir>/updates/` is re-verified and
  shown as staged (it is not installed automatically). Trusted plugin signing
  public keys are restored into the Plugins trust store; invalid entries are
  ignored (never trusted) and reported as a warning while the file is left
  untouched until something changes;
* opens/creates the data directory and store before creating the window, so an
  open failure is printed to stderr and exits non-zero. A corrupt
  `settings.json` is a warning: defaults are used and the file is left
  untouched until a setting changes. A corrupt store fails the open with the
  file path and the underlying error.

**Session deletion and tabs.** The sidebar `×` on a session row deletes it.
The store delete is one cascading commit (session, its runs, messages and
event streams); a store failure leaves the UI untouched. Its chat tabs close,
another tab or session is selected, and the remaining tabs/sessions stay
consistent. Deleting a session with a run in flight is refused until the run
is cancelled (a live worker could otherwise write late records for it).
Deleting the last session leaves no session; the next launch creates a fresh
one.

**History search.** The sidebar search box queries stored messages
case-insensitively (text, tool results, tool-call names and arguments), newest
first, capped at 50 hits; clicking a hit opens its session. This is
`RedbStore`'s **linear scan**, not a full-text index; in-memory mode scans the
loaded transcripts with the same matching rules. An empty query returns no
hits.

**Persistence limitations**

* `RedbStore` uses redb's default exclusive-writer mode: one process (and one
  live handle) owns the database at a time. A restart-style reopen requires the
  previous handle to be closed/dropped.
* No schema migrations beyond the store's JSON compatibility; records must
  match the current `realwor-agent-core` types.
* Settings are a single small JSON document rewritten on change; there is no
  partial write or cross-process merging.
* API keys, "Allow always" permission rules and composer drafts are not
  persisted.
* Search is linear in total stored message bytes (documented in
  `realwor-store`).
* A run interrupted by a crash keeps its partial events/messages but has no
  synthetic `RunFinished`; the UI shows it as idle on reopen.

## What is real

* **Chat runs** go through `realwor-runtime` on a worker thread. `AgentEvent`s
  (text deltas, tool calls/results, permission requests, run lifecycle) are
  applied to the timeline as they arrive and are also persisted through the
  runtime's store path. Nothing is faked.
* **Providers**: `MockProvider` (offline, scripted), OpenAI-compatible,
  Anthropic and Ollama adapters are selectable in Settings. With the mock
  provider, `/list` requests a real `list_dir` tool call and `/shell <cmd>`
  requests a real `shell` tool call.
* **Approvals**: in `Workspace write` mode a shell call pauses inside
  `ApprovalHandler`; the modal answers Allow once / Allow always / Deny and the
  runtime re-checks deny-wins and the mode ceiling. "Allow always" rules are
  remembered for later runs in the same app session (in memory).
* **Persistence**: sessions, transcripts, runs, events and settings survive a
  restart as described above; the UI restores the sidebar, chat tabs and
  timelines from the redb store.
* **Plugins** (Settings → Plugins): install from a local source directory,
  list id/name/version/capabilities/signature status, enable/disable and remove
  through `realwor_plugins::PluginRegistry` under `<data-dir>/plugins`. New
  plugins start disabled; unsigned plugins require an explicit checkbox; existing
  plugins are never overwritten unless *Replace* is ticked; replacements that add
  capabilities are refused. Trusted Ed25519 signing public keys (key id + 64 hex
  characters) are validated by `realwor_plugins::TrustedKeys`, listed with
  add/remove controls and saved in `settings.json`; signed manifests are
  verified against them at install time and again by the host when a plugin is
  loaded for a Run, so a signed plugin fails closed when its key is unknown or
  removed. No private key or API key is ever stored. *Run plugin* explicitly
  executes the selected enabled plugin with JSON input (default `{}`) on a
  worker thread through the real `PluginHost` (installing/enabling never runs
  code): the host grants the plugin's declared capabilities, exposes the
  workspace for `workspace.read`, applies its fuel/timeout/memory limits, and
  the panel shows output JSON, captured logs, fuel used and a classified failure
  (fuel, timeout, denied capability, trap, signature, input). The last run
  result is UI state only and is not persisted across restarts.
* **Updates** (Settings → Updates): the manifest URL is persisted; *Check for
  updates* runs `realwor_updater::Updater` on a worker thread; *Download update*
  verifies SHA-256/size; *Stage update* writes the verified bytes under
  `<data-dir>/updates/` and never replaces the running executable. A staged
  update is re-verified on the next start, but installation is still a manual
  or installer step (automatic startup installation is not implemented).
* **Parallel runs**: every session starts its own worker thread, so several
  sessions can run at once. Approval requests from parallel runs are queued
  FIFO behind the open dialog (nothing is auto-denied); cancelling a queued run
  removes only its own request.
* **Explorer** lists real directories via `list_dir`.
* **Editor** is backed by `realwor-editor`'s `EditorDocument`: typing writes
  directly into the document through an egui `TextBuffer` adapter (UTF-8-safe
  byte offsets, CRLF preserved, auto-indent on Enter, undo/redo with
  Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z and buttons, dirty indicator, line-comment
  toggle for Rust/JS/TS/TOML). The panel renders the core's lexical token spans
  as a theme-coloured `LayoutJob` (Rust, JS, TS, JSON, TOML, Markdown, plain
  text) with line numbers, cursor/selection status, search-match and
  bracket-match highlights. The find/replace bar does literal search with
  case-sensitive / whole-word options, wrapping next/prev, replace and
  replace-all (one undo step). Closing a dirty editor tab opens a prompt
  (Save and close / Discard and close / Cancel), and reload is disabled while
  dirty. Saves go through the `write_file` tool (workspace-confined, atomic).
  Not implemented: LSP/diagnostics/completion, multi-cursor, regex search,
  go-to-line, code folding, incremental highlighting (the whole document is
  re-tokenized from the start when its text changes), and typing runs are not
  coalesced into one undo step.
* **Diff** fetches `git diff` / `git diff --staged` through
  `realwor-git`, parses it with `realwor-diff` into per-file hunks (coloured
  added/removed/context lines with old/new line numbers), and offers a real
  review/apply/revert workflow: SHA-256 base/result hash validation, atomic
  workspace-confined writes through `write_file` (confined delete for
  `/dev/null` patches), rejection of context/hash mismatches, retained
  reverted patches for re-apply, and review comments anchored to file + diff
  side + line (add/edit/resolve/delete, session-only) with counts and line
  markers. Staging actions from the UI, side-by-side view and multi-revision
  compare are still pending.
  **Browser** shows a frame rasterized by the in-house `realwor-web`
  engine (HTML → DOM → JS → CSS → layout → software rasterizer) as a texture.
  URL fetches go through `realwor-web`'s HTTP/1.1 client, including **HTTPS/TLS**
  URLs (rustls with the default trust store) on a worker thread. The address
  bar has Load plus Back/Forward/Reload/Home with a session history; the
  current URL is the final URL after redirects (the base for relative links)
  and the cookie jar is shared by page loads, their resources and page-script
  `fetch`. Navigation requests queued by scripts (`location.href` and anchor
  `click()`) and by host-dispatched link/form clicks are drained and followed
  automatically, with self/visited-URL and depth loop protection. The side
  panel lists resolved `<a href>` targets and dispatches real DOM clicks;
  link clicks on the snapshot are hit-tested against layout boxes. Form
  controls with their current values are shown in a side panel; text-like
  inputs, textareas and single selects are editable there and checkboxes,
  radios and buttons dispatch real DOM click/input/change events. Unsupported
  schemes (`mailto:`, `javascript:`, `data:`, `ftp:`, ...) are rejected before
  network I/O; a failed load keeps the previous snapshot and history position.
  Pending in the canvas: focus/caret/keyboard typing, form submission/POST,
  event bubbling, scrolling interaction and native select dropdowns.
* **Terminal** is a real interactive PTY terminal by default: the platform
  shell (`PtyConfig::shell()`, i.e. `%COMSPEC%`/`cmd.exe` on Windows,
  `$SHELL`/`/bin/sh` elsewhere) starts in the workspace `cwd` through
  `realwor-terminal`'s `PtySession` (ConPTY on Windows, Unix PTY elsewhere).
  The panel paints `TerminalSnapshot` cells in a monospace grid with SGR
  colors (16/256/24-bit), bold/italic/underline/strikethrough/inverse/dim/
  hidden, a cursor and scrollback; it forwards Enter, Backspace, Tab, arrows,
  Home/End, PageUp/Down, F1–F12, Ctrl+letter (including Ctrl+C), text and
  bracketed paste, resizes the PTY when the panel size changes, and offers
  Restart / Kill / Close with status and error display. Spawning happens on a
  worker thread, snapshots are polled, and closing a session cancels the child
  then joins the PTY threads on a reaper thread (bounded). Closing the
  Terminal tab closes the session; dropping the app shuts it down too. The
  legacy one-shot runner (through the `shell` tool on a worker thread) remains
  available via the **One-shot runner** button in the terminal header.
  Not implemented: selection/copy, mouse reporting, search, split panes,
  reflow on resize, sixel/kitty graphics and a full job-control UI.

## Visibly pending (marked in the UI, not simulated)

Diff staging actions, side-by-side view and multi-revision compare; editor
Beyond the Plugins UI described above: per-capability grants/revocations and
per-plugin limit controls, a revocation list/transparency log/key rotation,
component-model/WASI/network plugins, and persistence of the last Run result;
automatic startup installation of a staged update and release signing; browser
canvas focus/keyboard typing and form submission, terminal selection/copy +
mouse reporting + reflow, OS keychain storage for API keys, OS sandboxing.

## Tests

* `cargo test --manifest-path apps/desktop/Cargo.toml -p realwor-ui -p realwor-desktop`
  * unit tests in `state.rs`, `agent.rs`, `provider.rs`, `workspace.rs`,
    `terminal.rs`, `widgets.rs`, `storage.rs` (settings round-trip without API
    keys, data-dir open errors, default path; terminal key/paste encoding,
    ANSI palette and cell styles, viewport/scrollback mapping, runtime
    lifecycle and failure paths) and `panels/editor.rs` (egui TextBuffer
    adapter auto-indent/CRLF/undo behaviour, layout-job token colours,
    fallback layout, bracket pairing, byte/char offset conversion)
  * `tests/state_commands.rs` — 22 headless state/command/integration tests
    (real runtime, tools, worker threads, approval flows, editor save, browser
    raster and HTTPS fetch acceptance, terminal command, parallel runs with
    queued approvals)
  * `tests/diff_review.rs` — 9 headless diff-review integration tests in temp
    git repositories with real files: working-tree revert + retained re-apply,
    staged apply/revert when the working tree is at the base, `/dev/null`
    add/delete handling, SHA-256 and hunk-context mismatch rejection without
    writes, workspace-escape rejection, repository-subdirectory scoping,
    whole-patch blocking on conflicts, comment add/edit/resolve/delete and
    draft anchoring
  * `tests/terminal.rs` — 4 real-PTY integration tests through `AppState`:
    shell round-trip (input/output through shell variable expansion, so the
    marker cannot come from the echoed command line), resize, scrollback
    viewing, typing jumps to the live view, tab close tears the session down;
    kill reports a non-success exit; bounded shutdown joins the PTY threads;
    dropping the app state terminates a live child. Windows runs a real
    `cmd.exe` in ConPTY; Unix runs the platform `/bin/sh`-style shell.
  * `tests/view.rs` — 10 headless `egui_kittest` view tests driving the real
    `RealworApp` through AccessKit (including an interactive terminal tab that
    spawns a real PTY, accepts keyboard events through the focused panel,
    interrupts a foreground command with Ctrl+C, keeps an explicit Close from
    auto-restarting, starts a new shell, and closes with the tab; and a diff tab
    that renders parsed hunks, adds a review comment, reverts and re-applies a
    real file through the panel buttons)
  * `tests/editor.rs` — 11 headless editor-integration tests: document-backed
    typing/undo/redo/auto-indent/UTF-8 edits, legacy `text` mirror folding,
    CRLF preservation through save, literal search/replace with case and
    whole-word options and single-step replace-all undo, language detection and
    token-span coverage, `write_file` save round-trips (including failed
    writes, new nested files and escape confinement), reload, and the
    dirty-close prompt workflow
  * `tests/editor_view.rs` — 2 headless `egui_kittest` editor view tests:
    rendering highlighted Rust (the layouter caches core token spans),
    typing through the focus/event path, undo/redo buttons and
    Ctrl+Z/Ctrl+Y/Ctrl+Shift+Z, Ctrl+F find bar with Next/Prev and Replace
    all, Save writing through `write_file`, and the unsaved-changes close
    prompt (Cancel / Discard and close / Save and close)
  * `tests/persistence.rs` — 8 restart-style tests: temp data directories under
    `apps/desktop/target/realwor-ui-persistence-tests`, real mock-provider
    runs, drop + reopen, direct `RedbStore` inspection for sessions/messages/
    runs/event sequences, settings/workspace restore without API keys, session
    deletion cascade and tab consistency, deletion refusal for running
    sessions, history search, open-error propagation, and the real app
    rendering a restored timeline
  * `tests/plugins.rs` — 6 headless plugin-management tests against temp data
    directories and fixture plugin sources: unsigned install refused by default
    and disabled once allowed, enable/disable/remove persistence across reopen,
    replace protection + preserved enabled state + capability-escalation refusal,
    signed manifests failing closed without trusted keys, invalid sources, and
    in-memory unavailability. The dummy `.wasm` entry is never executed.
  * `tests/plugin_keys_and_runs.rs` — 6 headless tests with real WAT-assembled
    core-wasm plugins, real Ed25519-signed manifests and the real `PluginHost`:
    trusted-key validation/persistence/removal without partial writes, signed
    install failing closed without the key and succeeding then running with it,
    fail-closed host re-verification after key removal, invalid key entries in
    `settings.json` ignored with a warning, Run start validation (disabled
    plugin, invalid JSON, blank input as `{}`), and classified fuel, timeout,
    capability-denied and trap failures plus a successful greeter run.
  * `tests/plugin_run_view.rs` — 1 headless `egui_kittest` view test that adds a
    trusted key, installs a signed plugin, enables it, runs it through the real
    Run button, verifies rendered output/log labels and removes the key through
    the real button.
  * `tests/updater.rs` — 4 headless updater tests with a loopback HTTP server:
    persisted manifest URL, worker-thread check/download, SHA-256 verification,
    staged bytes under the data directory, reopen of the staged update, hash
    mismatch rejection, up-to-date reporting and HTTP/URL errors. No external
    network is used.
  * `tests/plugin_update_view.rs` — 2 headless `egui_kittest` view tests that
    click the real Plugins and Updates buttons in Settings: install error with
    the secure default, allow-unsigned install, enable/remove, and
    check/download/stage against the loopback server.
  * 4 binary argument-parsing tests in `realwor-desktop`
* `cargo build --manifest-path apps/desktop/Cargo.toml -p realwor-desktop`

Windows note:

```powershell
cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-desktop -- --workspace <path> --data-dir <path>
```

`--help` prints the options and the per-platform default data directory. Omit
`--workspace` to use the workspace saved in `settings.json` (or the current
directory on first run); omit `--data-dir` to use the per-user data directory.

## Screenshots

`docs/` contains images rendered by `examples/screenshot.rs` through
egui_kittest's headless wgpu renderer (the same wgpu backend as the real
window) with the same system-font fallback the window installs:

* `docs/shell-chat.png` — sidebar, tab strip, chat timeline, composer and the
  explorer after expanding `src` and opening `src/main.rs` as an editor tab.
* `docs/shell-browser.png` — the Browser tab showing a realwor-web snapshot of
  the built-in sample page.
* `docs/shell-approval.png` — a real `/shell` run paused inside the runtime's
  `ApprovalHandler`, with the permission modal open.

Regenerate with:

```bash
cargo run --manifest-path apps/desktop/Cargo.toml -p realwor-ui --example screenshot
```
