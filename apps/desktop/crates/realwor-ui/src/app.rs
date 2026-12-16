//! `RealworApp`: the `eframe::App` implementation that composes the panels.
//!
//! `eframe` 0.38 splits a frame into [`RealworApp::logic`] (pump worker
//! messages, request repaints) and [`RealworApp::ui`] (draw). Both run in the
//! real window and in headless `egui_kittest` tests via
//! `Harness::builder().build_eframe(...)`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{Frame, Margin, Ui};

use crate::panels;
use crate::state::{AppState, TabKind, TerminalMode, UiAction};
use crate::theme;

/// Root eframe application.
pub struct RealworApp {
    state: AppState,
    actions: Vec<UiAction>,
}

impl RealworApp {
    /// Create the app on an eframe creation context, installing the theme.
    pub fn new(cc: &eframe::CreationContext<'_>, workspace: PathBuf) -> Self {
        theme::install(&cc.egui_ctx);
        Self::from_state(AppState::new(workspace))
    }

    /// Open the app around durable state in `data_dir`, restoring sessions,
    /// history and settings (the desktop binary uses this). `workspace` is the
    /// optional `--workspace` override; `None` uses the workspace saved in
    /// `<data_dir>/settings.json`, falling back to the current directory.
    pub fn open(
        cc: &eframe::CreationContext<'_>,
        data_dir: impl AsRef<Path>,
        workspace: Option<PathBuf>,
    ) -> Result<Self, String> {
        theme::install(&cc.egui_ctx);
        Ok(Self::from_state(AppState::open(data_dir, workspace)?))
    }

    /// Construct around an existing state (used by tests and possible future
    /// embedding). The theme is installed by [`RealworApp::new`].
    pub fn from_state(state: AppState) -> Self {
        Self {
            state,
            actions: Vec::new(),
        }
    }

    /// Read the application state.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Mutate the application state (tests, keyboard shortcuts, embedding).
    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    /// Apply queued worker messages without drawing a frame.
    pub fn pump(&mut self) {
        self.state.pump_backend();
    }

    /// Draw the whole shell into `ui` (used by `eframe` and by tests).
    pub fn draw(&mut self, ui: &mut Ui) {
        // Keep the PTY snapshot current even when a caller drives `draw`
        // directly without the eframe `logic` hook.
        self.state.poll_terminal();
        self.state.refresh_history_search();
        let Self { state, actions } = self;

        // Top bar.
        egui::Panel::top("rw_top_bar")
            .frame(Frame::NONE)
            .show(ui, |ui| panels::top_bar(ui, state, actions));

        // Status bar (bottom, full width).
        egui::Panel::bottom("rw_status_bar")
            .frame(Frame::NONE)
            .show(ui, |ui| panels::status_bar(ui, state, actions));

        // Left sidebar: workspace + sessions.
        egui::Panel::left("rw_sidebar")
            .resizable(true)
            .default_size(250.0)
            .min_size(200.0)
            .max_size(380.0)
            .frame(
                Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::same(10)),
            )
            .show(ui, |ui| panels::sidebar::ui(ui, state, actions));

        // Right explorer: file tree.
        egui::Panel::right("rw_explorer")
            .resizable(true)
            .default_size(250.0)
            .min_size(180.0)
            .max_size(420.0)
            .frame(
                Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::same(10)),
            )
            .show(ui, |ui| panels::explorer::panel_ui(ui, state, actions));

        // Central area: tab strip + active tab content.
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG))
            .show(ui, |ui| {
                panels::tab_strip(ui, state, actions);
                let active = state.active_tab().cloned();
                match active {
                    Some(tab) => match &tab.kind {
                        TabKind::Chat { session_id } => {
                            panels::chat::ui(ui, state, session_id, actions)
                        }
                        TabKind::Browser => panels::browser::ui(ui, state, actions),
                        TabKind::Editor { .. } => panels::editor::ui(ui, state, tab.id, actions),
                        TabKind::Diff => panels::diff::ui(ui, state, actions),
                        TabKind::Terminal => panels::terminal::ui(ui, state, actions),
                        TabKind::Files => panels::explorer::files_tab_ui(ui, state, actions),
                        TabKind::Settings => panels::settings::ui(ui, state, actions),
                    },
                    None => panels::no_tabs(ui, state, actions),
                }
            });

        // Approval dialog overlays the shell while a run is blocked.
        panels::approval_modal(ui, state, actions);
        // Unsaved-editor prompt overlays the shell when a dirty editor tab is closed.
        panels::editor::unsaved_close_modal(ui, state, actions);

        // Apply collected actions after layout (state changes become visible on
        // the next frame; the caller requests a repaint).
        if !actions.is_empty() {
            let drained: Vec<UiAction> = std::mem::take(actions);
            for action in drained {
                state.apply_action(action);
            }
            ui.ctx().request_repaint();
        }
        // Save settings edited directly in text fields / permission buttons.
        state.save_settings_if_changed();
    }
}

impl eframe::App for RealworApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.pump_backend();
        self.state.refresh_history_search();
        self.state.save_settings_if_changed();
        if self.state.is_busy() {
            // Worker threads cannot wake egui themselves; poll while work is in
            // flight and apply events on the UI thread.
            ctx.request_repaint_after(Duration::from_millis(40));
        } else if self.state.terminal_runtime.is_active() {
            // The PTY reader fills the screen on its own thread; poll it on a
            // timer so new output is painted promptly while the Terminal tab
            // is visible (and check for exit at a low rate when it is not).
            let visible = matches!(
                self.state.active_tab().map(|tab| &tab.kind),
                Some(TabKind::Terminal)
            ) && self.state.terminal.mode == TerminalMode::Interactive;
            ctx.request_repaint_after(Duration::from_millis(if visible { 16 } else { 250 }));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}
