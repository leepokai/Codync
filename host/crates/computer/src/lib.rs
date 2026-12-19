//! Operating this computer: the computer-use driver ([`cua`]), the focused field a saved login goes into ([`atspi`],
//! [`uia`]) and what kind of desktop session runs ([`session`]). Only what the system does: who may use the computer,
//! when, and which field may get which value are the caller's rules.

#[cfg(any(target_os = "linux", test))]
pub mod atspi;
pub mod cua;
#[cfg(target_os = "linux")]
pub mod session;
#[cfg(windows)]
pub mod uia;

/// The control with the keyboard focus.
#[derive(Debug, Default)]
pub struct FocusedField {
    pub app: String,
    pub pid: Option<i64>,
    /// The web pages the control sits in: none outside a page, more than one for a frame in a
    /// page (Windows reports each; macOS and Linux only the nearest).
    pub pages: Vec<String>,
    /// It's a password field.
    pub secure: bool,
}
