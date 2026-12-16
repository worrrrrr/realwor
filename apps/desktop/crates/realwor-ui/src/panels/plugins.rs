//! Settings → Plugins: install, list, enable/disable and remove plugins
//! through `realwor_plugins::PluginRegistry` under `<data-dir>/plugins`, manage
//! the trusted Ed25519 signing public keys used for manifest verification, and
//! explicitly Run an enabled plugin on a worker thread through the real
//! `PluginHost`.
//!
//! Installing or enabling a plugin never executes it: only the Run button
//! (which pushes `UiAction::RunPlugin`) starts the worker. The panel reads the
//! result recorded by `PluginsState::poll_execution`.

use egui::{Button, Label, RichText, TextEdit, Ui};
use realwor_plugins::LogLevel;

use crate::plugins::{capabilities_label, signature_label, DEFAULT_RUN_INPUT};
use crate::state::{AppState, UiAction};
use crate::theme;
use crate::widgets;

/// Draw the Plugins section inside the Settings tab.
pub fn settings_section(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    widgets::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_label(ui, "Plugins");
        widgets::hint(
            ui,
            "Manage plugins installed under <data-dir>/plugins with realwor-plugins' registry: install from a local folder, enable/disable and remove. Installing copies only plugin.json and the declared entry .wasm; it never compiles or runs plugin code. Configure trusted Ed25519 signing keys below, and use Run plugin to execute an enabled plugin explicitly.",
        );

        let Some(root) = state.plugins.root().map(|path| path.to_path_buf()) else {
            widgets::hint(
                ui,
                "Plugin management is unavailable in this in-memory session. Start Realwor with a data directory (the desktop binary uses the per-user data directory by default) to enable it.",
            );
            return;
        };
        if root.as_os_str().is_empty() {
            return;
        }
        widgets::key_value(ui, "Registry root", &root.display().to_string());
        if let Some(error) = state.plugins.open_error.clone() {
            ui.add(
                Label::new(
                    RichText::new(format!("Plugin registry unavailable: {error}"))
                        .size(11.5)
                        .color(theme::DANGER),
                )
                .wrap(),
            );
            return;
        }

        ui.add_space(4.0);
        let source_label = ui.label(RichText::new("Plugin source directory").size(11.5).color(theme::MUTED));
        ui.add(
            TextEdit::singleline(&mut state.plugins.source_input)
                .hint_text("local directory containing plugin.json")
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        )
        .labelled_by(source_label.id);
        ui.add_space(4.0);

        ui.checkbox(
            &mut state.plugins.allow_unsigned,
            "Allow unsigned plugin (development only)",
        );
        if state.plugins.allow_unsigned {
            widgets::todo_note(
                ui,
                "Warning: an unsigned manifest is not authenticated. Only install or run plugins from a source you trust; leave this unchecked for ordinary use.",
            );
        }
        ui.checkbox(
            &mut state.plugins.replace_existing,
            "Replace an existing plugin with the same id",
        );
        widgets::hint(
            ui,
            "Existing installations are not overwritten unless Replace is ticked. A replacement keeps the previous enabled state and is refused if it adds capabilities. New installations start disabled. The allow-unsigned opt-in also applies when a plugin is loaded for Run; signed manifests are always verified.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new("Install plugin")).clicked() {
                actions.push(UiAction::InstallPlugin);
            }
            if ui.button("Refresh plugin list").clicked() {
                actions.push(UiAction::RefreshPlugins);
            }
        });

        // -- trusted signing keys ---------------------------------------------
        ui.add_space(6.0);
        widgets::section_label(ui, "Trusted signing keys");
        widgets::hint(
            ui,
            "Signed plugin manifests are verified against these Ed25519 public keys at install time and again when a plugin is loaded for Run. Keys are stored as public keys in settings.json (never private keys or API keys). A signed plugin whose key is unknown or was removed fails closed.",
        );
        let trusted: Vec<(String, String)> = state
            .plugins
            .trusted_keys()
            .iter()
            .map(|(key_id, key_hex)| (key_id.clone(), key_hex.clone()))
            .collect();
        if trusted.is_empty() {
            widgets::hint(
                ui,
                "No trusted signing keys are configured. Signed plugins are refused; only unsigned plugins with the development opt-in above can be used.",
            );
        } else {
            for (key_id, key_hex) in &trusted {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(key_id)
                            .size(12.0)
                            .strong()
                            .monospace()
                            .color(theme::TEXT),
                    );
                    if ui
                        .add(Button::new(format!("Remove key {key_id}")).small())
                        .on_hover_text(format!(
                            "Remove trusted signing key `{key_id}`; signed plugins using it will fail closed"
                        ))
                        .clicked()
                    {
                        actions.push(UiAction::RemoveTrustedPluginKey(key_id.clone()));
                    }
                });
                ui.add(
                    Label::new(
                        RichText::new(key_hex)
                            .monospace()
                            .size(10.5)
                            .color(theme::MUTED),
                    )
                    .wrap()
                    .selectable(true),
                );
            }
        }
        ui.add_space(4.0);
        let key_id_label = ui.label(
            RichText::new("Signing key id")
                .size(11.5)
                .color(theme::MUTED),
        );
        ui.add(
            TextEdit::singleline(&mut state.plugins.key_id_input)
                .hint_text("e.g. release-2026")
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        )
        .labelled_by(key_id_label.id);
        let key_hex_label = ui.label(
            RichText::new("Public key (hex)")
                .size(11.5)
                .color(theme::MUTED),
        );
        ui.add(
            TextEdit::singleline(&mut state.plugins.key_hex_input)
                .hint_text("64 hex characters (32-byte Ed25519 public key)")
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        )
        .labelled_by(key_hex_label.id);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui
                .add(Button::new("Add trusted key"))
                .on_hover_text(
                    "Validate the key id and Ed25519 public key, then add it to the trust store",
                )
                .clicked()
            {
                actions.push(UiAction::AddTrustedPluginKey);
            }
        });

        if let Some(error) = state.plugins.last_error.clone() {
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(format!("Plugin operation failed: {error}"))
                        .size(11.5)
                        .color(theme::DANGER),
                )
                .wrap()
                .selectable(true),
            );
        }
        if let Some(message) = state.plugins.last_message.clone() {
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(message)
                        .size(11.5)
                        .color(theme::SUCCESS),
                )
                .wrap()
                .selectable(true),
            );
        }

        ui.add_space(6.0);
        widgets::section_label(ui, "Installed plugins");
        if state.plugins.installed.is_empty() {
            widgets::hint(ui, "No plugins are installed in this registry.");
        }
        for plugin in &state.plugins.installed {
            let id = plugin.manifest.id.clone();
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&plugin.manifest.name)
                        .size(13.0)
                        .strong()
                        .color(theme::TEXT),
                );
                widgets::badge(
                    ui,
                    format!("v{}", plugin.manifest.version),
                    theme::ACCENT,
                    theme::ACCENT_SOFT,
                );
                if plugin.enabled {
                    widgets::badge(ui, "enabled", theme::SUCCESS, theme::SUCCESS_SOFT);
                } else {
                    widgets::badge(ui, "disabled", theme::MUTED, theme::SURFACE);
                }
                if plugin.signed {
                    widgets::badge(ui, "signed", theme::SUCCESS, theme::SUCCESS_SOFT);
                } else {
                    widgets::badge(ui, "unsigned", theme::WARN, theme::WARN_SOFT);
                }
            });
            widgets::key_value(ui, "Plugin id", &plugin.manifest.id);
            widgets::key_value(ui, "Capabilities", &capabilities_label(plugin));
            widgets::key_value(ui, "Signature", &signature_label(plugin));
            if !plugin.manifest.description.trim().is_empty() {
                widgets::key_value(ui, "Description", plugin.manifest.description.trim());
            }
            widgets::key_value(
                ui,
                "Installed at",
                &plugin.dir.display().to_string(),
            );
            ui.horizontal(|ui| {
                if plugin.enabled {
                    if ui
                        .add(Button::new("Disable"))
                        .on_hover_text(format!("Disable {}", plugin.manifest.id))
                        .clicked()
                    {
                        actions.push(UiAction::SetPluginEnabled {
                            plugin_id: id.clone(),
                            enabled: false,
                        });
                    }
                } else if ui
                    .add(Button::new("Enable"))
                    .on_hover_text(format!("Enable {}", plugin.manifest.id))
                    .clicked()
                {
                    actions.push(UiAction::SetPluginEnabled {
                        plugin_id: id.clone(),
                        enabled: true,
                    });
                }
                if ui
                    .add(Button::new("Remove"))
                    .on_hover_text(format!(
                        "Uninstall {} from the registry",
                        plugin.manifest.id
                    ))
                    .clicked()
                {
                    actions.push(UiAction::RemovePlugin(id.clone()));
                }
            });
            ui.separator();
        }

        if !state.plugins.issues.is_empty() {
            widgets::section_label(ui, "Registry issues");
            for issue in &state.plugins.issues {
                ui.add(
                    Label::new(
                        RichText::new(format!("{}: {}", issue.path.display(), issue.message))
                            .size(11.0)
                            .color(theme::WARN),
                    )
                    .wrap()
                    .selectable(true),
                );
            }
        }

        // -- explicit execution -------------------------------------------------
        ui.add_space(6.0);
        widgets::section_label(ui, "Run plugin");
        widgets::hint(
            ui,
            "Only the Run plugin button executes code: installing or enabling a plugin never runs it. Run loads the selected enabled plugin with the real PluginHost on a worker thread, using the configured trusted keys, the allow-unsigned opt-in, the plugin's declared capabilities and the host's fuel/timeout/memory limits. Output JSON, captured logs and a classified failure (fuel, timeout, denied capability, trap, signature) are shown below.",
        );
        let enabled: Vec<(String, String, String)> = state
            .plugins
            .installed
            .iter()
            .filter(|plugin| plugin.enabled)
            .map(|plugin| {
                (
                    plugin.manifest.id.clone(),
                    plugin.manifest.name.clone(),
                    plugin.manifest.version.clone(),
                )
            })
            .collect();
        if enabled.is_empty() {
            widgets::hint(
                ui,
                "No enabled plugin is available. Enable an installed plugin above to run it.",
            );
        } else {
            ui.label(
                RichText::new("Plugin to run")
                    .size(11.5)
                    .color(theme::MUTED),
            );
            for (id, name, version) in &enabled {
                ui.radio_value(
                    &mut state.plugins.run_plugin_id,
                    id.clone(),
                    format!("{name} (v{version}) · {id}"),
                );
            }
        }
        let input_label = ui.label(
            RichText::new("Plugin input (JSON)")
                .size(11.5)
                .color(theme::MUTED),
        );
        ui.add(
            TextEdit::multiline(&mut state.plugins.run_input)
                .hint_text(DEFAULT_RUN_INPUT)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace)
                .code_editor(),
        )
        .labelled_by(input_label.id);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let can_run = !state.plugins.is_executing()
                && !enabled.is_empty()
                && !state.plugins.run_plugin_id.is_empty();
            if ui
                .add_enabled(can_run, Button::new("Run plugin"))
                .on_hover_text(
                    "Execute the selected enabled plugin with this JSON input on a worker thread",
                )
                .clicked()
            {
                actions.push(UiAction::RunPlugin);
            }
            if let Some(plugin_id) = state.plugins.running_plugin_id() {
                widgets::busy_marker(ui, &format!("running {plugin_id}…"));
            }
        });

        if let Some(record) = state.plugins.last_run.as_ref() {
            ui.add_space(6.0);
            ui.separator();
            widgets::section_label(ui, "Last run");
            widgets::key_value(ui, "Plugin", &record.plugin_id);
            widgets::key_value(ui, "Wall time", &format!("{} ms", record.elapsed.as_millis()));
            match &record.result {
                Ok(result) => {
                    widgets::key_value(ui, "Output", "");
                    widgets::code_block(ui, &pretty_json(&result.output));
                    widgets::key_value(ui, "Logs", &result.logs.len().to_string());
                    if result.logs.is_empty() {
                        widgets::hint(ui, "The plugin emitted no logs.");
                    } else {
                        let logs = result
                            .logs
                            .iter()
                            .map(|log| {
                                format!("{} · {}", log_level_label(log.level), log.message)
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        widgets::code_block(ui, &logs);
                    }
                    if result.logs_truncated {
                        widgets::hint(ui, "Log capture was truncated at the host's log limit.");
                    }
                    widgets::key_value(ui, "Fuel used", &result.fuel_consumed.to_string());
                    widgets::key_value(
                        ui,
                        "Host elapsed",
                        &format!("{:.1} ms", result.elapsed.as_secs_f64() * 1000.0),
                    );
                }
                Err(error) => {
                    ui.add(
                        Label::new(
                            RichText::new(format!(
                                "Plugin run failed · {}: {}",
                                error.kind.label(),
                                error.message
                            ))
                            .size(11.5)
                            .color(theme::DANGER),
                        )
                        .wrap()
                        .selectable(true),
                    );
                    widgets::hint(ui, error.kind.hint());
                }
            }
            widgets::key_value(ui, "Input", &pretty_json(&record.input));
        }
    });
}

/// Pretty-printed JSON for the output/input display; falls back to compact
/// JSON if serialization somehow fails.
fn pretty_json(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// Lowercase label for a captured plugin log level.
fn log_level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Error => "error",
        LogLevel::Warn => "warn",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
    }
}
