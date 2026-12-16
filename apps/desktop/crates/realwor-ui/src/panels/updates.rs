//! Settings → Updates: persist a manifest URL, check for a newer version,
//! download and SHA-256-verify the asset, and stage it under the data
//! directory without touching the running executable.

use egui::{Button, Label, RichText, TextEdit, Ui};

use crate::state::{AppState, UiAction};
use crate::theme;
use crate::update::{current_target, current_version, UPDATES_DIR_NAME};
use crate::widgets;

/// Draw the Updates section inside the Settings tab.
pub fn settings_section(ui: &mut Ui, state: &mut AppState, actions: &mut Vec<UiAction>) {
    widgets::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::section_label(ui, "Updates");
        widgets::hint(
            ui,
            "Check the update manifest URL with realwor-updater (HTTP/HTTPS, semver comparison), download the asset for this target and verify its SHA-256/size, then stage it in the data directory. The manifest URL is saved in settings.json.",
        );
        widgets::key_value(ui, "Current version", current_version());
        widgets::key_value(ui, "Target", current_target());

        let url_label = ui.label(RichText::new("Update manifest URL").size(11.5).color(theme::MUTED));
        ui.add(
            TextEdit::singleline(&mut state.update.manifest_url)
                .hint_text("https://example.com/update-manifest.json")
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        )
        .labelled_by(url_label.id);
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            let can_check = !state.update.checking && !state.update.downloading;
            if ui
                .add_enabled(can_check, Button::new("Check for updates"))
                .on_hover_text("Fetch the manifest and compare its version with this build")
                .clicked()
            {
                actions.push(UiAction::CheckForUpdates);
            }
            if state.update.checking {
                widgets::busy_marker(ui, "checking manifest…");
            }
            let can_download = state.update.available.is_some()
                && state.update.downloaded.is_none()
                && !state.update.downloading;
            if ui
                .add_enabled(can_download, Button::new("Download update"))
                .on_hover_text("Download the asset and verify its SHA-256 and size")
                .clicked()
            {
                actions.push(UiAction::DownloadUpdate);
            }
            if state.update.downloading {
                widgets::busy_marker(ui, "downloading and verifying SHA-256…");
            }
            let can_stage = state.update.downloaded.is_some();
            if ui
                .add_enabled(can_stage, Button::new("Stage update"))
                .on_hover_text(
                    "Write the verified bytes to <data-dir>/updates without replacing the running executable",
                )
                .clicked()
            {
                actions.push(UiAction::StageUpdate);
            }
        });

        if let Some(error) = state.update.last_error.clone() {
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(format!("Updater error: {error}"))
                        .size(11.5)
                        .color(theme::DANGER),
                )
                .wrap()
                .selectable(true),
            );
        }
        if let Some(message) = state.update.last_message.clone() {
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

        if let Some(available) = &state.update.available {
            ui.add_space(6.0);
            widgets::section_label(ui, "Available update");
            widgets::key_value(ui, "Version", &available.version);
            if let Some(checked) = &state.update.checked_url {
                widgets::key_value(ui, "Checked URL", checked);
            }
            widgets::key_value(ui, "Target", &available.asset.target);
            widgets::key_value(
                ui,
                "Size",
                &available
                    .asset
                    .size
                    .map(|size| format!("{size} bytes"))
                    .unwrap_or_else(|| "not declared in manifest".to_owned()),
            );
            widgets::key_value(ui, "Asset URL", &available.asset.url);
            widgets::key_value(ui, "SHA-256", &available.asset.sha256);
            if let Some(notes) = available.notes.as_deref().map(str::trim) {
                if !notes.is_empty() {
                    widgets::key_value(ui, "Release notes", notes);
                }
            }
        }

        if let Some(downloaded) = &state.update.downloaded {
            ui.add_space(6.0);
            widgets::section_label(ui, "Downloaded and verified");
            widgets::key_value(
                ui,
                "Asset",
                &format!(
                    "version {} · {} bytes · SHA-256 {}",
                    downloaded.version,
                    downloaded.bytes.len(),
                    downloaded.asset.sha256
                ),
            );
            widgets::hint(
                ui,
                "The bytes were verified against the manifest's SHA-256 (and size, when declared) by realwor-updater. Downloading did not write anything outside this process.",
            );
        }

        if let Some(staged) = &state.update.staged {
            ui.add_space(6.0);
            widgets::section_label(ui, "Staged update");
            widgets::key_value(ui, "Staged version", &staged.version);
            widgets::key_value(ui, "Staged target", &staged.target);
            widgets::key_value(ui, "Staged file", &staged.path.display().to_string());
            widgets::key_value(ui, "SHA-256", &staged.sha256);
            widgets::key_value(ui, "Size", &format!("{} bytes", staged.bytes));
            widgets::todo_note(
                ui,
                "Staged for install on the next start (restart Realwor). The running executable was not modified. Automatic installation of a staged update at startup is not implemented in this build, so apply the staged file on the next start with your installer (or manually) and restart.",
            );
            if ui.button("Discard staged update").clicked() {
                actions.push(UiAction::DiscardStagedUpdate);
            }
        }

        match state.data_dir() {
            Some(data_dir) => {
                widgets::key_value(
                    ui,
                    "Updates directory",
                    &data_dir.join(UPDATES_DIR_NAME).display().to_string(),
                );
            }
            None => {
                widgets::hint(
                    ui,
                    "This in-memory session can check and download, but staging needs a data directory.",
                );
            }
        }
        if state.update.up_to_date && state.update.last_error.is_none() {
            widgets::hint(
                ui,
                format!(
                    "No newer version than {} was found for target {}.",
                    current_version(),
                    current_target()
                ),
            );
        }
    });
}
