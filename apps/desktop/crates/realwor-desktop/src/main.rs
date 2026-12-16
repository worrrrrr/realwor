//! Realwor Desktop — native pure-Rust desktop shell.
//!
//! Launches the durable [`realwor_ui::RealworApp`] in an `eframe` window
//! rendered by wgpu (no webview, Electron, Tauri, Node.js or browser engine).
//!
//! Usage:
//!   realwor-desktop [--workspace <path>] [--data-dir <path>]
//!
//! * `--data-dir` selects where `realwor.redb` (sessions, runs, messages and
//!   event streams via `realwor-store`) and `settings.json` (provider kind,
//!   endpoints, model, permission mode, workspace, update manifest URL and
//!   trusted plugin signing public keys), the plugin registry (`plugins/`) and
//!   staged update downloads (`updates/`) live. Without it the per-user
//!   application data directory is used ([`default_data_dir`]).
//! * `--workspace` overrides the workspace saved in `settings.json`; without
//!   either, the current directory is used.
//!
//! API keys are never written to disk; they stay in memory for this process.

use std::path::PathBuf;

use realwor_ui::state::AppState;
use realwor_ui::storage::default_data_dir;
use realwor_ui::RealworApp;

/// Parsed command-line options.
#[derive(Debug, Default, PartialEq, Eq)]
struct Cli {
    workspace: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    help: bool,
}

fn parse_args<I>(args: I) -> Result<Cli, String>
where
    I: IntoIterator<Item = String>,
{
    let mut cli = Cli::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-w" | "--workspace" => {
                let value = args
                    .next()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| "--workspace requires a path argument".to_owned())?;
                cli.workspace = Some(PathBuf::from(value));
            }
            "-d" | "--data-dir" => {
                let value = args
                    .next()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| "--data-dir requires a path argument".to_owned())?;
                cli.data_dir = Some(PathBuf::from(value));
            }
            "-h" | "--help" => cli.help = true,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(cli)
}

fn print_help() {
    println!(
        "Realwor Desktop {}\n\nUSAGE:\n    realwor-desktop [--workspace <path>] [--data-dir <path>]\n\nOPTIONS:\n    -w, --workspace <path>    Workspace root for the agent, explorer, editor and git diff\n                              (default: workspace saved in <data-dir>/settings.json, else the current directory)\n    -d, --data-dir <path>     Data directory for realwor.redb, settings.json, plugins/ and updates/\n                              (default: platform per-user app data directory:\n                               %APPDATA%\\Realwor on Windows,\n                               ~/Library/Application Support/Realwor on macOS,\n                               $XDG_DATA_HOME/realwor or ~/.local/share/realwor elsewhere)\n    -h, --help                Show this help\n\nEnvironment:\n    RUST_LOG=info             Optional eframe/wgpu log filter (logging not configured by this binary)\n\nPersistence:\n    Sessions, runs, messages and per-run events are stored in <data-dir>/realwor.redb.\n    Provider kind/endpoints/model/permission mode/workspace/update manifest URL and trusted plugin signing public keys are stored in <data-dir>/settings.json.\n    Installed plugins and their enabled flags are stored in <data-dir>/plugins/ (PluginRegistry).\n    Trusted plugin keys are Ed25519 public keys (never private keys). Plugins run only when Run plugin is clicked in Settings -> Plugins.\n    Verified update downloads are staged in <data-dir>/updates/; the running executable is never replaced by the UI.\n    API keys are never written to disk and stay in memory for this process.\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> eframe::Result {
    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("realwor-desktop: {message}\n");
            print_help();
            std::process::exit(2);
        }
    };
    if cli.help {
        print_help();
        return Ok(());
    }

    let data_dir = cli.data_dir.unwrap_or_else(default_data_dir);
    // Open the durable store/settings before creating the window so an open
    // failure is reported on stderr with a non-zero exit instead of a blank
    // window or a panic inside eframe's app creator.
    let state = match AppState::open(&data_dir, cli.workspace) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("realwor-desktop: {error}");
            std::process::exit(1);
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Realwor Desktop")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 640.0]),
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Realwor Desktop",
        options,
        Box::new(move |cc| {
            realwor_ui::theme::install(&cc.egui_ctx);
            Ok(Box::new(RealworApp::from_state(state)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn parses_workspace_and_data_dir_in_either_order() {
        let cli = parse(&["--workspace", "C:\\work", "--data-dir", "C:\\data"]).unwrap();
        assert_eq!(cli.workspace, Some(PathBuf::from("C:\\work")));
        assert_eq!(cli.data_dir, Some(PathBuf::from("C:\\data")));
        assert!(!cli.help);

        let cli = parse(&["-d", "/tmp/data", "-w", "/tmp/ws"]).unwrap();
        assert_eq!(cli.workspace, Some(PathBuf::from("/tmp/ws")));
        assert_eq!(cli.data_dir, Some(PathBuf::from("/tmp/data")));
    }

    #[test]
    fn defaults_leave_both_paths_to_their_fallbacks() {
        let cli = parse(&[]).unwrap();
        assert_eq!(cli, Cli::default());
        assert!(cli.workspace.is_none());
        assert!(cli.data_dir.is_none());
    }

    #[test]
    fn missing_values_and_unknown_arguments_are_errors() {
        assert!(parse(&["--data-dir"]).unwrap_err().contains("--data-dir"));
        assert!(parse(&["--workspace", "  "])
            .unwrap_err()
            .contains("--workspace"));
        assert!(parse(&["--nope"]).unwrap_err().contains("--nope"));
    }

    #[test]
    fn help_flag_is_recognised() {
        assert!(parse(&["--help"]).unwrap().help);
        assert!(parse(&["-h"]).unwrap().help);
    }
}
