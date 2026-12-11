//! Remote screen: the phone views and controls this computer over WebRTC, and
//! bots operate it through the built-in `computer` MCP server (`mcp.rs`, `computer.rs`).
//!
//! Capture, encoding and the phone's input live in a separate *screen helper*
//! that connects to `~/.codync/screen.sock` — on macOS `CodyncScreen.app`
//! (a signed bundle, so Screen Recording / Accessibility grants stick), on
//! Linux `codync-screen` (xdg portals + `GStreamer`). The host stays the only
//! network-facing process: it relays WebRTC signaling, gates access (on by
//! default where there is a desktop, toggled only from this computer) and arbitrates control between
//! the user and bots. Bots act through the computer-use driver (`cua.rs`), which Codync Screen
//! starts on macOS and the host starts on Windows and Linux.
//!
//! Helper protocol: newline-delimited JSON-RPC 2.0 over the socket.
//! - helper → host notifications
//!   - `status` [`HelperStatus`]
//!   - `session {session, state: "connected" | "closed" | "failed", error?}`
//!   - `candidate {session, candidate}`: ordered ICE candidates and completion for trickle sessions
//!   - `stats {session, localType, localAddress, localProtocol, remoteType, remoteAddress, rttMs, fractionLost,
//!     packetsLost, packetsSent, availableBitrate, fps, width, height, qualityLimitation, pli, keyframes}`, every
//!     field optional: at ICE connected and every few seconds after ([`quality::Sample`])
//! - host → helper requests
//!   - `answer {session, sdp, trickle?, display?, iceServers, maxBitrateBps, maxFramerate, maxLongEdge}`
//!     → `{sdp}`: incremental ICE when negotiated by `screenPrepare`, complete SDP otherwise.
//!   - `tune {session, maxBitrateBps, maxFramerate, maxLongEdge}` → `{}`: the encoding for the session's path and
//!     bandwidth ([`quality::Profile`]; `maxLongEdge` 0 = no cap)
//!   - `candidate {session, candidate}` → `{}`: apply one candidate after answering.
//!   - `close {session}`, `closeAll {}`
//!   - `focusedField {pid?}` → `{app, pid, url?, secure}`: the focused control of that app (the
//!     frontmost one by default), for `type_login`
//!   - macOS: `driver {}` → `{socket}`: starts the computer-use driver if it isn't running
//!   - Linux, for bots on desktops the driver doesn't support (`helper_tools.rs`):
//!     `screenshot {display, width, height}` → `{data}` (base64 JPEG, exactly that size);
//!     `input {display, event}` → `{}` (display points); `uiTree {display}` → `{app, tree}`;
//!     `openApp {name}` → `{}`
//!
//! The phone's input travels straight to the helper over WebRTC data channels
//! (`input-fast` unordered for moves and scrolls, `input` reliable): `move`, `click`, `drag`, `scroll`,
//! `text`, `key` in display points, plus `down`/`up` for touch drags and `clipboard {text}`.

mod computer;
mod cua;
mod helper;
#[cfg(target_os = "linux")]
mod helper_tools;
mod lock;
mod permissions;
mod protocol;
#[cfg_attr(all(windows, not(test)), expect(dead_code, reason = "Windows has no screen helper to report stats yet"))]
mod quality;
mod signaling;
mod viewer;

pub use computer::{computer, computer_tools, read_only as computer_tool_reads};
pub use helper::serve_helpers;
#[cfg(target_os = "linux")]
pub use helper::supervise_linux_helper;
pub use lock::WAIT;
pub use viewer::{IceConfig, watch_viewer};

use crate::LockExt;
use anyhow::{Result, anyhow, bail};
use helper::{Link, graphical_session};
use protocol::HelperStatus;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::sync::{broadcast, watch};

/// Lets the UI react to an action before the follow-up screenshot.
#[cfg(target_os = "linux")]
const SETTLE: Duration = Duration::from_millis(400);
const HELPER_TIMEOUT: Duration = Duration::from_secs(15);
const KV_ENABLED: &str = "screen_enabled";

