//! The focused control of the active window on Linux, read over AT-SPI (the accessibility bus every Linux desktop
//! runs). The walk itself is `tree.rs`, which every system's tests run against a fake tree.

#[cfg(target_os = "linux")]
mod bus;
mod tree;

#[cfg(target_os = "linux")]
pub use bus::{available, focused_field};
