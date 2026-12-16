//! Update manifest, verification and staged installation for Realwor Desktop.
//!
//! Network access uses `ureq` with `rustls` and the pure-Rust `ring` provider
//! (no OpenSSL/native-tls). Download is verified by SHA-256 and optional size;
//! installation writes a sibling temporary file, backs up the previous binary
//! and renames atomically where the platform allows it. A running Windows
//! executable cannot be replaced in place, so callers should normally stage
//! and invoke [`install`] on the next start.

use std::cmp::Ordering;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Update manifest published by the release channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub assets: Vec<UpdateAsset>,
}

/// One downloadable artifact in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAsset {
    pub target: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

/// An update selected for this platform/target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: Option<String>,
    pub asset: UpdateAsset,
}

/// Downloaded, verified artifact bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedUpdate {
    pub version: String,
    pub target: String,
    pub asset: UpdateAsset,
    pub bytes: Vec<u8>,
}

/// Result of installing an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    pub target_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub bytes: usize,
    pub sha256: String,
}

/// Update failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Json(String),
    Version(String),
    Manifest(String),
    Http(String),
    Io(String),
    HashMismatch { expected: String, actual: String },
    SizeMismatch { expected: u64, actual: u64 },
    AssetNotFound(String),
    MissingBackup(PathBuf),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(message) => write!(f, "invalid update manifest JSON: {message}"),
            Self::Version(message) => write!(f, "invalid version: {message}"),
            Self::Manifest(message) => write!(f, "invalid update manifest: {message}"),
            Self::Http(message) => write!(f, "HTTP error: {message}"),
            Self::Io(message) => write!(f, "I/O error: {message}"),
            Self::HashMismatch { expected, actual } => {
                write!(
                    f,
                    "asset sha256 mismatch: expected {expected}, got {actual}"
                )
            }
            Self::SizeMismatch { expected, actual } => {
                write!(f, "asset size mismatch: expected {expected}, got {actual}")
            }
            Self::AssetNotFound(target) => write!(f, "no update asset for target {target}"),
            Self::MissingBackup(path) => {
                write!(f, "no update backup at {}", path.display())
            }
        }
    }
}

impl std::error::Error for UpdateError {}

/// SHA-256 of bytes as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut output = String::with_capacity(digest.len() * 2);
    use std::fmt::Write as _;
    for byte in digest {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Compare two semantic versions (`major.minor.patch`, optional leading `v`,
/// optional `-prerelease`; build metadata is ignored).
pub fn compare_versions(left: &str, right: &str) -> Result<Ordering, UpdateError> {
    let (left_core, left_pre) = split_version(left)?;
    let (right_core, right_pre) = split_version(right)?;
    for (a, b) in left_core.iter().zip(right_core.iter()) {
        match a.cmp(b) {
            Ordering::Equal => {}
            other => return Ok(other),
        }
    }
    match (left_pre, right_pre) {
        (None, None) => Ok(Ordering::Equal),
        (None, Some(_)) => Ok(Ordering::Greater),
        (Some(_), None) => Ok(Ordering::Less),
        (Some(left), Some(right)) => compare_prerelease(&left, &right),
    }
}

fn split_version(version: &str) -> Result<([u64; 3], Option<String>), UpdateError> {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (without_build, None),
    };
    let mut numbers = [0u64; 3];
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(UpdateError::Version(format!(
            "expected 1-3 numeric components: {version}"
        )));
    }
    for (index, part) in parts.iter().enumerate() {
        numbers[index] = part
            .parse::<u64>()
            .map_err(|_| UpdateError::Version(version.to_string()))?;
    }
    Ok((numbers, prerelease))
}

