use std::path::PathBuf;
use std::time::Duration;

use realwor_installer::update_apply::{apply_staged_update, ApplyOptions};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data_dir: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut timeout = 30u64;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("realwor-update-apply --data-dir <dir> --target <exe> [--timeout-secs N]");
                println!(
                    "Applies <data-dir>/updates/staged-update.bin after verifying SHA-256/size."
                );
                return;
            }
            "--data-dir" => {
                data_dir = Some(PathBuf::from(args.next().unwrap_or_default()));
            }
            "--target" => {
                target = Some(PathBuf::from(args.next().unwrap_or_default()));
            }
            "--timeout-secs" => {
                timeout = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(30);
            }
            other => {
                eprintln!("realwor-update-apply: unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    let Some(data_dir) = data_dir else {
        eprintln!("realwor-update-apply: --data-dir is required");
        std::process::exit(2);
    };
    let Some(target) = target else {
        eprintln!("realwor-update-apply: --target is required");
        std::process::exit(2);
    };
    let options = ApplyOptions {
        data_dir,
        target,
        timeout: Duration::from_secs(timeout),
    };
    match apply_staged_update(&options) {
        Ok(report) => {
            println!(
                "applied update {} to {} ({} bytes, sha256 {})",
                report.version,
                report.target.display(),
                report.bytes,
                report.sha256
            );
        }
        Err(error) => {
            eprintln!("realwor-update-apply: {error}");
            std::process::exit(1);
        }
    }
}
