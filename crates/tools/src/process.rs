//! Small subprocess runner with timeout and bounded output capture.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use agent_core::{AppError, Result};

#[derive(Debug, Clone)]
pub(crate) struct ProcessOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Run a command to completion, capturing output up to `max_output` bytes per
/// stream. The child is killed when `timeout` elapses.
pub(crate) fn run_process(
    command: &mut Command,
    timeout: Duration,
    max_output: usize,
) -> Result<ProcessOutput> {
    let program = command.get_program().to_string_lossy().to_string();
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| AppError::tool(format!("cannot start '{program}': {error}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("stdout pipe was not created"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::internal("stderr pipe was not created"))?;
    let stdout_handle = thread::spawn(move || read_limited(stdout, max_output));
    let stderr_handle = thread::spawn(move || read_limited(stderr, max_output));

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    terminate(&mut child);
                    break child.wait().map_err(|error| {
                        AppError::tool(format!("cannot wait for '{program}': {error}"))
                    })?;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                terminate(&mut child);
                return Err(AppError::tool(format!(
                    "cannot wait for '{program}': {error}"
                )));
            }
        }
    };

    let (stdout, stdout_truncated) = stdout_handle.join().unwrap_or_else(|_| (Vec::new(), false));
    let (stderr, stderr_truncated) = stderr_handle.join().unwrap_or_else(|_| (Vec::new(), false));
    Ok(ProcessOutput {
        success: status.success() && !timed_out,
        exit_code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).to_string(),
        stderr: String::from_utf8_lossy(&stderr).to_string(),
        timed_out,
        stdout_truncated,
        stderr_truncated,
    })
}

fn read_limited<R: Read + Send + 'static>(mut reader: R, limit: usize) -> (Vec<u8>, bool) {
    let mut output = Vec::new();
    let mut truncated = false;
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                let remaining = limit.saturating_sub(output.len());
                if remaining > 0 {
                    let take = read.min(remaining);
                    output.extend_from_slice(&chunk[..take]);
                }
                if read > remaining {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (output, truncated)
}

fn terminate(child: &mut Child) {
    #[cfg(windows)]
    {
        let pid = child.id();
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// Find an executable on PATH without spawning a shell.
pub(crate) fn find_in_path(program: &str) -> Option<std::path::PathBuf> {
    let candidate = std::path::Path::new(program);
    if candidate.is_absolute() {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let paths = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&paths) {
        let path = directory.join(program);
        if path.is_file() {
            return Some(path);
        }
        #[cfg(windows)]
        for extension in ["exe", "cmd", "bat"] {
            let path = directory.join(format!("{program}.{extension}"));
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_output_and_exit_code() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "echo proc-ok"]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "echo proc-ok"]);
            command
        };
        let output = run_process(&mut command, Duration::from_secs(10), 1024).unwrap();
        assert!(output.success);
        assert_eq!(output.exit_code, Some(0));
        assert!(output.stdout.trim().contains("proc-ok"));
        assert!(!output.timed_out);
    }

    #[test]
    fn reports_timeouts() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/C", "ping -n 3 127.0.0.1 > nul"]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "sleep 3"]);
            command
        };
        let output = run_process(&mut command, Duration::from_millis(80), 1024).unwrap();
        assert!(output.timed_out);
        assert!(!output.success);
    }
}
