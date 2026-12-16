//! Headless updater integration tests for the desktop UI.
//!
//! A loopback HTTP server (bound to `127.0.0.1:0`) serves the manifest and the
//! artifact; no external network is used. `AppState::open` against a temporary
//! data directory exercises the real `realwor-updater` transport, semver check,
//! SHA-256 verification and staging. The running test executable is never
//! replaced: staging writes only under `<data-dir>/updates/`.

mod support;

use std::fs;
use std::time::{Duration, Instant};

use realwor_ui::state::{AppState, StatusKind, UiAction};
use realwor_ui::update::{current_target, current_version};
use support::{TestDir, UpdateServer, UpdateServerConfig};

fn pump_until(
    state: &mut AppState,
    timeout: Duration,
    mut done: impl FnMut(&AppState) -> bool,
) -> bool {
    let start = Instant::now();
    loop {
        state.pump_backend();
        if done(state) {
            return true;
        }
        if start.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn server_for(payload: &[u8], version: &str, sha256_override: Option<String>) -> UpdateServer {
    UpdateServer::start(UpdateServerConfig {
        version: version.to_owned(),
        target: current_target().to_owned(),
        notes: "Local loopback release notes".to_owned(),
        payload: payload.to_vec(),
        sha256_override,
    })
}

#[test]
fn check_download_verify_stage_and_reopen_use_a_local_http_server() {
    let env = TestDir::new("updater-http");
    let payload = b"realwor-updater-test-artifact-bytes".to_vec();
    let server = server_for(&payload, "99.0.0", None);
    let payload_sha = realwor_updater::sha256_hex(&payload);

    let mut state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");
    assert_eq!(state.update.manifest_url, "");
    let secret = "sk-updater-test-secret-never-persist";
    state.settings.anthropic.api_key = secret.to_owned();

    // Persist the manifest URL (settings.json), then check the real manifest.
    state.update.manifest_url = server.manifest_url.clone();
    state.apply_action(UiAction::CheckForUpdates);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.checking
        }),
        "update check did not finish; status={:?} last_error={:?}",
        state.status.text,
        state.update.last_error
    );
    assert!(
        state.update.last_error.is_none(),
        "check error: {:?}",
        state.update.last_error
    );
    let available = state
        .update
        .available
        .clone()
        .expect("newer version selected");
    assert_eq!(available.version, "99.0.0");
    assert_eq!(
        available.notes.as_deref(),
        Some("Local loopback release notes")
    );
    assert_eq!(available.asset.target, current_target());
    assert_eq!(available.asset.sha256, payload_sha);
    assert_eq!(available.asset.size, Some(payload.len() as u64));
    assert_eq!(
        state.update.checked_url.as_deref(),
        Some(server.manifest_url.as_str())
    );
    assert!(!state.update.up_to_date);

    // The manifest URL is persisted; API keys are still never written.
    let raw = fs::read_to_string(env.data_dir().join("settings.json")).expect("settings.json");
    let settings: serde_json::Value = serde_json::from_str(&raw).expect("settings json");
    assert_eq!(settings["update_manifest_url"], server.manifest_url);
    assert!(!raw.contains(secret), "API key leaked into settings.json");
    assert!(!raw.contains("api_key"), "API key field written: {raw}");

    // Download through realwor-updater; the bytes are SHA-256/size verified.
    state.apply_action(UiAction::DownloadUpdate);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.downloading
        }),
        "update download did not finish; status={:?} last_error={:?}",
        state.status.text,
        state.update.last_error
    );
    assert!(
        state.update.last_error.is_none(),
        "download error: {:?}",
        state.update.last_error
    );
    let downloaded = state.update.downloaded.clone().expect("verified download");
    assert_eq!(downloaded.version, "99.0.0");
    assert_eq!(downloaded.bytes, payload);
    assert_eq!(downloaded.asset.sha256, payload_sha);
    assert_eq!(state.status.kind, StatusKind::Success);

    // Stage: bytes + record live under <data-dir>/updates, nothing else is
    // touched (in particular the running executable).
    state.apply_action(UiAction::StageUpdate);
    let staged = state.update.staged.clone().expect("staged update");
    let updates_dir = env.data_dir().join("updates");
    assert!(
        staged.path.starts_with(&updates_dir),
        "staged path {} must be under {}",
        staged.path.display(),
        updates_dir.display()
    );
    assert_eq!(staged.version, "99.0.0");
    assert_eq!(staged.target, current_target());
    assert_eq!(staged.sha256, payload_sha);
    assert_eq!(staged.bytes, payload.len());
    assert_eq!(fs::read(&staged.path).expect("staged bytes"), payload);
    let record: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(updates_dir.join("staged-update.json")).expect("staged record"),
    )
    .expect("staged record JSON");
    assert_eq!(record["version"], "99.0.0");
    assert_eq!(record["target"], current_target());
    assert_eq!(record["sha256"], payload_sha);
    assert_eq!(record["size"], payload.len() as u64);
    assert!(state.update.last_error.is_none());
    assert!(state
        .update
        .last_message
        .as_deref()
        .unwrap_or("")
        .contains("running executable was not modified"));
    assert_eq!(state.status.kind, StatusKind::Success);
    assert_eq!(
        server.request_count(),
        2,
        "exactly one manifest request and one asset request"
    );
    drop(state);

    // Reopen: the URL and the verified staged update come back, and the
    // in-memory API key is still not restored.
    let mut reopened =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("reopen persistent state");
    assert_eq!(reopened.update.manifest_url, server.manifest_url);
    let restaged = reopened
        .update
        .staged
        .clone()
        .expect("staged update reloaded from disk");
    assert_eq!(restaged.version, "99.0.0");
    assert_eq!(restaged.sha256, payload_sha);
    assert_eq!(
        fs::read(&restaged.path).expect("reloaded staged bytes"),
        payload
    );
    assert!(reopened.settings.anthropic.api_key.is_empty());

    // Discarding removes the staged artifacts.
    reopened.apply_action(UiAction::DiscardStagedUpdate);
    assert!(reopened.update.staged.is_none());
    assert!(!updates_dir.join("staged-update.bin").exists());
    assert!(!updates_dir.join("staged-update.json").exists());
    assert_eq!(reopened.status.kind, StatusKind::Info);
}

