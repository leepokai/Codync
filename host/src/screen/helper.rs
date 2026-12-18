//! The screen helper's socket: accepting helpers, JSON-RPC requests to them, and the Linux helper process.
//! Windows has no screen helper yet, so nothing listens there.

use super::HELPER_TIMEOUT;
#[cfg(unix)]
use super::Screen;
#[cfg(unix)]
use super::protocol::HelperStatus;
#[cfg(unix)]
use super::quality::Profile;
use crate::LockExt;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;
#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

pub(super) type Pending = Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>;

/// One connected screen helper.
pub(super) struct Link {
    pub(super) id: u64,
    pub(super) tx: mpsc::UnboundedSender<String>,
    pub(super) pending: Pending,
    pub(super) next_id: AtomicI64,
}

impl Link {
    pub(super) async fn request(&self, method: &str, params: Value) -> Result<Value> {
        // Permission dialogs wait for a person; normal helper calls should still fail quickly.
        let timeout = if method == "requestPermission" { Duration::from_mins(2) } else { HELPER_TIMEOUT };
        self.request_within(method, params, timeout).await
    }

    /// A request that may take up to `timeout` (a computer-use driver call).
    pub(super) async fn request_within(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.locked().insert(id, tx);
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        if self.tx.send(line).is_err() {
            self.pending.locked().remove(&id);
            bail!("the screen helper disconnected");
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(message))) => Err(anyhow!(message)),
            Ok(Err(_)) => bail!("the screen helper disconnected"),
            Err(_) => {
                self.pending.locked().remove(&id);
                bail!("the screen helper didn't answer `{method}` in time")
            }
        }
    }
}

#[cfg(windows)]
pub async fn serve_helpers(_hub: Arc<crate::hub::Hub>) {}

/// Which side of `screen.sock` refused the other.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerSide {
    /// The host refused a helper.
    Host,
    /// The helper refused a host, reported once it reached the real one.
    Helper,
}

/// How often the host logs and reports one kind of refused peer: a process that retries every few
/// seconds (a helper left over from another build) would otherwise fill the log and analytics.
#[cfg(unix)]
const REFUSAL_REPORT_EVERY: Duration = Duration::from_mins(10);

/// The peers refused for one reason.
#[cfg(unix)]
#[derive(Default)]
pub(super) struct RefusalTally {
    /// Refused since the last report.
    unreported: u64,
    reported: Option<Instant>,
}

/// Accepts screen helpers on `~/.codync/screen.sock`. The newest connection that passes
/// [`super::peer`]'s check wins; one that fails is closed unread and never displaces the current helper.
#[cfg(unix)]
pub async fn serve_helpers(hub: Arc<crate::hub::Hub>) {
    let screen = hub.screen.clone();
    let reporter = Arc::downgrade(&hub);
    let _ = screen.on_refused.set(Box::new(move |side, reason, count| {
        if let Some(hub) = reporter.upgrade() {
            crate::analytics::screen_peer_refused(&hub, side, reason, count);
        }
    }));
    let unverified = super::peer::unverified_allowed();
    if unverified {
        tracing::warn!("taking any screen helper: CODYNC_SCREEN_HELPER_UNVERIFIED is set (development e2e only)");
    }
    let path = crate::service::data_dir().join("screen.sock");
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), path = %path.display(), "can't listen for the screen helper");
            return;
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
            tracing::warn!(error = format!("{error:#}"), "couldn't restrict the screen helper socket");
        }
    }
    // Retried every second: one warn per failure streak, the retries at `debug`.
    let mut failing = false;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                failing = false;
                #[cfg(target_os = "linux")]
                let spawned = Some(screen.helper_pid.load(Ordering::Relaxed)).filter(|&pid| pid != 0);
                #[cfg(not(target_os = "linux"))]
                let spawned = None;
                let checked = if unverified { Ok(()) } else { super::peer::check_helper(&stream, spawned) };
                match checked {
                    Ok(()) => drop(tokio::spawn(run_link(screen.clone(), stream))),
                    Err(reason) => screen.refused(reason),
                }
            }
            Err(error) => {
                if std::mem::replace(&mut failing, true) {
                    tracing::debug!(error = format!("{error:#}"), "screen helper accept failed");
                } else {
                    tracing::warn!(error = format!("{error:#}"), "screen helper accept failed");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn graphical_session() -> bool {
    true
}

#[cfg(windows)]
pub(super) fn graphical_session() -> bool {
    false
}

/// A Wayland socket in this user's runtime dir, or a running X server.
#[cfg(target_os = "linux")]
pub(super) fn graphical_session() -> bool {
    let has = |dir: &std::path::Path, prefix: &str| {
        std::fs::read_dir(dir)
            .is_ok_and(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with(prefix)))
    };
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| has(dir.as_ref(), "wayland-"))
        || has(std::path::Path::new("/tmp/.X11-unix"), "X")
}

