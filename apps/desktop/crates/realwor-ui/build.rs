//! Build helper for `realwor-ui`.
//!
//! The desktop update manifest identifies assets by the Rust target triple
//! emitted by the packaging script (for example `x86_64-pc-windows-msvc`).
//! Cargo exposes that triple to build scripts only, so bake it into the crate
//! as `REALWOR_TARGET` for the Updates panel's target/asset selection.

fn main() {
    let target = std::env::var("TARGET").unwrap_or_else(|_| "unknown-target".to_owned());
    println!("cargo:rustc-env=REALWOR_TARGET={target}");
    println!("cargo:rerun-if-env-changed=TARGET");
}
