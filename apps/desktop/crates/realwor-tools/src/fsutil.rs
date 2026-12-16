//! Shared filesystem helpers: bounded UTF-8 helpers and atomic-ish writes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use realwor_agent_core::ToolError;

/// Largest file the exact-string editor will read.
pub(crate) const EDIT_MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Upper bound on entries collected from a single directory before sorting.
/// Prevents a huge directory from forcing an unbounded allocation.
pub(crate) const MAX_DIRECTORY_SCAN: usize = 100_000;

/// Read and deterministically sort the entries of `directory`.
///
/// Returns the entries plus a flag that is true when the directory had more
/// than [`MAX_DIRECTORY_SCAN`] entries and scanning was cut short. Sorting is
/// case-insensitive by display name with a bytewise tie-breaker.
pub(crate) fn read_dir_sorted(directory: &Path) -> io::Result<(Vec<fs::DirEntry>, bool)> {
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(directory)? {
        if entries.len() >= MAX_DIRECTORY_SCAN {
            truncated = true;
            break;
        }
        entries.push(entry?);
    }
    entries.sort_by(|left, right| {
        let left_name = left.file_name();
        let right_name = right.file_name();
        let left_key = left_name.to_string_lossy().to_lowercase();
        let right_key = right_name.to_string_lossy().to_lowercase();
        left_key
            .cmp(&right_key)
            .then_with(|| left_name.cmp(&right_name))
    });
    Ok((entries, truncated))
}

/// A UTF-8 text file with an optional UTF-8 byte-order mark.
pub(crate) struct TextFile {
    pub(crate) bom: bool,
    pub(crate) text: String,
}

/// Return the largest byte index `<= max` that is a UTF-8 character boundary.
pub(crate) fn floor_char_boundary(text: &str, max: usize) -> usize {
    if max >= text.len() {
        return text.len();
    }
    let mut index = max;
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Truncate to at most `max_chars` characters, appending `...` when shortened.
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((index, _)) => format!("{}...", &text[..index]),
        None => text.to_owned(),
    }
}

/// Read a file for editing: bounded size, must be UTF-8, may not contain NUL
/// bytes. A leading UTF-8 BOM is remembered and stripped from `text`.
pub(crate) fn read_editable_text(path: &Path, display: &str) -> Result<TextFile, ToolError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            ToolError::NotFound(format!("file `{display}` does not exist"))
        } else {
            ToolError::Execution(format!("cannot inspect file `{display}`: {error}"))
        }
    })?;
    if !metadata.is_file() {
        return Err(ToolError::InvalidArguments(format!(
            "`{display}` is not a regular file"
        )));
    }
    if metadata.len() > EDIT_MAX_FILE_BYTES {
        return Err(ToolError::Execution(format!(
            "file `{display}` is too large to edit ({} bytes; limit is {EDIT_MAX_FILE_BYTES} bytes)",
            metadata.len()
        )));
    }
    let bytes = fs::read(path)
        .map_err(|error| ToolError::Execution(format!("cannot read file `{display}`: {error}")))?;
    let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (true, rest),
        None => (false, bytes.as_slice()),
    };
    if body.contains(&0) {
        return Err(ToolError::Execution(format!(
            "file `{display}` appears to be binary (it contains NUL bytes)"
        )));
    }
    let text = String::from_utf8(body.to_vec())
        .map_err(|_| ToolError::Execution(format!("file `{display}` is not valid UTF-8")))?;
    Ok(TextFile { bom, text })
}

/// Write `bytes` to `target` by writing a sibling temporary file, syncing it,
/// and renaming it over the target.
///
/// The rename is atomic on Unix and replaces the destination on Windows. The
/// temporary file lives in the target's directory so it is on the same
/// filesystem. On failure the temporary file is removed. Existing permissions
/// are copied to the replacement when the target already exists.
///
/// This is "atomic-ish": there is a short window between creating the
/// temporary file and the rename, and the parent directory is only fsynced on
/// Unix (best effort). The target must already be resolved and contained in
/// the workspace by the caller.
pub(crate) fn atomic_write(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path has no parent directory",
        )
    })?;
    let existing_permissions = match fs::metadata(target) {
        Ok(metadata) => {
            if metadata.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "target path is a directory",
                ));
            }
            Some(metadata.permissions())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };

    let mut last_error = None;
    let mut created = None;
    for _ in 0..64 {
        let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let name = format!(".realwor-tmp-{}-{unique}", std::process::id());
        let candidate = parent.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    let (temp, file) = created.ok_or_else(|| {
        last_error.unwrap_or_else(|| io::Error::other("could not create a temporary file"))
    })?;

    let result = write_and_replace(file, bytes, &temp, target, existing_permissions);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    } else {
        #[cfg(unix)]
        {
            // Best effort: make the rename durable.
            if let Ok(directory) = File::open(parent) {
                let _ = directory.sync_all();
            }
        }
    }
    result
}

fn write_and_replace(
    mut file: File,
    bytes: &[u8],
    temp: &Path,
    target: &Path,
    permissions: Option<fs::Permissions>,
) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()?;
    if let Some(permissions) = permissions {
        // Best effort: keep the old mode/read-only flag on the replacement.
        let _ = file.set_permissions(permissions);
    }
    drop(file);
    rename_with_retry(temp, target)
}

fn rename_with_retry(temp: &Path, target: &Path) -> io::Result<()> {
    let mut attempt = 0u32;
    loop {
        match fs::rename(temp, target) {
            Ok(()) => return Ok(()),
            // Windows can transiently refuse a replace while another process
            // (indexer, antivirus, editor) has the old file open.
            Err(error)
                if cfg!(windows)
                    && attempt < 5
                    && matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::AlreadyExists
                    ) =>
            {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(20 * u64::from(attempt)));
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_char_boundary_never_splits_utf8() {
        let text = "aé中";
        // 'a' = 1 byte, 'é' = 2 bytes, '中' = 3 bytes.
        assert_eq!(floor_char_boundary(text, 0), 0);
        assert_eq!(floor_char_boundary(text, 1), 1);
        assert_eq!(floor_char_boundary(text, 2), 1);
        assert_eq!(floor_char_boundary(text, 3), 3);
        assert_eq!(floor_char_boundary(text, 4), 3);
        assert_eq!(floor_char_boundary(text, 99), 6);
    }

    #[test]
    fn truncate_chars_appends_ellipsis() {
        assert_eq!(truncate_chars("hello", 3), "hel...");
        assert_eq!(truncate_chars("hello", 5), "hello");
        assert_eq!(truncate_chars("héllo", 2), "hé...");
    }
}