/// Linux: the host runs `codync-screen` itself while Remote screen is on (on macOS
/// launchd runs Codync Screen for the app). Restarts it if it exits; stops it when turned off.
#[cfg(target_os = "linux")]
pub async fn supervise_linux_helper(screen: Arc<Screen>) {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("codync-screen")));
    let program = exe.filter(|p| p.is_file()).unwrap_or_else(|| "codync-screen".into());
    let mut child: Option<(tokio::process::Child, Instant)> = None;
    let mut restarts = Restarts::default();
    let mut next_start = Instant::now();
    loop {
        if let Some((c, started)) = child.as_mut()
            && let Ok(Some(status)) = c.try_wait()
        {
            if restarts.exited(started.elapsed()) {
                tracing::warn!(
                    program = %program.display(), %status, exits = QUICK_EXITS,
                    "codync-screen keeps exiting right after it starts (its own error is logged just before, \
                     e.g. missing GStreamer libraries); retrying less often, up to every 2 minutes"
                );
            }
            child = None;
            screen.helper_pid.store(0, Ordering::Relaxed);
        }
        if !screen.enabled() {
            if let Some((mut c, _)) = child.take() {
                let _ = c.kill().await;
                screen.helper_pid.store(0, Ordering::Relaxed);
            }
            restarts = Restarts::default();
            next_start = Instant::now();
        } else if child.is_none() && Instant::now() >= next_start {
            match tokio::process::Command::new(&program).kill_on_drop(true).spawn() {
                Ok(c) => {
                    screen.helper_pid.store(c.id().unwrap_or(0), Ordering::Relaxed);
                    child = Some((c, Instant::now()));
                }
                Err(error) => {
                    if restarts.exited(Duration::ZERO) {
                        tracing::warn!(
                            %error, program = %program.display(),
                            "can't start codync-screen; retrying less often, up to every 2 minutes"
                        );
                    }
                }
            }
            next_start = Instant::now() + restarts.next_wait();
        } else if child.is_some() && screen.link.locked().is_some() {
            restarts = Restarts::default();
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// A helper that exits this soon after starting can't run here yet: missing `GStreamer` libraries,
/// which a cloud computer's setup installs a minute or two after the host starts.
#[cfg(target_os = "linux")]
const QUICK_EXIT: Duration = Duration::from_secs(10);
/// Quick exits in a row that make a failing streak.
#[cfg(target_os = "linux")]
const QUICK_EXITS: u32 = 3;

/// When to start the helper again: doubling waits up to 30 s, up to 2 minutes during a failing
/// streak, so a helper that can't run yet comes up by itself soon after it can, without flooding the log.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Restarts {
    quick_exits: u32,
    wait: Duration,
}

#[cfg(target_os = "linux")]
impl Restarts {
    /// Counts an exit after running for `ran`; true when it starts a failing streak (say why once).
    fn exited(&mut self, ran: Duration) -> bool {
        if ran >= QUICK_EXIT {
            self.quick_exits = 0;
            return false;
        }
        self.quick_exits += 1;
        self.quick_exits == QUICK_EXITS
    }

    /// The wait after this start before the next one.
    fn next_wait(&mut self) -> Duration {
        let cap = if self.quick_exits >= QUICK_EXITS { Duration::from_mins(2) } else { Duration::from_secs(30) };
        self.wait = (self.wait * 2).clamp(Duration::from_secs(1), cap);
        self.wait
    }
}

#[cfg(unix)]
async fn run_link(screen: Arc<Screen>, stream: UnixStream) {
    let mut generation = screen.helper_generation.subscribe();
    let (rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let link = Arc::new(Link {
        id: screen.next_link.fetch_add(1, Ordering::Relaxed),
        tx,
        pending: Mutex::default(),
        next_id: AtomicI64::new(1),
    });
    {
        let mut slot = screen.link.locked();
        *slot = Some(link.clone());
        screen.reset_helper_state();
        screen.helper_generation.send_replace(link.id);
    }
    tracing::info!("screen helper connected");
    let writer = tokio::spawn(async move {
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if wr.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    });
    let mut lines = BufReader::new(rd).lines();
    loop {
        let packet = tokio::select! {
            packet = lines.next_line() => { let Ok(Some(packet)) = packet else { break }; packet }
            changed = generation.changed() => {
                if changed.is_err() || *generation.borrow() != link.id { break; }
                continue;
            }
        };
        let Ok(msg) = serde_json::from_str::<Value>(&packet) else {
            tracing::debug!(packet, "ignoring non-JSON from the screen helper");
            continue;
        };
        // Keep replacement atomic with every notification's state changes.
        let current = screen.link.locked();
        if current.as_ref().is_none_or(|current| current.id != link.id) {
            break;
        }
        let announce = handle_message(&screen, &link, &msg);
        drop(current);
        if announce {
            screen.emit();
        }
    }
    writer.abort();
    link.pending.locked().clear();
    let current = {
        let mut slot = screen.link.locked();
        let current = slot.as_ref().is_some_and(|l| l.id == link.id);
        if current {
            *slot = None;
            screen.reset_helper_state();
        }
        current
    };
    if current {
        screen.emit();
    }
    tracing::info!("screen helper disconnected");
}

/// Applies one message from the helper; true when clients should hear about the change.
#[cfg(unix)]
fn handle_message(screen: &Arc<Screen>, link: &Arc<Link>, msg: &Value) -> bool {
    match (msg["method"].as_str(), msg["id"].as_i64()) {
        (None, Some(id)) => {
            if let Some(waiter) = link.pending.locked().remove(&id) {
                let res = match msg.get("error") {
                    Some(e) => Err(e["message"].as_str().map_or_else(|| e.to_string(), str::to_owned)),
                    None => Ok(msg["result"].clone()),
                };
                let _ = waiter.send(res);
            }
            false
        }
        (Some("status"), _) => match serde_json::from_value::<HelperStatus>(msg["params"].clone()) {
            Ok(st) => {
                *screen.status.locked() = st;
                true
            }
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "bad status from the screen helper");
                false
            }
        },
        (Some("candidate"), _) => {
            if let Some(session) = msg["params"]["session"].as_str() {
                screen.helper_candidate(session, msg["params"]["candidate"].clone());
            }
            false
        }
        (Some("refused"), _) => {
            let params = &msg["params"];
            if let Some(reason) = params["reason"].as_str().and_then(super::peer::Refusal::parse) {
                let count = params["count"].as_u64().unwrap_or(1);
                tracing::warn!(
                    ?reason,
                    count,
                    "the screen helper refused processes posing as codync-host before reaching this one"
                );
                screen.report_refusal(PeerSide::Helper, reason, count);
            }
            false
        }
        (Some("stats"), _) => {
            let Some(session) = msg["params"]["session"].as_str() else { return false };
            let sample = match serde_json::from_value(msg["params"].clone()) {
                Ok(sample) => sample,
                Err(error) => {
                    tracing::warn!(session, error = format!("{error:#}"), "bad stats from the screen helper");
                    return false;
                }
            };
            if let Some((previous, profile)) = screen.session_stats(session, &sample) {
                tune(screen.clone(), link.clone(), session.to_owned(), previous, profile);
            }
            false
        }
        (Some("session"), _) => {
            let Some(session) = msg["params"]["session"].as_str() else { return false };
            match msg["params"]["state"].as_str() {
                Some("closed") => screen.remove_session(session),
                Some("failed") => {
                    let error = super::ScreenError::from_helper(msg["params"]["error"].as_str());
                    tracing::warn!(session, kind = ?error, "the screen helper ended a session whose stream failed");
                    screen.session_failed(session, error)
                }
                Some("connected") => {
                    screen.session_connected(session);
                    false
                }
                _ => false,
            }
        }
        (Some(method), _) => {
            tracing::debug!(method, "unknown screen helper notification");
            false
        }
        _ => false,
    }
}