fn compare_prerelease(left: &str, right: &str) -> Result<Ordering, UpdateError> {
    let left_parts: Vec<&str> = left.split('.').collect();
    let right_parts: Vec<&str> = right.split('.').collect();
    for (a, b) in left_parts.iter().zip(right_parts.iter()) {
        let a_num = a.parse::<u64>().ok();
        let b_num = b.parse::<u64>().ok();
        let ordering = match (a_num, b_num) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.cmp(b),
        };
        if ordering != Ordering::Equal {
            return Ok(ordering);
        }
    }
    Ok(left_parts.len().cmp(&right_parts.len()))
}

impl UpdateManifest {
    pub fn parse(json: &str) -> Result<Self, UpdateError> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|error| UpdateError::Json(error.to_string()))?;
        if manifest.version.trim().is_empty() {
            return Err(UpdateError::Manifest("version is empty".to_string()));
        }
        if manifest.assets.is_empty() {
            return Err(UpdateError::Manifest("manifest has no assets".to_string()));
        }
        for asset in &manifest.assets {
            if asset.target.trim().is_empty()
                || asset.url.trim().is_empty()
                || asset.sha256.len() != 64
                || !asset.sha256.chars().all(|ch| ch.is_ascii_hexdigit())
            {
                return Err(UpdateError::Manifest(format!(
                    "asset '{}' has invalid target, URL or SHA-256",
                    asset.target
                )));
            }
        }
        Ok(manifest)
    }

    pub fn asset_for(&self, target: &str) -> Option<&UpdateAsset> {
        self.assets.iter().find(|asset| asset.target == target)
    }

    pub fn is_newer_than(&self, current_version: &str) -> Result<bool, UpdateError> {
        Ok(compare_versions(&self.version, current_version)? == Ordering::Greater)
    }
}

/// Verify downloaded bytes against an asset's SHA-256 and optional size.
pub fn verify_asset(asset: &UpdateAsset, bytes: &[u8]) -> Result<String, UpdateError> {
    if let Some(expected_size) = asset.size {
        if bytes.len() as u64 != expected_size {
            return Err(UpdateError::SizeMismatch {
                expected: expected_size,
                actual: bytes.len() as u64,
            });
        }
    }
    let actual = sha256_hex(bytes);
    if !actual.eq_ignore_ascii_case(&asset.sha256) {
        return Err(UpdateError::HashMismatch {
            expected: asset.sha256.clone(),
            actual,
        });
    }
    Ok(actual)
}

/// Update check/download/install coordinator.
#[derive(Debug, Clone)]
pub struct Updater {
    pub current_version: String,
    pub target: String,
    pub timeout: Duration,
}

impl Updater {
    pub fn new(current_version: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            target: target.into(),
            timeout: Duration::from_secs(60),
        }
    }

    /// Fetch a manifest URL and return the update if this target has a newer
    /// version. `None` means already current.
    pub fn check(&self, manifest_url: &str) -> Result<Option<AvailableUpdate>, UpdateError> {
        let (status, bytes) = fetch(manifest_url, self.timeout)?;
        if !(200..300).contains(&status) {
            return Err(UpdateError::Http(format!(
                "manifest {manifest_url} returned HTTP {status}"
            )));
        }
        let text = String::from_utf8(bytes)
            .map_err(|_| UpdateError::Manifest("manifest is not UTF-8".to_string()))?;
        self.check_json(&text)
    }

    /// Select an update from manifest JSON already in memory.
    pub fn check_json(&self, json: &str) -> Result<Option<AvailableUpdate>, UpdateError> {
        let manifest = UpdateManifest::parse(json)?;
        if !manifest.is_newer_than(&self.current_version)? {
            return Ok(None);
        }
        let asset = manifest
            .asset_for(&self.target)
            .cloned()
            .ok_or_else(|| UpdateError::AssetNotFound(self.target.clone()))?;
        Ok(Some(AvailableUpdate {
            version: manifest.version,
            notes: manifest.notes,
            asset,
        }))
    }

    /// Download and verify the selected asset.
    pub fn download(&self, available: &AvailableUpdate) -> Result<DownloadedUpdate, UpdateError> {
        let (status, bytes) = fetch(&available.asset.url, self.timeout)?;
        if !(200..300).contains(&status) {
            return Err(UpdateError::Http(format!(
                "asset {} returned HTTP {status}",
                available.asset.url
            )));
        }
        verify_asset(&available.asset, &bytes)?;
        Ok(DownloadedUpdate {
            version: available.version.clone(),
            target: self.target.clone(),
            asset: available.asset.clone(),
            bytes,
        })
    }

    /// Verify and install downloaded bytes over `target_path`, keeping a
    /// `.old` backup for rollback.
    pub fn install(
        &self,
        downloaded: &DownloadedUpdate,
        target_path: &Path,
    ) -> Result<InstallOutcome, UpdateError> {
        let sha256 = verify_asset(&downloaded.asset, &downloaded.bytes)?;
        install_bytes(target_path, &downloaded.bytes, &sha256)
    }
}

