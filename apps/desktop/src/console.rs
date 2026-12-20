//! Console output that is safe in a Windows GUI-subsystem process.

use std::io::Write;

pub fn print(text: &str) {
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}
