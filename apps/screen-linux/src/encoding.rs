//! The H.264 encoder and the encoding the host picks for a session's path.

use crate::stream::make;
use anyhow::{Result, anyhow};
use gst::prelude::*;
use serde_json::Value;

/// Hardware encoders first; x264 is the always-there fallback.
const ENCODERS: &[&str] = &[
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
    pub fn new(p: &Value) -> Self {
        let bps = p["maxBitrateBps"]
            .as_u64()
            .unwrap_or(u64::from(BITRATE_KBPS) * 1000)
            .clamp(100_000, u64::from(BITRATE_KBPS) * 1000);
        Self {
            bitrate_kbps: u32::try_from(bps / 1000).unwrap_or(BITRATE_KBPS),
            fps: i32::try_from(p["maxFramerate"].as_i64().unwrap_or(60).clamp(1, 60)).unwrap_or(60),
            max_long_edge: p["maxLongEdge"].as_f64().filter(|&l| l >= 320.0),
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
        // On low-core ARM machines 1080p at 30fps cannot keep up with `veryfast`; the
        // leaky queue drops stale frames instead, so keep the encoder itself cheap.
        e.set_property_from_str("speed-preset", "ultrafast");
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
    use serde_json::json;

    #[test]
    fn host_parameters_are_clamped_and_a_zero_long_edge_is_no_cap() {
        let none = Encoding::new(&json!({}));
        assert_eq!(
            (none.bitrate_kbps, none.fps, none.max_long_edge),
            (BITRATE_KBPS, 60, None)
        );
        let remote = Encoding::new(
            &json!({"maxBitrateBps": 4_000_000, "maxFramerate": 30, "maxLongEdge": 1600}),
        );
        assert_eq!(
            (remote.bitrate_kbps, remote.fps, remote.max_long_edge),
            (4000, 30, Some(1600.0))
        );
        let lan = Encoding::new(
            &json!({"maxBitrateBps": 16_000_000, "maxFramerate": 120, "maxLongEdge": 0}),
        );
        assert_eq!(
            (lan.bitrate_kbps, lan.fps, lan.max_long_edge),
            (BITRATE_KBPS, 60, None)
        );
        assert_eq!(
            Encoding::new(&json!({"maxBitrateBps": 1})).bitrate_kbps,
            100
        );
    }
}
