//! Native UI shell for the Realwor desktop AI coding agent.
//!
//! `realwor-ui` is a pure-Rust, immediate-mode desktop UI built on
//! **egui 0.38 + eframe 0.38 over wgpu**. It contains no webview, Electron,
//! Tauri, Node.js or browser engine: the only "browser" in the app is the
//! in-house `realwor-web` engine rasterizing HTML/CSS/JS to a frame that is
//! uploaded as a texture.
//!
//! # Modules
//!
//! * [`state`] — sessions, tabs, chat timeline, approval dialog state and
//!   commands (`AppState`, `UiAction`). No drawing code; fully unit-testable.
//! * [`agent`] — worker-thread bridge to the real agent stack:
//!   `realwor-runtime::AgentRuntime`, `realwor-providers`, `realwor-tools`.
//! * [`workspace`] — file tree (`list_dir`), editor buffers backed by
//!   `realwor-editor`'s `EditorDocument` (`write_file` on save), terminal tab
//!   state, the legacy one-shot shell (`shell`) and browser snapshots
//!   (`realwor-web`).
//! * [`diff_review`] — git diff review/apply/revert: `realwor-git` fetch,
//!   `realwor-diff` parsing/hashes, SHA-256-validated apply/revert through
//!   `write_file` (and a confined delete), retained reverted patches and
//!   session review comments (`ReviewSet`).
//! * [`terminal`] — interactive PTY runtime (`realwor-terminal`): background
//!   spawn/reader threads, snapshot polling, scrollback view, key/paste
//!   encoding, ANSI palette mapping and lifecycle (close/restart/kill).
//! * [`provider`] — provider / model / permission settings.
//! * [`plugins`] — plugin management state backed by
//!   `realwor_plugins::PluginRegistry` under `<data-dir>/plugins`: install /
//!   enable / disable / remove, trusted Ed25519 signing public keys persisted
//!   in `settings.json`, and explicit worker-thread execution of one enabled
//!   plugin through the real `PluginHost` (classified errors, output JSON and
//!   captured logs). Installing or enabling never executes plugin code.
//! * [`update`] — update check/download/stage state backed by
//!   `realwor_updater`.
//! * [`storage`] — durable redb store (`realwor-store`) and the JSON settings
//!   file in the per-user data directory.
//! * [`theme`], [`widgets`] — palette and reusable widgets.
//! * [`panels`] — the egui panels (sidebar, explorer, chat, browser, editor,
//!   diff, interactive PTY terminal + one-shot runner, files, settings).
//! * [`app`] — `RealworApp`, the `eframe::App` implementation launched by the
//!   `realwor-desktop` binary.
//!
//! # Honesty policy
//!
//! Every feature is either wired to the real stack or visibly marked as
//! pending in the panel that would host it. The mock provider is labelled as
//! offline/scripted everywhere it appears; nothing streams fake data.

pub mod agent;
pub mod app;
pub mod diff_review;
pub mod panels;
pub mod plugins;
pub mod provider;
pub mod state;
pub mod storage;
pub mod terminal;
pub mod theme;
pub mod update;
pub mod widgets;
pub mod workspace;

pub use app::RealworApp;
pub use state::{AppState, SessionStatus, StatusKind, TabId, TabKind, UiAction};