/// Install bytes atomically-ish beside `target_path`, retaining the previous
/// file as `<name>.old`. If the final rename fails, the backup is restored.
pub fn install_bytes(
    target_path: &Path,
    bytes: &[u8],
    sha256: &str,
) -> Result<InstallOutcome, UpdateError> {
    let parent = target_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| UpdateError::Io(format!("creating {}: {error}", parent.display())))?;
    let file_name = target_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| UpdateError::Io("target has no file name".to_string()))?;
    let temp_path = parent.join(format!(
        ".{file_name}.realwor-update-{}",
        std::process::id()
    ));
    let backup_path = parent.join(format!("{file_name}.old"));

    if let Err(error) = fs::write(&temp_path, bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(UpdateError::Io(format!(
            "writing {}: {error}",
            temp_path.display()
        )));
    }
    if backup_path.exists() {
        if let Err(error) = fs::remove_file(&backup_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(UpdateError::Io(format!(
                "removing old backup {}: {error}",
                backup_path.display()
            )));
        }
    }
    let backup = if target_path.exists() {
        if let Err(error) = fs::rename(target_path, &backup_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(UpdateError::Io(format!(
                "backing up {}: {error}",
                target_path.display()
            )));
        }
        Some(backup_path.clone())
    } else {
        None
    };
    if let Err(error) = fs::rename(&temp_path, target_path) {
        let _ = fs::remove_file(&temp_path);
        if let Some(backup) = &backup {
            let _ = fs::rename(backup, target_path);
        }
        return Err(UpdateError::Io(format!(
            "replacing {}: {error}",
            target_path.display()
        )));
    }
    Ok(InstallOutcome {
        target_path: target_path.to_path_buf(),
        backup_path: backup,
        bytes: bytes.len(),
        sha256: sha256.to_string(),
    })
}

/// Restore the previous file from an [`InstallOutcome`] backup.
pub fn rollback_install(outcome: &InstallOutcome) -> Result<(), UpdateError> {
    let Some(backup) = &outcome.backup_path else {
        return Ok(());
    };
    if !backup.exists() {
        return Err(UpdateError::MissingBackup(backup.clone()));
    }
    if outcome.target_path.exists() {
        fs::remove_file(&outcome.target_path)
            .map_err(|error| UpdateError::Io(format!("removing new binary: {error}")))?;
    }
    fs::rename(backup, &outcome.target_path)
        .map_err(|error| UpdateError::Io(format!("restoring backup: {error}")))?;
    Ok(())
}

