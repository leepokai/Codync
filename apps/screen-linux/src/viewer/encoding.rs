//! The H.264 encoder and the encoding the host picks for a session's path.

use super::stream::make;
use anyhow::{Result, anyhow};
use gst::prelude::*;

/// Hardware encoders first; x264 is the always-there fallback.
pub(crate) const ENCODERS: &[&str] = &[
    "vah264lpenc",
    "vah264enc",
    "nvh264enc",
    "vaapih264enc",
    "x264enc",
    "openh264enc",
];
const BITRATE_KBPS: u32 = 8000;

/// The encoding the host picks for a session's path (`answer` and `tune`, see `host/src/screen/quality.rs`).
/// `webrtcbin` has no congestion control or bandwidth estimate here, so a remote path gets fixed, lower caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Encoding {
    pub(crate) bitrate_kbps: u32,
    pub(crate) fps: i32,
    /// Longest side of the frames sent, in pixels; `None` = whatever the viewer can show.
    pub(crate) max_long_edge: Option<f64>,
}

impl Encoding {
    pub fn new(asked: codync_screen_protocol::Encoding) -> Self {
        Self {
            bitrate_kbps: (asked.max_bitrate_bps / 1000).clamp(100, BITRATE_KBPS),
            fps: i32::try_from(asked.max_framerate.clamp(1, 60)).unwrap_or(60),
            max_long_edge: Some(f64::from(asked.max_long_edge)).filter(|&l| l >= 320.0),
        }
    }
}

pub fn encoder(bitrate_kbps: u32) -> Result<gst::Element> {
    let name = ENCODERS
        .iter()
        .find(|n| gst::ElementFactory::find(n).is_some())
        .ok_or_else(|| {
            anyhow!("no H.264 encoder: install gstreamer1.0-plugins-ugly (x264) or a VA-API driver")
        })?;
    let e = make(name)?;
    if *name == "x264enc" {
        e.set_property_from_str("tune", "zerolatency");
        e.set_property_from_str("speed-preset", "veryfast");
        e.set_property("key-int-max", 120u32);
    }
    set_bitrate(&e, bitrate_kbps);
    tracing::info!(encoder = name, "video encoder");
    Ok(e)
}

/// The encoder's target bitrate; each of `ENCODERS` takes it while playing.
pub fn set_bitrate(e: &gst::Element, kbps: u32) {
    match e.factory().map(|f| f.name()).as_deref() {
        Some("x264enc") => e.set_property("bitrate", kbps),
        Some("openh264enc") => e.set_property("bitrate", kbps * 1000),
        _ => {
            if e.has_property("bitrate") {
                e.set_property_from_str("bitrate", &kbps.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_encoding_is_clamped_and_a_zero_long_edge_is_no_cap() {
        let encoding = |max_bitrate_bps, max_framerate, max_long_edge| {
            let e = Encoding::new(codync_screen_protocol::Encoding {
                max_bitrate_bps,
                max_framerate,
                max_long_edge,
            });
            (e.bitrate_kbps, e.fps, e.max_long_edge)
        };
        assert_eq!(encoding(4_000_000, 30, 1600), (4000, 30, Some(1600.0)));
        assert_eq!(encoding(16_000_000, 120, 0), (BITRATE_KBPS, 60, None));
        assert_eq!(encoding(1, 0, 0), (100, 1, None));
    }
}
