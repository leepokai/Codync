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
//! starts on macOS and the host starts on Windows and Linux, or on GNOME and KDE through the portal session
//! `codync-screen` holds (`portal_tools.rs`).
//!
//! What the host and a helper say to each other is `codync-screen-protocol` (`host/crates/screen-protocol`), and only
//! with the helper Codync ships: each side checks who the other is before a byte is read ([`peer`]). `type_login` reads
//! the focused control through Codync Screen on macOS, and in the host on Linux and Windows (`codync-computer`).
//!
//! The phone's input travels straight to the helper over WebRTC data channels
//! (`input-fast` unordered for moves and scrolls, `input` reliable): `move`, `click`, `drag`, `scroll`,
//! `text`, `key` in display points, plus `down`/`up` for touch drags and `clipboard {text}`.

mod capability;
mod computer;
mod cua;
mod helper;
mod lock;
mod login;
#[cfg(any(target_os = "linux", test))]
mod once_off;
#[cfg(unix)]
mod peer;
mod permissions;
#[cfg(target_os = "linux")]
mod portal_tools;
#[cfg_attr(all(windows, not(test)), expect(dead_code, reason = "Windows has no screen helper to report stats yet"))]
mod quality;
mod signaling;
mod viewer;

pub use capability::{Capability, watch as watch_capabilities};
pub use computer::{Elsewhere, computer, computer_elsewhere, computer_tools, computer_tools_elsewhere};
#[cfg(unix)]
pub use helper::PeerSide;
pub use helper::serve_helpers;
#[cfg(target_os = "linux")]
pub use helper::supervise_linux_helper;
pub use lock::WAIT;
pub use login::Outcome as LoginOutcome;
pub use viewer::{IceConfig, watch_viewer};

use crate::LockExt;
use anyhow::{Result, anyhow, bail};
use codync_screen_protocol::Status;
#[cfg(unix)]
use codync_screen_protocol::{Refusal, StreamFailure};
use helper::{Link, graphical_session};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::sync::{broadcast, watch};

/// Reports a refused peer on `screen.sock`: which side refused, why, how many times.
#[cfg(unix)]
type RefusalReport = Box<dyn Fn(PeerSide, Refusal, u64) + Send + Sync>;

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

