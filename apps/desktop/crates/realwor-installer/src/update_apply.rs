//! Apply a staged update produced by `realwor-ui`'s Settings → Updates flow.
//!
//! The desktop UI stages `<data-dir>/updates/staged-update.bin` plus
//! `staged-update.json`. This helper can be run after the app exits (or while
//! it is closing) to replace the target executable; it retries on a locked
//! target until the timeout. It removes the staged record/bin after success.

use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use realwor_updater::{install_bytes, sha256_hex};

const UPDATES_DIR: &str = "updates";
const RECORD_FILE: &str = "staged-update.json";
const BYTES_FILE: &str = "staged-update.bin";

/// Staged-update apply failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    MissingStaged(PathBuf),
    InvalidStaged(String),
    HashMismatch { expected: String, actual: String },
    SizeMismatch { expected: u64, actual: u64 },
    Install(String),
    Io(String),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingStaged(path) => write!(f, "no staged update at {}", path.display()),
            Self::InvalidStaged(message) => write!(f, "invalid staged update: {message}"),
            Self::HashMismatch { expected, actual } => {
                write!(
                    f,
                    "staged update hash mismatch: expected {expected}, got {actual}"
                )
            }
            Self::SizeMismatch { expected, actual } => {
                write!(
                    f,
                    "staged update size mismatch: expected {expected}, got {actual}"
                )
            }
            Self::Install(message) => write!(f, "installing staged update: {message}"),
            Self::Io(message) => write!(f, "I/O error: {message}"),
        }
    }
}

impl std::error::Error for ApplyError {}

/// Options for [`apply_staged_update`].
#[derive(Debug, Clone)]
pub struct ApplyOptions {
    pub data_dir: PathBuf,
    pub target: PathBuf,
    pub timeout: Duration,
}

impl ApplyOptions {
    pub fn new(data_dir: impl Into<PathBuf>, target: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            target: target.into(),
            timeout: Duration::from_secs(30),
        }
    }
}

/// Applied staged update details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub version: String,
    pub target: PathBuf,
    pub backup: Option<PathBuf>,
    pub bytes: usize,
    pub sha256: String,
}

/// Apply the staged update, retrying while the target is locked.
pub fn apply_staged_update(options: &ApplyOptions) -> Result<ApplyReport, ApplyError> {
    let updates = options.data_dir.join(UPDATES_DIR);
    let record_path = updates.join(RECORD_FILE);
    let bytes_path = updates.join(BYTES_FILE);
    let text = fs::read_to_string(&record_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ApplyError::MissingStaged(record_path.clone())
        } else {
            ApplyError::Io(format!("reading {}: {error}", record_path.display()))
        }
    })?;
    let record: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| ApplyError::InvalidStaged(format!("record JSON: {error}")))?;
    let version = record
        .get("version")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApplyError::InvalidStaged("missing version".to_string()))?
        .to_string();
    let expected_sha = record
        .get("sha256")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApplyError::InvalidStaged("missing sha256".to_string()))?
        .to_ascii_lowercase();
    let expected_size = record.get("size").and_then(|value| value.as_u64());
    let bytes = fs::read(&bytes_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ApplyError::MissingStaged(bytes_path.clone())
        } else {
            ApplyError::Io(format!("reading {}: {error}", bytes_path.display()))
        }
    })?;
    if let Some(expected) = expected_size {
        if bytes.len() as u64 != expected {
            return Err(ApplyError::SizeMismatch {
                expected,
                actual: bytes.len() as u64,
            });
        }
    }
    let actual_sha = sha256_hex(&bytes);
    if actual_sha != expected_sha {
        return Err(ApplyError::HashMismatch {
            expected: expected_sha,
            actual: actual_sha,
        });
    }

    let deadline = Instant::now() + options.timeout;
    loop {
        match install_bytes(&options.target, &bytes, &actual_sha) {
            Ok(outcome) => {
                let _ = fs::remove_file(&record_path);
                let _ = fs::remove_file(&bytes_path);
                return Ok(ApplyReport {
                    version,
                    target: options.target.clone(),
                    backup: outcome.backup_path,
                    bytes: bytes.len(),
                    sha256: actual_sha,
                });
            }
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(ApplyError::Install(error.to_string()));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_base(label: &str) -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("realwor-update-apply-tests")
            .join(format!("{label}-{}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("updates")).unwrap();
        path
    }

    fn stage(base: &Path, payload: &[u8]) -> String {
        let hash = sha256_hex(payload);
        let record = serde_json::json!({
            "version": "0.2.0",
            "target": "x86_64-pc-windows-msvc",
            "asset_url": "https://example.invalid/app.exe",
            "sha256": hash,
            "size": payload.len()
        });
        fs::write(
            base.join("updates/staged-update.json"),
            serde_json::to_string(&record).unwrap(),
        )
        .unwrap();
        fs::write(base.join("updates/staged-update.bin"), payload).unwrap();
        hash
    }

    #[test]
    fn applies_a_verified_staged_update_and_removes_records() {
        let base = temp_base("apply");
        let payload = b"new binary";
        let hash = stage(&base, payload);
        let target = base.join("app.exe");
        fs::write(&target, b"old binary").unwrap();
        let report = apply_staged_update(&ApplyOptions::new(&base, &target)).unwrap();
        assert_eq!(report.version, "0.2.0");
        assert_eq!(report.sha256, hash);
        assert_eq!(fs::read(&target).unwrap(), payload);
        assert_eq!(
            fs::read(report.backup.as_ref().unwrap()).unwrap(),
            b"old binary"
        );
        assert!(!base.join("updates/staged-update.json").exists());
        assert!(!base.join("updates/staged-update.bin").exists());
    }

    #[test]
    fn rejects_bad_hash_and_missing_staged_update() {
        let base = temp_base("bad");
        stage(&base, b"new");
        fs::write(base.join("updates/staged-update.bin"), b"NEW").unwrap();
        let target = base.join("app.exe");
        fs::write(&target, b"old").unwrap();
        assert!(matches!(
            apply_staged_update(&ApplyOptions::new(&base, &target)),
            Err(ApplyError::HashMismatch { .. })
        ));
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let missing = temp_base("missing");
        assert!(matches!(
            apply_staged_update(&ApplyOptions::new(&missing, &target)),
            Err(ApplyError::MissingStaged(_))
        ));
    }
}
