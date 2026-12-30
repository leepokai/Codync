//! Windows gives a program's main thread 1 MB of stack, which the host's start outgrows in a debug build: it gets the
//! 8 MB of macOS and Linux.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
