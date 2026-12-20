//! What a helper tells the host.

use crate::Candidate;
use serde::{Deserialize, Serialize};

/// A helper's notification: `{"method", "params"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Notification {
    /// On connecting, and whenever it changes.
    Status(Status),
    Session {
        session: String,
        #[serde(flatten)]
        state: SessionState,
    },
    /// An ordered ICE candidate, or their completion, of a trickle session.
    Candidate { session: String, candidate: Candidate },
    /// Right after connecting: the hosts it refused since the last report, for `screen_peer_refused`.
    Refused { reason: Refusal, count: u64 },
    /// Once ICE connects and every few seconds after.
    Stats {
        session: String,
        #[serde(flatten)]
        sample: Box<Sample>,
    },
}

/// What the helper reports about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Status {
    /// [`crate::PROTOCOL`], as this helper speaks it.
    #[serde(default = "first_protocol")]
    pub protocol: u32,
    #[serde(default)]
    pub platform: String,
    /// Name to look for in the operating system's permission settings.
    #[serde(default)]
    pub permission_app: String,
    #[serde(default)]
    pub displays: Vec<Display>,
    /// Screen capture is permitted.
    #[serde(default)]
    pub capture: bool,
    /// Input injection (and the accessibility tree) is permitted.
    #[serde(default)]
    pub input: bool,
    /// Both directions support incremental ICE candidates.
    #[serde(default)]
    pub trickle: bool,
    /// Linux: how the desktop's screen-sharing portals stand, once the helper knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portal: Option<PortalGrant>,
    /// Linux: the `GStreamer` it runs on, e.g. `1.24`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gstreamer: Option<String>,
}

/// What became of asking the desktop for screen and control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum PortalGrant {
    /// This session has no such portals, and no X display either.
    Missing,
    /// Asking the desktop for what it remembers, without anyone pressing a button.
    Reopening,
    /// Granted, and restored without a dialog next time.
    Remembered,
    /// Granted until the helper quits: the desktop asks again.
    Forgotten,
}

/// What a helper that names no protocol speaks.
fn first_protocol() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Display {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Size in points: what input events count in.
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub main: bool,
    /// Linux: where the desktop places it, when its windows are measured in other units than its points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<Placement>,
}

/// A display on the whole desktop, in the desktop's logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    /// Points to one logical pixel: 2 on a 200 % monitor whose points are its own pixels.
    pub scale: f64,
}

/// How a viewer's session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum SessionState {
    Connected,
    Closed,
    /// Its stream failed, and this ended it.
    Failed {
        error: StreamFailure,
    },
}

/// What broke a session's stream: a fixed kind, never the helper's own words, which can name paths and devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum StreamFailure {
    /// The screen's capture (Linux: `PipeWire`, the X display, or the shared X capture feeding the stream).
    Capture,
    /// The H.264 encoder.
    Encode,
    /// Any other part of the stream.
    #[serde(other)]
    Pipeline,
}

/// Why one side of `screen.sock` hung up on the other, as `screen_peer_refused` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Refusal {
    /// The kernel couldn't say who the peer is (it may have quit already).
    Unidentified,
    /// macOS: not signed by Codync's team as the expected program.
    WrongSignature,
    /// Linux: another user's process, not the helper this host started, or not the host that started this helper.
    NotOurs,
}

/// One `stats` report; any field may be missing (the Linux helper has fewer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Sample {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_protocol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<f64>,
    /// From the viewer's last receiver report, 0–1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fraction_lost: Option<f64>,
    /// Counters take any JSON number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packets_lost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packets_sent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_bitrate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality_limitation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pli: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyframes: Option<f64>,
    /// The DTLS version as WebRTC names it (macOS): `FEFC` is DTLS 1.3, the version that carries the hybrid ML-KEM exchange.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_version: Option<String>,
}
