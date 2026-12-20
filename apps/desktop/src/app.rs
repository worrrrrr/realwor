//! Desktop runtime orchestration: server ownership, single-instance reuse and
//! app-window lifecycle.

use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use agent::AgentEngine;
use agent_core::AppConfig;

use crate::cli::Args;
use crate::instance::{self, Acquisition, LockGuard};
use crate::log::Log;
use crate::net;
use crate::paths::AppPaths;
use crate::window;

pub fn run(args: Args) -> Result<(), String> {
    let paths = AppPaths::resolve(&args)?;
    let log = Log::new(paths.log_file.clone());
    log.info(&format!(
        "Personal Agent Desktop {} starting (data: {}, workspace: {})",
        env!("CARGO_PKG_VERSION"),
        paths.data_dir.display(),
        paths.workspace.display()
    ));
    match run_inner(&args, &paths, &log) {
        Ok(()) => Ok(()),
        Err(error) => {
            log.error(&error);
            Err(error)
        }
    }
}

fn run_inner(args: &Args, paths: &AppPaths, log: &Log) -> Result<(), String> {
    match instance::acquire(&paths.lock_file)? {
        Acquisition::Existing(port) => {
            let url = url_for(port);
            log.info(&format!(
                "found a running Personal Agent server at {url}; reusing it"
            ));
            if args.check {
                crate::console::print(&format!("OK {url}\n"));
                return Ok(());
            }
            if args.no_open {
                crate::console::print(&format!(
                    "Personal Agent Desktop is already running at {url}\n"
                ));
                return Ok(());
            }
            let browser = window::resolve_browser(args.browser.as_deref())?;
            let mut child = window::launch_app_window(&browser, &url, &paths.browser_profile)?;
            let status = child
                .wait()
                .map_err(|error| format!("failed while waiting for the app window: {error}"))?;
            log.info(&format!("app window closed ({status})"));
            Ok(())
        }
        Acquisition::Owner(guard) => run_owned(args, paths, log, guard),
    }
}

fn run_owned(args: &Args, paths: &AppPaths, log: &Log, guard: LockGuard) -> Result<(), String> {
    let requested_port = args.port.unwrap_or(0);
    let bind_address = format!("127.0.0.1:{requested_port}");
    let listener = TcpListener::bind(&bind_address)
        .map_err(|error| format!("cannot bind local API address {bind_address}: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("cannot read the local API address: {error}"))?
        .port();

    let mut config = AppConfig::default();
    config.home = paths.data_dir.clone();
    config.workspace = paths.workspace.clone();
    config.host = "127.0.0.1".to_string();
    config.port = port;
    if let Some(provider) = &args.provider {
        config.provider = provider.clone();
    }
    let engine = AgentEngine::open(config)
        .map_err(|error| format!("cannot open the Personal Agent data store: {error}"))?;
    let server_log = log.clone();
    let server_thread = thread::spawn(move || {
        let engine = Arc::new(engine);
        if let Err(error) = api::serve_listener(engine, listener) {
            server_log.error(&format!("API server stopped: {error}"));
        }
    });
    wait_for_health(port, &server_thread)?;
    guard.record_port(port)?;

    let url = url_for(port);
    log.info(&format!("local API and workspace are ready at {url}"));
    if args.check {
        crate::console::print(&format!("OK {url}\n"));
        return Ok(());
    }
    if args.no_open {
        crate::console::print(&format!(
            "Personal Agent Desktop server running at {url}\nData directory: {}\nWorkspace: {}\nPress Ctrl+C to stop.\n",
            paths.data_dir.display(),
            paths.workspace.display()
        ));
        park_forever();
    }

    let browser = window::resolve_browser(args.browser.as_deref())?;
    log.info(&format!(
        "opening the app window with {}",
        browser.display()
    ));
    let mut child = window::launch_app_window(&browser, &url, &paths.browser_profile)?;
    let status = child
        .wait()
        .map_err(|error| format!("failed while waiting for the app window: {error}"))?;
    log.info(&format!("app window closed ({status})"));
    Ok(())
}

fn wait_for_health(port: u16, server_thread: &thread::JoinHandle<()>) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if net::health_ok(port) {
            return Ok(());
        }
        if server_thread.is_finished() {
            return Err(
                "the API server stopped during startup; inspect desktop.log for details"
                    .to_string(),
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "the API server on port {port} did not become ready within 10 seconds; inspect desktop.log"
    ))
}

fn url_for(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn park_forever() -> ! {
    loop {
        thread::park();
    }
}