#[derive(Default)]
struct Control {
    /// The device that took over (its key): bots may only look while it has a screen session.
    user: Option<String>,
    /// The session using the computer: the computer lock (`lock.rs`).
    agent: Option<lock::Holder>,
}

#[derive(PartialEq, Eq)]
enum ViewerState {
    Prepared,
    Started,
    #[cfg(any(unix, test))]
    Connected,
    Failed,
}

/// Privacy-safe failure category reported when a screen session ends with `outcome == "failed"`.
#[cfg_attr(all(windows, not(test)), expect(dead_code, reason = "Windows has no screen helper yet"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenError {
    Offer,
    Capture,
    Encode,
    Webrtc,
    Pipeline,
    Eos,
    Other,
}

impl ScreenError {
    #[cfg(any(unix, test))]
    pub(super) fn from_helper(raw: Option<&str>) -> Self {
        match raw {
            Some("capture") => Self::Capture,
            Some("encode") => Self::Encode,
            Some("webrtc") => Self::Webrtc,
            Some("pipeline") => Self::Pipeline,
            Some("eos") => Self::Eos,
            Some("offer") => Self::Offer,
            _ => Self::Other,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Offer => "offer",
            Self::Capture => "capture",
            Self::Encode => "encode",
            Self::Webrtc => "webrtc",
            Self::Pipeline => "pipeline",
            Self::Eos => "eos",
            Self::Other => "other",
        }
    }
}

struct Viewer {
    owner: String,
    ice: IceConfig,
    state: ViewerState,
    error: Option<ScreenError>,
    /// When `screenPrepare` reserved it (ms).
    opened_at: i64,
    pending_until: i64,
    link_id: u64,
    signaling: Option<signaling::Signaling>,
    /// The encoding the helper was last told to use, and what picks the next.
    tuner: quality::Tuner,
    /// What the helper's `stats` reports added up to.
    summary: quality::Summary,
}

/// A finished session, kept until its watcher reports it (`remote_screen_finished`).
pub struct EndedViewer {
    /// How far it got: `abandoned` (reserved, never offered), `not_connected` (answered, the picture never
    /// connected), `connected`, or `failed` (the helper couldn't answer the offer or the pipeline failed).
    pub outcome: &'static str,
    /// Privacy-safe failure category when `outcome == "failed"`.
    pub error: Option<ScreenError>,
    /// Through TURN servers the cloud handed out.
    pub relay: bool,
    pub seconds: i64,
    /// The path and picture the helper's reports measured.
    pub summary: quality::Summary,
}

impl EndedViewer {
    /// What `remote_screen_finished` and the `screen session ended` log line carry: the outcome, whether through
    /// TURN, how long it lasted from `screenPrepare`, and what the helper measured ([`quality::Summary::fields`]).
    pub fn fields(&self) -> serde_json::Map<String, Value> {
        let mut p = self.summary.fields();
        p.insert("outcome".into(), self.outcome.into());
        if let Some(error) = self.error {
            p.insert("error".into(), error.as_str().into());
        }
        p.insert("relay".into(), self.relay.into());
        p.insert("seconds".into(), self.seconds.into());
        p
    }
}

impl Viewer {
    fn ended(&mut self, now: i64) -> EndedViewer {
        let outcome = match self.state {
            ViewerState::Prepared => "abandoned",
            ViewerState::Started => "not_connected",
            #[cfg(any(unix, test))]
            ViewerState::Connected => "connected",
            ViewerState::Failed => "failed",
        };
        EndedViewer {
            outcome,
            error: (self.state == ViewerState::Failed).then_some(self.error).flatten(),
            relay: !self.ice.ice_servers.is_empty(),
            seconds: (now - self.opened_at).max(0) / 1000,
            summary: std::mem::take(&mut self.summary),
        }
    }

    fn started(&self) -> bool {
        !matches!(self.state, ViewerState::Prepared | ViewerState::Failed)
    }

    #[cfg(any(unix, test))]
    fn media_connected(&self) -> bool {
        self.state == ViewerState::Connected
    }