fn fetch(url: &str, timeout: Duration) -> Result<(u16, Vec<u8>), UpdateError> {
    static INSTALL_PROVIDER: Once = Once::new();
    INSTALL_PROVIDER.call_once(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent("realwor-updater/0.1")
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let response = agent
        .get(url)
        .call()
        .map_err(|error| UpdateError::Http(error.to_string()))?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .read_to_end(&mut body)
        .map_err(|error| UpdateError::Io(format!("reading {url}: {error}")))?;
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    fn temp_dir(name: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("realwor-updater-tests")
            .join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn compares_versions() {
        assert_eq!(compare_versions("1.2.3", "1.2.3").unwrap(), Ordering::Equal);
        assert_eq!(
            compare_versions("1.2.4", "1.2.3").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("v1.2.3", "1.2.3").unwrap(),
            Ordering::Equal
        );
        assert_eq!(compare_versions("2.0.0", "10.0.0").unwrap(), Ordering::Less);
        assert_eq!(
            compare_versions("1.0.0", "1.0.0-beta.1").unwrap(),
            Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0-beta.1", "1.0.0-beta.2").unwrap(),
            Ordering::Less
        );
        assert!(compare_versions("1.2", "1.2.3").is_ok());
        assert!(compare_versions("nope", "1.0.0").is_err());
    }

    #[test]
    fn parses_manifest_and_verifies_assets() {
        let bytes = b"new binary";
        let manifest = format!(
            "{{\"version\":\"1.1.0\",\"notes\":\"fix\",\"assets\":[{{\"target\":\"windows-x64\",\"url\":\"http://127.0.0.1/app.exe\",\"sha256\":\"{}\",\"size\":{}}}]}}",
            sha256_hex(bytes),
            bytes.len()
        );
        let parsed = UpdateManifest::parse(&manifest).unwrap();
        assert!(parsed.is_newer_than("1.0.0").unwrap());
        let asset = parsed.asset_for("windows-x64").unwrap();
        assert_eq!(verify_asset(asset, bytes).unwrap(), sha256_hex(bytes));
        assert!(matches!(
            verify_asset(asset, b"old binary"),
            Err(UpdateError::HashMismatch { .. }) | Err(UpdateError::SizeMismatch { .. })
        ));
        let updater = Updater::new("1.0.0", "windows-x64");
        let selected = updater.check_json(&manifest).unwrap().unwrap();
        assert_eq!(selected.version, "1.1.0");
        assert!(updater
            .check_json(&manifest.replace("1.1.0", "0.9.0"))
            .unwrap()
            .is_none());
        assert!(verify_asset(asset, b"").is_err());
    }

    #[test]
    fn installs_and_rolls_back() {
        let dir = temp_dir("install");
        let target = dir.join("app.exe");
        fs::write(&target, b"old").unwrap();
        let bytes = b"new binary";
        let outcome = install_bytes(&target, bytes, &sha256_hex(bytes)).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(
            fs::read(outcome.backup_path.as_ref().unwrap()).unwrap(),
            b"old"
        );
        rollback_install(&outcome).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(!outcome.backup_path.as_ref().unwrap().exists());
    }

    #[test]
    fn fetch_manifest_and_asset_from_local_http() {
        let payload = b"fresh bytes";
        let hash = sha256_hex(payload);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let manifest_body = format!(
            "{{\"version\":\"2.0.0\",\"assets\":[{{\"target\":\"test-target\",\"url\":\"http://{address}/artifact.bin\",\"sha256\":\"{hash}\",\"size\":{}}}]}}",
            payload.len()
        );
        let (done_tx, done_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut served = 0usize;
            while served < 2 && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 2048];
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(count) => {
                                    request.extend_from_slice(&buffer[..count]);
                                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&request);
                        let path = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_ascii_whitespace().nth(1))
                            .unwrap_or("/");
                        let body = if path == "/manifest.json" {
                            manifest_body.as_bytes()
                        } else {
                            payload.as_slice()
                        };
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.write_all(body);
                        served += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            done_tx.send(served).unwrap();
        });

        let updater = Updater::new("1.0.0", "test-target");
        let available = updater
            .check(&format!("http://{address}/manifest.json"))
            .unwrap()
            .unwrap();
        let downloaded = updater.download(&available).unwrap();
        assert_eq!(downloaded.bytes, payload);
        let served = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        server.join().unwrap();
        assert_eq!(served, 2);
    }
}