#[test]
fn download_rejects_a_sha256_mismatch_and_stages_nothing() {
    let env = TestDir::new("updater-mismatch");
    let payload = b"artifact bytes that do not match the manifest".to_vec();
    // A syntactically valid but wrong SHA-256 for the served bytes.
    let server = server_for(&payload, "99.0.0", Some("0".repeat(64)));

    let mut state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");
    state.update.manifest_url = server.manifest_url.clone();
    state.apply_action(UiAction::CheckForUpdates);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.checking
        }),
        "check did not finish"
    );
    assert!(state.update.available.is_some());

    state.apply_action(UiAction::DownloadUpdate);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.downloading
        }),
        "download did not finish"
    );
    assert!(
        state.update.downloaded.is_none(),
        "mismatching bytes must not be accepted"
    );
    let error = state
        .update
        .last_error
        .clone()
        .expect("hash mismatch error");
    assert!(error.contains("mismatch"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);

    // Staging is refused because there is no verified download.
    state.apply_action(UiAction::StageUpdate);
    assert!(state.update.staged.is_none());
    assert!(state
        .update
        .last_error
        .as_deref()
        .unwrap_or("")
        .contains("Download and verify"));
    let updates_dir = env.data_dir().join("updates");
    assert!(
        !updates_dir.join("staged-update.bin").exists()
            && !updates_dir.join("staged-update.json").exists(),
        "a rejected download must not leave staged artifacts"
    );
}

#[test]
fn check_reports_up_to_date_and_requires_a_verified_download_before_staging() {
    let env = TestDir::new("updater-current");
    let payload = b"same version artifact".to_vec();
    let server = server_for(&payload, current_version(), None);

    let mut state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");
    state.update.manifest_url = server.manifest_url.clone();
    state.apply_action(UiAction::CheckForUpdates);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.checking
        }),
        "check did not finish; last_error={:?}",
        state.update.last_error
    );
    assert!(state.update.available.is_none());
    assert!(state.update.up_to_date);
    assert!(state.update.last_error.is_none());
    assert!(state
        .update
        .last_message
        .as_deref()
        .unwrap_or("")
        .contains("latest version"));
    assert_eq!(server.request_count(), 1, "only the manifest was fetched");

    // No download/stage is possible without an available update.
    state.apply_action(UiAction::DownloadUpdate);
    assert!(state.update.downloaded.is_none());
    assert!(state
        .update
        .last_error
        .as_deref()
        .unwrap_or("")
        .contains("no available update"));
    state.apply_action(UiAction::StageUpdate);
    assert!(state.update.staged.is_none());
    assert!(!env
        .data_dir()
        .join("updates")
        .join("staged-update.bin")
        .exists());
}

#[test]
fn http_error_and_invalid_urls_are_reported_without_downloading() {
    let env = TestDir::new("updater-errors");
    let server = server_for(b"payload", "99.0.0", None);
    let mut state =
        AppState::open(env.data_dir(), Some(env.workspace())).expect("open persistent state");

    // A 404 from the loopback server is reported as a check failure.
    state.update.manifest_url = format!("{}/missing.json", server.base_url);
    state.apply_action(UiAction::CheckForUpdates);
    assert!(
        pump_until(&mut state, Duration::from_secs(15), |state| {
            !state.update.checking
        }),
        "check did not finish"
    );
    assert!(state.update.available.is_none());
    let error = state.update.last_error.clone().expect("HTTP error");
    assert!(error.contains("404"), "error: {error}");
    assert_eq!(state.status.kind, StatusKind::Error);
    drop(server);

    // Non-HTTP URLs are rejected before any network request is started.
    state.update.manifest_url = "ftp://example.invalid/update.json".to_owned();
    state.apply_action(UiAction::CheckForUpdates);
    assert!(
        state
            .update
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("http://"),
        "error: {:?}",
        state.update.last_error
    );
    assert!(!state.update.checking);
}
