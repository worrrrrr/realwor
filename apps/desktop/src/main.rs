#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod cli;
mod console;
mod instance;
mod log;
mod net;
mod paths;
mod window;

fn main() {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            report_fatal(&error);
            std::process::exit(2);
        }
    };
    if args.help {
        console::print(&cli::help());
        return;
    }
    if args.version {
        console::print(&format!(
            "personal-agent-desktop {}\n",
            env!("CARGO_PKG_VERSION")
        ));
        return;
    }
    if let Err(error) = app::run(args) {
        report_fatal(&error);
        std::process::exit(1);
    }
}

fn report_fatal(message: &str) {
    let mut stderr = std::io::stderr();
    let _ = std::io::Write::write_fmt(
        &mut stderr,
        format_args!("Personal Agent Desktop: {message}\n"),
    );
    show_error_dialog(message);
}

#[cfg(all(windows, not(debug_assertions)))]
fn show_error_dialog(message: &str) {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32)
            -> i32;
    }

    let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    let caption: Vec<u16> = "Personal Agent"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let _ = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            0x0000_0010,
        )
    };
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn show_error_dialog(_message: &str) {}
