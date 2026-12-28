//! The active window on Linux, read over AT-SPI (the accessibility bus every Linux desktop runs): its focused control,
//! whose walk is `tree.rs`, which every system's tests run against a fake tree, and its whole tree (`ui_tree.rs`).

#[cfg(target_os = "linux")]
mod bus;
mod tree;
#[cfg(target_os = "linux")]
mod ui_tree;

#[cfg(target_os = "linux")]
pub use bus::{available, focused_field};
#[cfg(target_os = "linux")]
pub use ui_tree::{UiTree, ui_tree};