    fn expired(&self, now: i64) -> bool {
        self.state == ViewerState::Failed
            || self.ice.expires_at <= now
            || (!self.started() && self.pending_until <= now)
    }
}

pub struct Screen {
    /// The user's choice; `None` until they make one (see [`Screen::enabled`]).
    enabled: Mutex<Option<bool>>,
    events: broadcast::Sender<Value>,
    link: Mutex<Option<Arc<Link>>>,
    status: Mutex<HelperStatus>,
    control: Mutex<Control>,
    sessions: Mutex<HashMap<String, Viewer>>,
    /// Sessions that ended, until `watch_viewer` reports them.
    ended: Mutex<HashMap<String, EndedViewer>>,
    driver: cua::Driver,
    #[cfg_attr(windows, expect(dead_code, reason = "Windows has no screen helper yet"))]
    next_link: AtomicU64,
    #[cfg_attr(windows, expect(dead_code, reason = "Windows has no screen helper yet"))]
    helper_generation: watch::Sender<u64>,
}

impl Screen {
    pub fn new(enabled: Option<bool>, events: broadcast::Sender<Value>) -> Self {
        let (helper_generation, _) = watch::channel(0);
        Self {
            enabled: Mutex::new(enabled),
            events,
            link: Mutex::default(),
            status: Mutex::default(),
            control: Mutex::default(),
            sessions: Mutex::default(),
            ended: Mutex::default(),
            driver: cua::Driver::default(),
            next_link: AtomicU64::new(1),
            helper_generation,
        }
    }

    pub fn load_enabled(store: &crate::store::Store) -> Option<bool> {
        match store.kv_get(KV_ENABLED).as_deref() {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None,
        }
    }

    /// On by default wherever there is a screen to share: always on macOS, and on Linux
    /// only while a graphical session is up (checked live, so a headless server stays off
    /// and a desktop that logs in after the host started turns on).
    pub fn enabled(&self) -> bool {
        (*self.enabled.locked()).unwrap_or_else(graphical_session)
    }

    /// What clients show: availability, permissions, displays, who's in control.
    pub fn state(&self) -> Value {
        let st = self.status.locked().clone();
        let connected = self.link.locked().is_some();
        let viewers = self.sessions.locked().values().filter(|v| v.started()).count();
        let c = self.control.locked();
        json!({
            "enabled": self.enabled(),
            "connected": connected,
            "platform": st.platform,
            "permissionApp": st.permission_app,
            "capture": st.capture,
            "input": st.input,
            "displays": st.displays,
            "userControl": c.user.is_some(),
            "agentBot": c.agent.as_ref().map(|h| h.bot.as_str()),
            "computerUse": self.computer_use(),
            "viewers": viewers,
        })
    }

    fn emit(&self) {
        let _ = self.events.send(json!({"type": "screen", "screen": self.state()}));
    }

    fn link(&self) -> Result<Arc<Link>> {
        self.with_link(|link| Ok(link.clone()))
    }

    fn with_link<T>(&self, action: impl FnOnce(&Arc<Link>) -> Result<T>) -> Result<T> {
        if !self.enabled() {
            bail!("Remote screen is turned off on this computer. Turn it on in Codync's menu there.");
        }
        let slot = self.link.locked();
        let link = slot.as_ref().ok_or_else(|| anyhow!("The screen helper isn't running on this computer."))?;
        action(link)
    }

    #[cfg(target_os = "linux")]
    fn display(&self, id: Option<u32>) -> Result<protocol::Display> {
        let st = self.status.locked();
        let found = match id {
            Some(id) => st.displays.iter().find(|d| d.id == id),
            None => st.displays.iter().find(|d| d.main).or_else(|| st.displays.first()),
        };
        found.cloned().ok_or_else(|| anyhow!("no such display"))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    pub(super) fn retina() -> protocol::Display {
        protocol::Display { id: 1, name: "Built-in".into(), width: 1512.0, height: 982.0, main: true }
    }
}
