//! `codync-screen --check`: whether the GStreamer plugins a session needs are here. A missing one is named by its Debian
//! and Ubuntu package on stdout, with a failing exit code. Missing libraries fail before this, in the loader.
//! `--check x11` asks for a helper that already shows the X display, whatever portals came up since.

use crate::viewer::encoding::ENCODERS;
use anyhow::{Context, Result, bail};
use std::time::Duration;
use tokio::time::timeout;

const PORTAL_ANSWERS: Duration = Duration::from_secs(5);

/// Elements every session uses, with the package that has them.
const NEEDED: &[(&str, &str)] = &[
    ("videoconvert", "gstreamer1.0-plugins-base"),
    ("videoscale", "gstreamer1.0-plugins-base"),
    ("rtph264pay", "gstreamer1.0-plugins-good"),
    ("webrtcbin", "gstreamer1.0-plugins-bad"),
    ("dtlssrtpenc", "gstreamer1.0-plugins-bad"),
    ("nicesrc", "gstreamer1.0-nice"),
];

pub async fn run(x11: bool) -> Result<()> {
    gst::init().context("starting GStreamer")?;
    // As the backend is chosen: portals first, else the X display (Sway's too).
    // With no desktop running, D-Bus tries to start the portal for minutes before it says so.
    let portals = !x11
        && timeout(PORTAL_ANSWERS, codync_computer::portal::available())
            .await
            .unwrap_or(false);
    if let Some(package) = missing(portals, |name| gst::ElementFactory::find(name).is_some()) {
        println!("{package}");
        bail!("{package} isn't installed");
    }
    Ok(())
}

fn missing(portals: bool, has: impl Fn(&str) -> bool) -> Option<&'static str> {
    let capture = if portals {
        ("pipewiresrc", "gstreamer1.0-pipewire")
    } else {
        ("ximagesrc", "gstreamer1.0-plugins-good")
    };
    let element = NEEDED.iter().chain([&capture]).find(|(name, _)| !has(name));
    let encoder = (!ENCODERS.iter().any(|name| has(name))).then_some("gstreamer1.0-plugins-ugly");
    element.map(|(_, package)| *package).or(encoder)
}

#[cfg(test)]
mod tests {
    use super::{ENCODERS, missing};

    #[test]
    fn the_first_missing_package_is_named() {
        assert_eq!(missing(false, |_| true), None);
        assert_eq!(
            missing(false, |name| name != "nicesrc"),
            Some("gstreamer1.0-nice")
        );
        assert_eq!(
            missing(true, |name| name != "pipewiresrc"),
            Some("gstreamer1.0-pipewire")
        );
        assert_eq!(
            missing(false, |name| name != "pipewiresrc"),
            None,
            "X needs no PipeWire"
        );
        assert_eq!(
            missing(false, |name| !ENCODERS.contains(&name)),
            Some("gstreamer1.0-plugins-ugly")
        );
    }
}
