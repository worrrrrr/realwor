//! Settings tab: provider kind, endpoint, model, API key, permission mode and
//! an honest integration-status list.

use egui::{Frame, Label, RichText, Ui};
use realwor_agent_core::PermissionMode;

use crate::provider::{permission_mode_description, permission_mode_label, ProviderKind};
use crate::state::{AppState, UiAction};
use crate::theme;
use crate::widgets;

/// Draw the Settings tab.
pub fn ui(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    egui::Panel::top("rw_settings_header")
        .frame(crate::panels::tab_header_frame())
        .show(ui, |ui| {
            ui.label(
                RichText::new("Provider, model & permissions")
                    .size(14.0)
                    .strong()
                    .color(theme::TEXT),
            );
            widgets::hint(
                ui,
                "Provider changes apply to the next run. Provider kind, endpoints, model, permission mode, workspace, the update manifest URL and trusted plugin signing public keys are saved to settings.json in the data directory on change. API keys are never written to disk and stay in memory for this process.",
            );
        });

    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("rw_settings_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.set_max_width(880.0);

                    // -- provider -------------------------------------------------
                    widgets::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        widgets::section_label(ui, "Provider");
                        ui.horizontal_wrapped(|ui| {
                            for kind in ProviderKind::ALL {
                                let selected = state.settings.kind == kind;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(kind.label()).size(12.0),
                                    )
                                    .clicked()
                                {
                                    actions.push(UiAction::SelectProvider(kind));
                                }
                            }
                        });
                        ui.add_space(2.0);
                        widgets::hint(ui, provider_description(state.settings.kind));
                        ui.add_space(6.0);

                        let kind = state.settings.kind;
                        let endpoint = state.settings.active_mut();
                        if !kind.is_mock() {
                            labelled_edit(
                                ui,
                                "Base URL",
                                &mut endpoint.base_url,
                                "https://api.example.com/v1",
                                false,
                                true,
                            );
                            if matches!(
                                kind,
                                ProviderKind::OpenAiCompatible | ProviderKind::Anthropic
                            ) {
                                labelled_edit(
                                    ui,
                                    "API key",
                                    &mut endpoint.api_key,
                                    "kept in memory only — never logged",
                                    true,
                                    true,
                                );
                            } else {
                                widgets::hint(
                                    ui,
                                    "Ollama does not need an API key; no key is sent.",
                                );
                                ui.add_space(4.0);
                            }
                        }
                        labelled_edit(
                            ui,
                            "Model",
                            &mut endpoint.model,
                            "model id sent in every ChatRequest",
                            false,
                            true,
                        );
                        if kind.is_mock() {
                            widgets::hint(
                                ui,
                                "MockProvider ignores base URLs and API keys. Try /list or /shell <command> in the chat composer.",
                            );
                        } else if state.settings.validate().is_err() {
                            if let Err(error) = state.settings.validate() {
                                ui.add(
                                    Label::new(
                                        RichText::new(format!("Not ready: {error}"))
                                            .size(11.5)
                                            .color(theme::WARN),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                    });
                    ui.add_space(8.0);

                    // -- permissions ---------------------------------------------
                    widgets::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        widgets::section_label(ui, "Permission mode (realwor-agent-core policy)");
                        ui.horizontal_wrapped(|ui| {
                            for mode in [
                                PermissionMode::ReadOnly,
                                PermissionMode::WorkspaceWrite,
                                PermissionMode::FullAccess,
                            ] {
                                let selected = state.settings.permission_mode == mode;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(permission_mode_label(mode)).size(12.0),
                                    )
                                    .clicked()
                                {
                                    state.settings.permission_mode = mode;
                                }
                            }
                        });
                        widgets::hint(
                            ui,
                            permission_mode_description(state.settings.permission_mode),
                        );
                        widgets::hint(
                            ui,
                            "The mode is read when a run starts; runs already in flight keep the policy they started with. The permission layer is a policy gate, not an OS sandbox.",
                        );
                        if !state.allow_rules.is_empty() {
                            widgets::key_value(
                                ui,
                                "Remembered allow rules",
                                &format!(
                                    "{} (from 'Allow always' answers in this app session)",
                                    state.allow_rules.len()
                                ),
                            );
                        }
                    });
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new("Reset endpoint to defaults"))
                            .on_hover_text("Reset the selected provider's base URL, model and key")
                            .clicked()
                        {
                            actions.push(UiAction::ResetProviderDefaults);
                        }
                        if ui
                            .add(egui::Button::new("Reset all provider settings"))
                            .on_hover_text(
                                "Select the mock provider and reset every endpoint (permission mode kept)",
                            )
                            .clicked()
                        {
                            actions.push(UiAction::ResetAllSettings);
                        }
                    });
                    ui.add_space(8.0);

                    // -- plugins --------------------------------------------------
                    crate::panels::plugins::settings_section(ui, state, actions);
                    ui.add_space(8.0);

                    // -- updates --------------------------------------------------
                    crate::panels::updates::settings_section(ui, state, actions);
                    ui.add_space(10.0);

                    // -- honest integration ledger --------------------------------
                    widgets::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        widgets::section_label(ui, "What is wired in this build");
                        for line in [
                            "Agent loop: realwor-runtime AgentRuntime runs on a worker thread; AgentEvents (text deltas, tool calls/results, permission requests, run lifecycle) are applied to the timeline live.",
                            "Providers: MockProvider (offline, scripted), OpenAI-compatible, Anthropic and Ollama adapters from realwor-providers are selected here; live network calls are not exercised by the UI tests.",
                            "Tools: read_file, write_file, edit_file, list_dir, glob, grep, shell and git are registered with permission plans; the explorer, editor saves, diff and the terminal's one-shot mode call the same realwor-tools implementations.",
                            "Terminal: interactive PTY (ConPTY on Windows, Unix PTY elsewhere) through realwor-terminal; platform shell in the workspace, ANSI/256/truecolor cells with attributes, cursor, scrollback, keyboard input, resize, kill and restart. The one-shot runner stays available as a secondary mode.",
                            "Approvals: runtime Ask decisions block inside ApprovalHandler; the modal answers Allow once / Allow always / Deny and the runtime re-checks deny-wins and the mode ceiling.",
                            "Browser: realwor-web parses HTML, runs scripts, cascades CSS, lays out and rasterizes to a frame displayed as a texture (no webview); its links, location/click navigation and form controls drive a host-side address bar with Back/Forward/Reload/Home history, a clickable links list, and a form controls panel.",
                            "Sessions and history: every session, user/assistant/tool message, run and per-run event stream is persisted to redb through realwor-store; the runtime writes produced messages and events itself (AgentRuntime::run_with_store). On restart the stored events are replayed into the chat timeline.",
                            "Settings: provider kind, endpoints, model, permission mode, workspace and the update manifest URL persist in settings.json (saved on change). API keys are never written to disk; they stay memory-only.",
                            "Plugins: the Settings Plugins section lists/installs/enables/disables/removes plugins through realwor-plugins' PluginRegistry under <data-dir>/plugins (signature policy, staged copies, atomic registry metadata). Trusted Ed25519 signing public keys are managed there and saved in settings.json (install and Run verify signed manifests against them, fail-closed). Run plugin explicitly executes an enabled plugin on a worker thread through the real PluginHost with fuel/timeout/memory limits and capability gating, showing output JSON, captured logs and classified errors; installing or enabling never executes code.",
                            "Updates: the Settings Updates section persists a manifest URL, checks it with realwor-updater on a worker thread, downloads and SHA-256-verifies the target asset, and stages it under <data-dir>/updates without touching the running executable.",
                        ] {
                            ledger_line(ui, "•", theme::SUCCESS, line);
                        }
                        ui.add_space(4.0);
                        widgets::section_label(ui, "Partial / shell only");
                        for line in [
                            "Diff: git diff / git diff --staged parsed into file patches; apply/revert validates SHA-256 base/result hashes, writes atomically, handles add/delete and retains reverted patches for re-apply; comments (add/edit/resolve/delete) are session-only. Staging actions, side-by-side view and multi-revision compare are pending.",
                            "Editor: plain text editing with Save via write_file; syntax highlighting, LSP, multi-cursor, undo history and large/binary file editing are pending.",
                            "Terminal: no text selection/copy, mouse reporting, search, split panes, reflow on resize, sixel/kitty graphics or full job-control UI; scrollback re-fits lines without reflow and the cursor is a static block.",
                            "Plugins: the Run UI grants exactly the selected plugin's declared capabilities (no per-capability revoke or extra grant) and uses the host's default limits rather than per-plugin limit controls; there is no revocation list, transparency log or key rotation beyond adding/removing trusted keys, and plugin execution is core wasm only (no components/WASI/network). Updater: automatic installation of a staged update at startup is not implemented (staging is a verified download only); release signing and an interactive installer remain pending.",
                            "OS keychain storage for API keys, OS sandboxing and multi-window are pending.",
                        ] {
                            ledger_line(ui, "~", theme::WARN, line);
                        }
                    });
                    ui.add_space(8.0);

                    // -- diagnostics ---------------------------------------------
                    widgets::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        widgets::section_label(ui, "Diagnostics");
                        widgets::key_value(
                            ui,
                            "Data directory",
                            &state
                                .data_dir()
                                .map(|path| path.display().to_string())
                                .unwrap_or_else(|| "none (in-memory mode)".to_owned()),
                        );
                        if let Some(path) = state.store_path() {
                            widgets::key_value(ui, "Session store", &path.display().to_string());
                        }
                        if let Some(path) = state.settings_path() {
                            widgets::key_value(ui, "Settings file", &path.display().to_string());
                        }
                        widgets::key_value(ui, "Workspace root", &state.workspace.display().to_string());
                        widgets::key_value(
                            ui,
                            "Sessions",
                            &format!(
                                "{} total · {} running now",
                                state.sessions.len(),
                                state.running_session_count()
                            ),
                        );
                        widgets::key_value(ui, "Open tabs", &state.tabs.len().to_string());
                        widgets::key_value(
                            ui,
                            "Selected provider",
                            &format!(
                                "{} · model {}",
                                state.settings.kind.provider_id(),
                                state.settings.model()
                            ),
                        );
                        widgets::key_value(
                            ui,
                            "UI stack",
                            "egui 0.38 via eframe 0.38 (wgpu backend); no Electron, Tauri, Node or webview",
                        );
                        widgets::key_value(
                            ui,
                            "Persistence",
                            if state.is_persistent() {
                                "redb store + settings.json in the data directory; API keys and remembered allow rules stay in memory (trusted plugin signing keys are public keys saved in settings.json)"
                            } else {
                                "none — sessions, settings and allow rules live in memory only"
                            },
                        );
                        if let Some(error) = &state.persistence_error {
                            widgets::key_value(ui, "Last persistence error", error);
                        }
                    });
                    ui.add_space(8.0);
                });
        });
}

