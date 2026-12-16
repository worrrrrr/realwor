//! Update check / download / stage state for the Settings → Updates section.
//!
//! Network work is delegated to `realwor_updater::Updater` on a worker thread
//! (the UI thread only polls the result through `AppState::pump_backend`). The
//! manifest URL is persisted in `settings.json` by [`crate::storage`].
//!
//! # Staging
//!
//! `StageUpdate` never touches the running executable. It re-verifies the
//! downloaded bytes (SHA-256 and the optional size) and writes them with
//! `realwor_updater::install_bytes` to a **staged target** under
//! `<data-dir>/updates/` next to a `staged-update.json` record. The record is
//! written atomically; if that write fails the updater's
//! [`realwor_updater::rollback_install`] restores the previous staged bytes.
//! Nothing in this build applies a staged update automatically: the panel tells
//! the user it must be installed on the next start / by the installer.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use realwor_updater::{
    compare_versions, install_bytes, rollback_install, verify_asset, AvailableUpdate,
    DownloadedUpdate, UpdateAsset,
};
use serde::{Deserialize, Serialize};

/// Directory under the data directory that holds staged update artifacts.
pub const UPDATES_DIR_NAME: &str = "updates";
/// Fixed name of the staged artifact. It is deliberately independent of the
/// manifest version/target strings so untrusted metadata cannot influence the
/// path.
pub const STAGED_UPDATE_BYTES_FILE: &str = "staged-update.bin";
/// Metadata written next to the staged artifact.
pub const STAGED_UPDATE_RECORD_FILE: &str = "staged-update.json";

/// Version of this build (`CARGO_PKG_VERSION`), shown in the Updates panel and
/// compared against the manifest version.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Rust target triple of this build (for example `x86_64-pc-windows-msvc`),
/// injected by `build.rs`. It matches the `target` values written by
/// `packaging/package.ps1` into update manifests.
pub fn current_target() -> &'static str {
    env!("REALWOR_TARGET")
}

/// A verified update sitting in `<data-dir>/updates/`, waiting for a restart /
/// installer. The running executable is not modified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedUpdate {
    /// Manifest version of the staged update.
    pub version: String,
    /// Target the bytes were built for.
    pub target: String,
    /// Asset URL recorded in the manifest.
    pub asset_url: String,
    /// Lowercase hex SHA-256 that the bytes matched at staging time.
    pub sha256: String,
    /// Size of the staged bytes.
    pub bytes: usize,
    /// Path of the staged artifact inside the data directory.
    pub path: PathBuf,
}

/// On-disk record for [`StagedUpdate`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StagedUpdateRecord {
    version: String,
    target: String,
    asset_url: String,
    sha256: String,
    size: u64,
}

fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(UPDATES_DIR_NAME)
}

fn record_path(data_dir: &Path) -> PathBuf {
    updates_dir(data_dir).join(STAGED_UPDATE_RECORD_FILE)
}

fn bytes_path(data_dir: &Path) -> PathBuf {
    updates_dir(data_dir).join(STAGED_UPDATE_BYTES_FILE)
}

/// Re-verify the downloaded bytes and stage them under `<data-dir>/updates/`
/// together with a metadata record. Returns an error string suitable for the UI
/// on any failure (`realwor_updater::verify_asset` is called again, so a
/// tampered in-memory download cannot be staged).
pub fn stage_downloaded(
    data_dir: &Path,
    downloaded: &DownloadedUpdate,
) -> Result<StagedUpdate, String> {
    let sha256 = verify_asset(&downloaded.asset, &downloaded.bytes)
        .map_err(|error| format!("the update failed SHA-256/size verification: {error}"))?;

    let dir = updates_dir(data_dir);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;

    let target = bytes_path(data_dir);
    // Use the updater's atomic-ish file install for the non-running staged
    // target (it writes a temp file and renames, keeping a `.old` backup of a
    // previous staged artifact).
    let outcome = install_bytes(&target, &downloaded.bytes, &sha256).map_err(|error| {
        format!(
            "could not write the staged update to {}: {error}",
            target.display()
        )
    })?;

    let record = StagedUpdateRecord {
        version: downloaded.version.clone(),
        target: downloaded.target.clone(),
        asset_url: downloaded.asset.url.clone(),
        sha256: sha256.clone(),
        size: downloaded.bytes.len() as u64,
    };
    if let Err(error) = write_record(&record_path(data_dir), &record) {
        // Restore the previous staged artifact (or remove the new one when
        // there was nothing to restore) so a failed marker write cannot leave a
        // half-staged update.
        if outcome.backup_path.is_some() {
            let _ = rollback_install(&outcome);
        } else {
            let _ = fs::remove_file(&target);
        }
        return Err(error);
    }

    Ok(StagedUpdate {
        version: downloaded.version.clone(),
        target: downloaded.target.clone(),
        asset_url: downloaded.asset.url.clone(),
        sha256,
        bytes: downloaded.bytes.len(),
        path: target,
    })
}

