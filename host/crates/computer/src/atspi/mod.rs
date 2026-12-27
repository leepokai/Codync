//! The active window on Linux, read over AT-SPI (the accessibility bus every Linux desktop runs): which window that is,
//! on X11 as the X server says (`x11.rs`), its focused text field (`tree.rs`) and its whole tree (`ui_tree.rs`). What
//! counts and what is refused (`focus.rs`, `page.rs`, `process.rs`, `tree.rs`) is tested on every system.

#[cfg(target_os = "linux")]
mod bus;
mod focus;
mod page;
mod process;
mod tree;
#[cfg(target_os = "linux")]
mod ui_tree;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "linux")]
pub use bus::{available, focused_field};
#[cfg(target_os = "linux")]
pub use focus::NotShown;
#[cfg(target_os = "linux")]
pub use ui_tree::{UiTree, ui_tree};
