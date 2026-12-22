//! The focused control on Windows, with UI Automation: reads it and writes into that same one (`control.rs`). What
//! counts as a web page around it (`page.rs`) is tested on every system.

#[cfg(windows)]
mod control;
mod page;

#[cfg(windows)]
pub use control::{Refused, fill};
