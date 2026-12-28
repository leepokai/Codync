//! Lets the GNU Windows toolchain link mxc-sdk's ETW telemetry.
//!
//! tracelogging (mxc-sdk's ETW logger) links its five ETW functions from `OneCore_apiset`, an import library only
//! the Windows SDK ships; MinGW (the Mac's cross-build and the VM test builds, docs/guides/windows-testing.md) has
//! none. The same functions are in MinGW's `advapi32`, so on that toolchain a one-line linker script named
//! `libOneCore_apiset.a` points the linker there. MSVC builds link the SDK's library and skip this.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let target = |key: &str| env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "gnu" {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR for build scripts"));
    // GNU ld reads a library file that isn't an archive as a linker script.
    fs::write(out.join("libOneCore_apiset.a"), "INPUT(-ladvapi32)\n").expect("OUT_DIR is writable");
    println!("cargo::rustc-link-search=native={}", out.display());
}