fn write_record(path: &Path, record: &StagedUpdateRecord) -> Result<(), String> {
    let mut json = serde_json::to_string_pretty(record)
        .map_err(|error| format!("could not serialize staged update metadata: {error}"))?;
    json.push('\n');
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, json)
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("could not replace {}: {error}", path.display())
    })?;
    Ok(())
}

/// Load and verify the staged update under `<data-dir>/updates/`.
///
/// Returns `Ok(None)` when no record exists, an error when a record exists but
/// its bytes are missing or no longer match the recorded SHA-256/size.
pub fn load_staged(data_dir: &Path) -> Result<Option<StagedUpdate>, String> {
    let record_path = record_path(data_dir);
    let text = match fs::read_to_string(&record_path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "could not read staged update metadata {}: {error}",
                record_path.display()
            ))
        }
    };
    let record: StagedUpdateRecord = serde_json::from_str(&text).map_err(|error| {
        format!(
            "staged update metadata {} is invalid: {error}",
            record_path.display()
        )
    })?;
    let path = bytes_path(data_dir);
    let bytes = fs::read(&path)
        .map_err(|error| format!("could not read staged update {}: {error}", path.display()))?;
    let asset = UpdateAsset {
        target: record.target.clone(),
        url: record.asset_url.clone(),
        sha256: record.sha256.clone(),
        size: Some(record.size),
    };
    verify_asset(&asset, &bytes).map_err(|error| {
        format!(
            "staged update {} failed verification: {error}",
            path.display()
        )
    })?;
    Ok(Some(StagedUpdate {
        version: record.version,
        target: record.target,
        asset_url: record.asset_url,
        sha256: record.sha256,
        bytes: bytes.len(),
        path,
    }))
}

/// Remove staged artifacts (record, bytes and the previous `.old` backup).
/// Missing files are ignored.
pub fn discard_staged(data_dir: &Path) -> Result<(), String> {
    let dir = updates_dir(data_dir);
    for name in [
        STAGED_UPDATE_RECORD_FILE.to_owned(),
        STAGED_UPDATE_BYTES_FILE.to_owned(),
        format!("{STAGED_UPDATE_BYTES_FILE}.old"),
    ] {
        let path = dir.join(name);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not remove {}: {error}", path.display())),
        }
    }
    Ok(())
}

/// UI state of the updater (Settings → Updates).
#[derive(Debug)]
pub struct UpdateState {
    /// Manifest URL edited in the panel and persisted in `settings.json`.
    pub manifest_url: String,
    /// Newer version found by the last successful check, if any.
    pub available: Option<AvailableUpdate>,
    /// Downloaded and SHA-256-verified bytes of [`Self::available`].
    pub downloaded: Option<DownloadedUpdate>,
    /// Verified staged update under the data directory, if any.
    pub staged: Option<StagedUpdate>,
    /// A manifest check is running on a worker thread.
    pub checking: bool,
    /// A download is running on a worker thread.
    pub downloading: bool,
    /// The last successful check found no newer version.
    pub up_to_date: bool,
    /// URL whose result is currently displayed (the manifest URL at check time).
    pub checked_url: Option<String>,
    /// Most recent updater failure, displayed by the panel.
    pub last_error: Option<String>,
    /// Most recent updater notice, displayed by the panel.
    pub last_message: Option<String>,
    /// Sequence number of the latest check (stale worker results are dropped).
    pub(crate) check_seq: u64,
    /// Sequence number of the latest download.
    pub(crate) download_seq: u64,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            manifest_url: String::new(),
            available: None,
            downloaded: None,
            staged: None,
            checking: false,
            downloading: false,
            up_to_date: false,
            checked_url: None,
            last_error: None,
            last_message: None,
            check_seq: 0,
            download_seq: 0,
        }
    }
}

impl UpdateState {
    /// Create the updater state and pick up a previously staged update from
    /// `<data_dir>/updates/`. A staged artifact that is no longer newer than
    /// this build is discarded; staging never modifies the running executable.
    pub fn open(data_dir: &Path) -> Self {
        let mut state = Self::default();
        match load_staged(data_dir) {
            Ok(Some(staged)) => {
                let newer = compare_versions(&staged.version, current_version())
                    .map(|ordering| ordering == Ordering::Greater)
                    .unwrap_or(true);
                if newer {
                    state.staged = Some(staged);
                } else {
                    let _ = discard_staged(data_dir);
                }
            }
            Ok(None) => {}
            Err(error) => state.last_error = Some(error),
        }
        state
    }
}
