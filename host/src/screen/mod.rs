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
//! Helper protocol: newline-delimited JSON-RPC 2.0 over the socket, and only with the helper Codync
//! ships: each side checks who the other is before a byte is read ([`peer`]).
//! - helper → host notifications
//!   - `status` [`HelperStatus`]
//!   - `session {session, state: "connected" | "closed"}`
//!   - `candidate {session, candidate}`: ordered ICE candidates and completion for trickle sessions
//!   - `refused {reason, count}`: right after connecting, the hosts it refused since the last report
//!     ([`peer::Refusal`]), for `screen_peer_refused`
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
//!   - macOS: `focusedField {pid?}` → `{app, pid, url?, secure}`: the focused control of that app
//!     (the frontmost one by default), for `type_login` (Linux and Windows read it in the host:
//!     `focus_linux.rs`, `focus_windows.rs`)
//!   - macOS: `driverTools {}` → `{tools}` and `driverCall {name, arguments}` → MCP `CallToolResult`: the
//!     computer-use driver's MCP `tools/list` and `tools/call`, which Codync Screen runs on a pipe only it holds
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
#[cfg(target_os = "linux")]
mod focus_linux;
#[cfg(any(target_os = "linux", test))]
mod focus_tree;
#[cfg(windows)]
mod focus_windows;
mod helper;
#[cfg(target_os = "linux")]
mod helper_tools;
mod lock;
mod login;
#[cfg(unix)]
mod peer;
mod permissions;
mod protocol;
#[cfg_attr(all(windows, not(test)), expect(dead_code, reason = "Windows has no screen helper to report stats yet"))]
mod quality;
mod signaling;
mod viewer;

pub use computer::{Elsewhere, computer, computer_elsewhere, computer_tools, computer_tools_elsewhere};
#[cfg(unix)]
pub use helper::PeerSide;
pub use helper::serve_helpers;
#[cfg(target_os = "linux")]
pub use helper::supervise_linux_helper;
pub use lock::WAIT;
pub use login::Outcome as LoginOutcome;
#[cfg(unix)]
pub use peer::Refusal as PeerRefusal;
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

/// Reports a refused peer on `screen.sock`: which side refused, why, how many times.
#[cfg(unix)]
type RefusalReport = Box<dyn Fn(PeerSide, peer::Refusal, u64) + Send + Sync>;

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

/// Why a viewer's session failed: `remote_screen_finished`'s `error`. Never the helper's own words, which can name
/// paths and devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(windows, expect(dead_code, reason = "only the Linux helper reports a failed stream"))]
pub enum ScreenError {
    /// The helper couldn't answer the viewer's offer.
    Answer,
    /// The screen's capture stopped (Linux: `PipeWire`, or the X display).
    Capture,
    /// The H.264 encoder failed.
    Encode,
    /// Another part of the helper's stream failed.
    Pipeline,
}

impl ScreenError {
    /// The kind the Linux helper's `session` notice names (`apps/screen-linux/src/bus.rs`); one it doesn't know is
    /// the stream's.
    #[cfg(unix)]
    fn from_helper(kind: Option<&str>) -> Self {
        match kind {
            Some("capture") => Self::Capture,
            Some("encode") => Self::Encode,
            _ => Self::Pipeline,
        }
    }
}

#[derive(PartialEq, Eq)]
enum ViewerState {
    Prepared,
    Started,
    #[cfg(any(unix, test))]
    Connected,
    /// Its signaling failed, or the helper said why (`error`).
    Failed(Option<ScreenError>),
}

struct Viewer {
    owner: String,
    ice: IceConfig,
    state: ViewerState,
    /// When `screenPrepare` reserved it (ms).
    opened_at: i64,
    pending_until: i64,
    link_id: u64,
    signaling: Option<signaling::Signaling>,
    /// Someone asked to close it: it counts as expired, so its watcher retries the close until the helper acknowledges,
    /// without the outcome turning `failed`.
    closing: bool,
    /// The encoding the helper was last told to use, and what picks the next.
    tuner: quality::Tuner,
    /// What the helper's `stats` reports added up to.
    summary: quality::Summary,
}

/// A finished session, kept until its watcher reports it (`remote_screen_finished`).
pub struct EndedViewer {
    /// How far it got: `abandoned` (reserved, never offered), `not_connected` (answered, the picture never
    /// connected), `connected`, or `failed` (the helper couldn't answer the offer, or its stream failed).
    pub outcome: &'static str,
    /// Why it failed, when the helper said.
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
            p.insert("error".into(), json!(error));
        }
        p.insert("relay".into(), self.relay.into());
        p.insert("seconds".into(), self.seconds.into());
        p
    }
}

impl Viewer {
    fn ended(&mut self, now: i64) -> EndedViewer {
        let (outcome, error) = match self.state {
            ViewerState::Prepared => ("abandoned", None),
            ViewerState::Started => ("not_connected", None),
            #[cfg(any(unix, test))]
            ViewerState::Connected => ("connected", None),
            ViewerState::Failed(error) => ("failed", error),
        };
        EndedViewer {
            outcome,
            error,
            relay: !self.ice.ice_servers.is_empty(),
            seconds: (now - self.opened_at).max(0) / 1000,
            summary: std::mem::take(&mut self.summary),
        }
    }

    fn started(&self) -> bool {
        !matches!(self.state, ViewerState::Prepared | ViewerState::Failed(_))
    }

    #[cfg(any(unix, test))]
    fn media_connected(&self) -> bool {
        self.state == ViewerState::Connected
    }

    fn failed(&self) -> bool {
        matches!(self.state, ViewerState::Failed(_))
    }

    fn expired(&self, now: i64) -> bool {
        self.closing || self.failed() || self.ice.expires_at <= now || (!self.started() && self.pending_until <= now)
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
    /// Linux: the pid of the `codync-screen` this host started, the only helper it takes (0: none).
    #[cfg(target_os = "linux")]
    helper_pid: std::sync::atomic::AtomicU32,
    /// Reports a refused peer (`screen_peer_refused`); set by [`serve_helpers`].
    #[cfg(unix)]
    on_refused: std::sync::OnceLock<RefusalReport>,
    /// The peers this host refused, by reason, so a retrying one is reported now and then.
    #[cfg(unix)]
    refusals: Mutex<HashMap<peer::Refusal, helper::RefusalTally>>,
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
            #[cfg(target_os = "linux")]
            helper_pid: std::sync::atomic::AtomicU32::new(0),
            #[cfg(unix)]
            on_refused: std::sync::OnceLock::new(),
            #[cfg(unix)]
            refusals: Mutex::default(),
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
        let computer_use = self.computer_use();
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
            // Who that is, for one that isn't a bot here (another computer's: "lead on laptop").
            "agentName": c.agent.as_ref().map(|h| h.name.as_str()),
            "computerUse": computer_use,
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
