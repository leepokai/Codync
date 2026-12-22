//! What desktop session this Linux process can reach, and opening apps in it.

use anyhow::{Result, anyhow};
use std::process::Stdio;

/// A Wayland socket in this user's runtime dir, or a running X server.
pub fn graphical() -> bool {
    let has = |dir: &std::path::Path, prefix: &str| {
        std::fs::read_dir(dir)
            .is_ok_and(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with(prefix)))
    };
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| has(dir.as_ref(), "wayland-"))
        || has(std::path::Path::new("/tmp/.X11-unix"), "X")
}

/// Whether the computer-use driver works on this session in the background: X11 and Sway, not GNOME, KDE or other
/// Wayland desktops.
pub fn driver_works() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    let session_type = std::env::var("XDG_SESSION_TYPE").ok();
    background(set("SWAYSOCK"), set("WAYLAND_DISPLAY"), session_type.as_deref(), || x_display().is_some())
}

/// The display of an X11 session, whose X server knows every window. `None` on Wayland, where one may run too but knows
/// only the windows of the apps that still use X.
pub fn x11_display() -> Option<String> {
    (std::env::var_os("SWAYSOCK").is_none() && driver_works()).then(x_display)?
}

fn background(sway: bool, wayland: bool, session_type: Option<&str>, x: impl FnOnce() -> bool) -> bool {
    sway || (!wayland && session_type != Some("wayland") && x())
}

/// `$DISPLAY`, or when a service started without one the first X server this user runs: never another
/// user's (a cloud provider's desktop runs as its sudo user).
pub fn x_display() -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    std::env::var("DISPLAY").ok().filter(|d| !d.is_empty()).or_else(|| {
        let uid = std::fs::metadata("/proc/self").ok()?.uid();
        let mut servers: Vec<String> = std::fs::read_dir("/tmp/.X11-unix")
            .ok()?
            .flatten()
            .filter(|e| e.metadata().is_ok_and(|m| m.uid() == uid))
            .filter_map(|e| e.file_name().to_str()?.strip_prefix('X').map(|n| format!(":{n}")))
            .collect();
        servers.sort();
        servers.into_iter().next()
    })
}

/// Opens an app by desktop-file id or name, else runs it as a command.
pub async fn open_app(name: &str) -> Result<()> {
    let id = name.trim().trim_end_matches(".desktop");
    let lower = id.to_lowercase();
    for candidate in [id, &lower, &lower.replace(' ', "-")] {
        let launched = quiet("gtk-launch").arg(candidate).status().await;
        if launched.is_ok_and(|status| status.success()) {
            return Ok(());
        }
    }
    quiet(&lower).spawn().map_err(|_| anyhow!("Couldn't find an app named {name}."))?;
    Ok(())
}

fn quiet(program: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

#[cfg(test)]
mod tests {
    use super::background;

    #[test]
    fn the_driver_works_on_x11_and_sway_only() {
        for (session, sway, wayland, session_type, x, works) in [
            ("X11 login", false, false, Some("x11"), true, true),
            ("a service beside a virtual display", false, false, None, true, true),
            ("Sway", true, true, Some("wayland"), true, true),
            ("GNOME or KDE with XWayland", false, true, Some("wayland"), true, false),
            ("a service in a Wayland session", false, false, Some("wayland"), true, false),
            ("no display", false, false, None, false, false),
        ] {
            assert_eq!(background(sway, wayland, session_type, || x), works, "{session}");
        }
    }
}