#[cfg(unix)]
impl From<StreamFailure> for ScreenError {
    fn from(failure: StreamFailure) -> Self {
        match failure {
            StreamFailure::Capture => Self::Capture,
            StreamFailure::Encode => Self::Encode,
            StreamFailure::Pipeline => Self::Pipeline,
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
    /// Linux: the `GStreamer` the helper ran on (1.20 can't tell the path).
    pub gstreamer: Option<String>,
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
        if let Some(version) = &self.gstreamer {
            p.insert("gstreamer".into(), version.as_str().into());
        }
        p.insert("relay".into(), self.relay.into());
        p.insert("seconds".into(), self.seconds.into());
        p
    }
}

impl Viewer {
    fn ended(&mut self, now: i64, gstreamer: Option<String>) -> EndedViewer {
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
            gstreamer,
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
    status: Mutex<Status>,
    control: Mutex<Control>,
    sessions: Mutex<HashMap<String, Viewer>>,
    /// Sessions that ended, until `watch_viewer` reports them.
    ended: Mutex<HashMap<String, EndedViewer>>,
    #[cfg(not(target_os = "macos"))]
    driver: codync_computer::cua::Daemon,
    #[cfg_attr(windows, expect(dead_code, reason = "Windows has no screen helper yet"))]
    next_link: AtomicU64,
    #[cfg_attr(windows, expect(dead_code, reason = "Windows has no screen helper yet"))]
    helper_generation: watch::Sender<u64>,
    /// Linux: the pid of the `codync-screen` this host started, the only helper it takes (0: none).
    #[cfg(target_os = "linux")]
    helper_pid: std::sync::atomic::AtomicU32,
    /// Linux: whether the helper can run and the desktop has an accessibility service, looked at now and then.
    #[cfg(target_os = "linux")]
    health: Mutex<helper::Health>,
    /// Linux: whether the helper has a reason to run: Remote screen is on, a bot may use the computer, or someone is
    /// setting it up.
    #[cfg(target_os = "linux")]
    wanted: std::sync::atomic::AtomicBool,
    /// Linux: until when the helper runs for someone setting it up.
    #[cfg(target_os = "linux")]
    setting_up: Mutex<Option<std::time::Instant>>,
    /// Linux: the bots whose chat says the desktop has to approve the screen, until it did.
    #[cfg(target_os = "linux")]
    asked: Mutex<std::collections::HashSet<String>>,
    /// Reports a refused peer (`screen_peer_refused`); set by [`serve_helpers`].
    #[cfg(unix)]
    on_refused: std::sync::OnceLock<RefusalReport>,
    /// The peers this host refused, by reason, so a retrying one is reported now and then.
    #[cfg(unix)]
    refusals: Mutex<HashMap<Refusal, helper::RefusalTally>>,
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
            #[cfg(not(target_os = "macos"))]
            driver: cua::daemon(),
            next_link: AtomicU64::new(1),
            helper_generation,
            #[cfg(target_os = "linux")]
            helper_pid: std::sync::atomic::AtomicU32::new(0),
            #[cfg(target_os = "linux")]
            health: Mutex::default(),
            #[cfg(target_os = "linux")]
            wanted: std::sync::atomic::AtomicBool::default(),
            #[cfg(target_os = "linux")]
            setting_up: Mutex::default(),
            #[cfg(target_os = "linux")]
            asked: Mutex::default(),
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
        let capabilities = self.capabilities();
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
            "capabilities": capabilities,
            "viewers": viewers,
        })
    }

    fn emit(&self) {
        let _ = self.events.send(json!({"type": "screen", "screen": self.state()}));
    }

    /// The helper, for bots and for setting up; on macOS only while Remote screen is on.
    fn link(&self) -> Result<Arc<Link>> {
        if cfg!(target_os = "macos") { self.viewer_link() } else { self.connected(|link| Ok(link.clone())) }
    }

    /// The helper, for people viewing: only while Remote screen is on.
    fn viewer_link(&self) -> Result<Arc<Link>> {
        self.with_viewer_link(|link| Ok(link.clone()))
    }

    fn with_viewer_link<T>(&self, action: impl FnOnce(&Arc<Link>) -> Result<T>) -> Result<T> {
        if !self.enabled() {
            bail!("Remote screen is turned off on this computer. Turn it on in Codync's menu there.");
        }
        self.connected(action)
    }

    fn connected<T>(&self, action: impl FnOnce(&Arc<Link>) -> Result<T>) -> Result<T> {
        let slot = self.link.locked();
        let link = slot.as_ref().ok_or_else(|| anyhow!("The screen helper isn't running on this computer."))?;
        action(link)
    }

    #[cfg(target_os = "linux")]
    fn display(&self, id: Option<u32>) -> Result<codync_screen_protocol::Display> {
        let st = self.status.locked();
        let found = match id {
            Some(id) => st.displays.iter().find(|d| d.id == id),
            None => st.displays.iter().find(|d| d.main).or_else(|| st.displays.first()),
        };
        found.cloned().ok_or_else(|| anyhow!("no such display"))
    }
}

/// A line in `bot`'s chat.
#[cfg(any(target_os = "linux", test))]
fn notice(hub: &crate::hub::Hub, bot: &str, text: &str) {
    use crate::store::{EntryKind, Lane};
    hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot), &json!({"text": text}));
}

#[cfg(all(test, unix))]
mod tests {
    use codync_screen_protocol::Display;

    pub(super) fn retina() -> Display {
        Display { id: 1, name: "Built-in".into(), width: 1512.0, height: 982.0, main: true, desktop: None }
    }
}
