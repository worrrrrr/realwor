//! Small append-only logger for the desktop shell.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use agent_core::time::now_rfc3339;

#[derive(Debug, Clone)]
pub struct Log {
    path: PathBuf,
}

impl Log {
    pub fn new(path: PathBuf) -> Self {
        Log { path }
    }

    pub fn info(&self, message: &str) {
        self.write("INFO", message);
    }

    pub fn error(&self, message: &str) {
        self.write("ERROR", message);
    }

    fn write(&self, level: &str, message: &str) {
        let line = format!("{} {level} {message}\n", now_rfc3339());
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = file.write_all(line.as_bytes());
        }
        let mut stderr = std::io::stderr();
        let _ = writeln!(stderr, "[personal-agent-desktop] {message}");
    }
}