fn ledger_line(ui: &mut Ui, marker: &str, color: egui::Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(marker).size(12.0).color(color).strong());
        ui.add(
            Label::new(RichText::new(text).size(11.5).color(theme::TEXT))
                .wrap()
                .selectable(false),
        );
    });
    ui.add_space(2.0);
}

fn labelled_edit(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    password: bool,
    monospace: bool,
) {
    let label_response = ui.label(RichText::new(label).size(11.5).color(theme::MUTED));
    let mut edit = egui::TextEdit::singleline(value)
        .hint_text(hint)
        .desired_width(f32::INFINITY);
    if password {
        edit = edit.password(true);
    }
    if monospace {
        edit = edit.font(egui::TextStyle::Monospace);
    }
    ui.add(edit).labelled_by(label_response.id);
    ui.add_space(4.0);
}

fn provider_description(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Mock => {
            "Offline scripted provider for demos and tests. It replays queued ProviderEvents through the same runtime loop; no request leaves this machine."
        }
        ProviderKind::OpenAiCompatible => {
            "OpenAiProvider from realwor-providers: Chat Completions with SSE streaming, tool-call deltas and usage. The base URL usually ends with /v1 and may point at any OpenAI-compatible endpoint."
        }
        ProviderKind::Anthropic => {
            "AnthropicProvider from realwor-providers: Messages API with SSE content blocks, tool_use/input_json_delta and usage. Base URL is typically https://api.anthropic.com."
        }
        ProviderKind::Ollama => {
            "OllamaProvider from realwor-providers: native /api/chat with NDJSON streaming and tool calls. Base URL is typically http://localhost:11434."
        }
    }
}
