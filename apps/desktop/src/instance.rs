//! Single-instance lock and running-server discovery.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::net::health_ok;

const WAIT_FOR_OTHER_INSTANCE: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub enum Acquisition {
    Owner(LockGuard),
    Existing(u16),
}

#[derive(Debug)]
pub struct LockGuard {
    path: PathBuf,
    owned: bool,
}

impl LockGuard {
    pub fn record_port(&self, port: u16) -> Result<(), String> {
        fs::write(&self.path, format!("{port}\n{}\n", std::process::id())).map_err(|error| {
            format!(
                "cannot record desktop session on {}: {error}",
                self.path.display()
            )
        })
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        if self.owned {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Acquire the desktop lock, or discover a healthy server owned by another
/// desktop instance. A lock left behind by a crashed process is removed once
/// its recorded port fails a health check.
pub fn acquire(path: &Path) -> Result<Acquisition, String> {
    acquire_with_wait(path, WAIT_FOR_OTHER_INSTANCE)
}

fn acquire_with_wait(path: &Path, wait: Duration) -> Result<Acquisition, String> {
    for attempt in 0..3 {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                let placeholder = format!("starting\n{}\n", std::process::id());
                file.write_all(placeholder.as_bytes()).map_err(|error| {
                    format!("cannot initialise desktop lock {}: {error}", path.display())
                })?;
                return Ok(Acquisition::Owner(LockGuard {
                    path: path.to_path_buf(),
                    owned: true,
                }));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let deadline = Instant::now() + wait;
                loop {
                    if let Some(port) = read_port(path) {
                        if health_ok(port) {
                            return Ok(Acquisition::Existing(port));
                        }
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    thread::sleep(Duration::from_millis(120));
                }
                let _ = fs::remove_file(path);
                if attempt == 2 {
                    return Err(format!(
                        "cannot acquire desktop lock {} (another instance is unresponsive)",
                        path.display()
                    ));
                }
            }
            Err(error) => {
                return Err(format!(
                    "cannot create desktop lock {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Err(format!("cannot acquire desktop lock {}", path.display()))
}

fn read_port(path: &Path) -> Option<u16> {
    let text = fs::read_to_string(path).ok()?;
    text.lines().next()?.trim().parse::<u16>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::time::new_id;
    use std::io::Read;
    use std::net::TcpListener;

    fn temp_root(label: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("desktop-instance-{label}-{}", new_id("case")));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn stale_lock_is_replaced_and_owner_drop_removes_the_lock() {
        let root = temp_root("stale");
        let lock = root.join("desktop.lock");
        fs::write(&lock, "1\n999999\n").unwrap();
        match acquire_with_wait(&lock, Duration::from_millis(100)).unwrap() {
            Acquisition::Owner(guard) => {
                assert!(lock.is_file());
                assert!(fs::read_to_string(&lock).unwrap().starts_with("starting"));
                guard.record_port(43210).unwrap();
                assert_eq!(read_port(&lock), Some(43210));
                drop(guard);
                assert!(!lock.exists());
            }
            Acquisition::Existing(port) => panic!("unexpected existing server on port {port}"),
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn healthy_recorded_server_is_reused() {
        let root = temp_root("existing");
        let lock = root.join("desktop.lock");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let body = r#"{"status":"ok"}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        fs::write(&lock, format!("{port}\n12345\n")).unwrap();
        match acquire(&lock).unwrap() {
            Acquisition::Existing(found) => assert_eq!(found, port),
            Acquisition::Owner(_) => panic!("expected lock owner"),
        }
        assert!(lock.is_file());
        let _ = handle.join();
        let _ = fs::remove_dir_all(root);
    }
}
