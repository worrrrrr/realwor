use std::path::{Path, PathBuf};
use std::process::ExitCode;

use realwor_installer::{
    default_install_dir, desktop_executable_name, install, launcher_name, uninstall, InstallOptions,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("realwor-installer: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut payload_dir: Option<PathBuf> = None;
    let mut install_dir: Option<PathBuf> = None;
    let mut shortcuts = true;
    let mut replace = false;
    let mut uninstall_flag = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--payload-dir" => {
                payload_dir = Some(PathBuf::from(
                    args.next().ok_or("--payload-dir needs a path")?,
                ));
            }
            "--install-dir" => {
                install_dir = Some(PathBuf::from(
                    args.next().ok_or("--install-dir needs a path")?,
                ));
            }
            "--no-shortcuts" => shortcuts = false,
            "--replace" => replace = true,
            "--uninstall" => uninstall_flag = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let install_dir = install_dir.unwrap_or_else(default_install_dir);
    if uninstall_flag {
        uninstall(&install_dir).map_err(|error| error.to_string())?;
        println!("uninstalled {}", install_dir.display());
        return Ok(());
    }
    let payload_dir = match payload_dir {
        Some(path) => path,
        None => std::env::current_exe()
            .map_err(|error| format!("finding installer executable: {error}"))?
            .parent()
            .map(Path::to_path_buf)
            .ok_or("installer executable has no parent directory")?,
    };
    let report = install(
        &InstallOptions::new(&payload_dir, &install_dir)
            .with_shortcuts(shortcuts)
            .with_replace(replace),
    )
    .map_err(|error| error.to_string())?;
    println!(
        "installed Realwor Desktop to {}",
        report.install_dir.display()
    );
    println!("executable: {}", report.executable.display());
    println!("launcher: {}", report.launcher.display());
    for shortcut in &report.shortcuts {
        println!("shortcut: {}", shortcut.display());
    }
    Ok(())
}

fn print_help() {
    println!("Realwor Desktop per-user installer");
    println!();
    println!("USAGE:");
    println!("    realwor-installer [--payload-dir <dir>] [--install-dir <dir>] [--no-shortcuts] [--replace]");
    println!("    realwor-installer --uninstall [--install-dir <dir>]");
    println!();
    println!("OPTIONS:");
    println!(
        "    --payload-dir <dir>   directory containing {} (default: installer directory)",
        desktop_executable_name()
    );
    println!(
        "    --install-dir <dir>   target folder (default: {})",
        default_install_dir().display()
    );
    println!(
        "    --no-shortcuts        do not copy {} to Desktop/Start Menu",
        launcher_name()
    );
    println!("    --replace             replace a non-empty unmarked install directory");
    println!("    --uninstall           remove a marker-bearing install directory");
    println!();
    println!("This installer is unsigned and per-user; it does not modify the registry or request elevation.");
}