/// Moves a session to the encoding its path calls for; a failure is asked again at the next report.
#[cfg(unix)]
fn tune(screen: Arc<Screen>, link: Arc<Link>, session: String, previous: Profile, profile: Profile) {
    tokio::spawn(async move {
        let mut params = profile.params();
        params["session"] = json!(session);
        match link.request("tune", params).await {
            Ok(_) => tracing::info!(session, ?profile, "screen session tuned to its path"),
            Err(error) => {
                let error = format!("{error:#}");
                if screen.tune_failed(&session, profile, previous) {
                    tracing::warn!(session, error, "couldn't tune the screen session");
                } else {
                    tracing::debug!(session, error, "couldn't tune the screen session");
                }
            }
        }
    });
}

#[cfg(unix)]
impl Screen {
    /// A peer this host refused: logged and reported, the first right away and then the count since,
    /// at most once per [`REFUSAL_REPORT_EVERY`] for each reason (refusals after the last report of a
    /// burst go uncounted).
    fn refused(&self, reason: super::peer::Refusal) {
        let count = {
            let mut tallies = self.refusals.locked();
            let tally = tallies.entry(reason).or_default();
            tally.unreported += 1;
            if tally.reported.is_some_and(|at| at.elapsed() < REFUSAL_REPORT_EVERY) {
                return;
            }
            tally.reported = Some(Instant::now());
            std::mem::take(&mut tally.unreported)
        };
        tracing::warn!(?reason, count, "refused a process on screen.sock that isn't Codync's screen helper");
        self.report_refusal(PeerSide::Host, reason, count);
    }

    fn report_refusal(&self, side: PeerSide, reason: super::peer::Refusal, count: u64) {
        if let Some(report) = self.on_refused.get() {
            report(side, reason, count);
        }
    }

    /// Nothing from a previous helper carries over to the next one.
    fn reset_helper_state(&self) {
        self.end_viewers(&mut self.sessions.locked(), |_, _| true);
        *self.status.locked() = HelperStatus::default();
        self.control.locked().user = None;
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
