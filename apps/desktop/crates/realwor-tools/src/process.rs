//! Shared child-process runner used by the `shell` and `git` tools.
//!
//! The runner spawns a program directly (never through a string-built shell
//! command line), captures stdout/stderr on reader threads with a shared byte
//! budget, enforces a deadline, and polls the cancellation token every 10 ms.
//! When the deadline expires or cancellation is requested it kills the direct
//! child and waits for it.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use realwor_agent_core::CancellationToken;

/// Delay between cancellation/deadline checks while a child is running.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long to wait for output readers after a child exits or is killed.
const READER_GRACE: Duration = Duration::from_millis(750);

/// Fully specified direct command to run.
pub(crate) struct CommandSpec {
    pub(crate) program: OsString,
    pub(crate) args: Vec<OsString>,
    pub(crate) cwd: PathBuf,
    pub(crate) envs: Vec<(OsString, OsString)>,
    pub(crate) timeout: Duration,
    pub(crate) max_output_bytes: usize,
}

/// Captured output and termination status of a finished command.
pub(crate) struct ProcessOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) stdout_truncated: bool,
    pub(crate) stderr_truncated: bool,
    pub(crate) timed_out: bool,
}

/// Why the runner could not produce an output value.
pub(crate) enum ProcessRunError {
    /// Cancellation was requested; the child was killed.
    Cancelled,
    /// The process could not be started.
    Spawn { program: String, source: io::Error },
    /// The process started but could not be awaited.
    Wait { program: String, source: io::Error },
}

/// Textual exit code, including a signal description on Unix when the child
/// was killed by a signal.
pub(crate) fn exit_code_text(status: &ExitStatus) -> String {
    if let Some(code) = status.code() {
        return code.to_string();
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("none (terminated by signal {signal})");
        }
    }
    "none".to_owned()
}

struct SharedBudget {
    remaining: Mutex<usize>,
    stdout_truncated: AtomicBool,
    stderr_truncated: AtomicBool,
}

struct CapturedStream {
    data: Arc<Mutex<Vec<u8>>>,
    handle: JoinHandle<()>,
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    budget: Arc<SharedBudget>,
    is_stdout: bool,
) -> CapturedStream {
    let data = Arc::new(Mutex::new(Vec::new()));
    let thread_data = Arc::clone(&data);
    let handle = thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let take = {
                        let mut remaining = match budget.remaining.lock() {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        let take = (*remaining).min(read);
                        *remaining -= take;
                        take
                    };
                    if take > 0 {
                        let mut output = match thread_data.lock() {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        output.extend_from_slice(&buffer[..take]);
                    }
                    if take < read {
                        if is_stdout {
                            budget.stdout_truncated.store(true, Ordering::Relaxed);
                        } else {
                            budget.stderr_truncated.store(true, Ordering::Relaxed);
                        }
                        // Keep draining so the child never blocks on a full
                        // pipe, but discard the extra bytes.
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    CapturedStream { data, handle }
}

fn readers_finished(reads: &[Option<CapturedStream>]) -> bool {
    reads
        .iter()
        .flatten()
        .all(|captured| captured.handle.is_finished())
}

fn wait_for_readers(reads: &[Option<CapturedStream>], grace: Duration) {
    let deadline = Instant::now() + grace;
    while !readers_finished(reads) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
}

/// Run `spec` to completion, timeout, or cancellation.
///
/// On timeout the direct child is killed and the captured output is returned
/// with `timed_out = true`. On cancellation the child is killed and
/// [`ProcessRunError::Cancelled`] is returned.
///
/// Limitation: only the direct child is killed. A shell or other process that
/// spawned grandchildren may leave those grandchildren running; output reader
/// threads are detached after a short grace period so the call itself cannot
/// hang on inherited pipe handles.
pub(crate) fn run_process(
    spec: &CommandSpec,
    cancellation: &CancellationToken,
) -> Result<ProcessOutput, ProcessRunError> {
    if cancellation.is_cancelled() {
        return Err(ProcessRunError::Cancelled);
    }

    let program_display = spec.program.to_string_lossy().into_owned();
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &spec.envs {
        command.env(key, value);
    }
    #[cfg(windows)]
    {
        // Avoid flashing a console window for each command from the GUI app.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().map_err(|source| ProcessRunError::Spawn {
        program: program_display.clone(),
        source,
    })?;

    let budget = Arc::new(SharedBudget {
        remaining: Mutex::new(spec.max_output_bytes),
        stdout_truncated: AtomicBool::new(false),
        stderr_truncated: AtomicBool::new(false),
    });
    let stdout = child
        .stdout
        .take()
        .map(|pipe| spawn_reader(pipe, Arc::clone(&budget), true));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| spawn_reader(pipe, Arc::clone(&budget), false));
    let readers = [stdout, stderr];

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if cancellation.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            wait_for_readers(&readers, READER_GRACE);
            return Err(ProcessRunError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(source) => {
                let _ = child.kill();
                let _ = child.wait();
                wait_for_readers(&readers, READER_GRACE);
                return Err(ProcessRunError::Wait {
                    program: program_display,
                    source,
                });
            }
        }
        if started.elapsed() >= spec.timeout {
            timed_out = true;
            let _ = child.kill();
            match child.wait() {
                Ok(status) => break status,
                Err(source) => {
                    wait_for_readers(&readers, READER_GRACE);
                    return Err(ProcessRunError::Wait {
                        program: program_display,
                        source,
                    });
                }
            }
        }
        thread::sleep(POLL_INTERVAL);
    };

    wait_for_readers(&readers, READER_GRACE);

    let mut stdout_bytes = Vec::new();
    let mut stderr_bytes = Vec::new();
    if let Some(captured) = &readers[0] {
        stdout_bytes = match captured.data.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
    }
    if let Some(captured) = &readers[1] {
        stderr_bytes = match captured.data.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
    }
    // Joining finished readers is immediate; leave unfinished ones detached so
    // an orphaned grandchild holding a pipe cannot block the tool call.
    for captured in readers.into_iter().flatten() {
        if captured.handle.is_finished() {
            let _ = captured.handle.join();
        }
    }

    Ok(ProcessOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        stdout_truncated: budget.stdout_truncated.load(Ordering::Relaxed),
        stderr_truncated: budget.stderr_truncated.load(Ordering::Relaxed),
        timed_out,
    })
}
