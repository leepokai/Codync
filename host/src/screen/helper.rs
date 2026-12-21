//! The screen helper's socket: accepting helpers, JSON-RPC requests to them, and the Linux helper process.
//! Windows has no screen helper yet, so nothing listens there.

use super::HELPER_TIMEOUT;
#[cfg(unix)]
use super::Screen;
#[cfg(any(target_os = "linux", all(unix, test)))]
use super::capability::{Problem, Reason};
#[cfg(unix)]
use super::quality::Profile;
use crate::LockExt;
use anyhow::{Context, Result, anyhow, bail};
use codync_screen_protocol::Call;
#[cfg(unix)]
use codync_screen_protocol::{Notification, PROTOCOL, Refusal, SessionState, Status, Tune};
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
    pub(super) async fn call<C: Call>(&self, call: &C) -> Result<C::Reply> {
        self.call_within(call, HELPER_TIMEOUT).await
    }

    /// A request that may take up to `timeout` (a permission dialog, a computer-use driver call).
    pub(super) async fn call_within<C: Call>(&self, call: &C, timeout: Duration) -> Result<C::Reply> {
        let reply = self.request(C::METHOD, serde_json::to_value(call)?, timeout).await?;
        serde_json::from_value(reply).with_context(|| format!("the screen helper's answer to `{}`", C::METHOD))
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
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

#[cfg(target_os = "linux")]
pub(super) use codync_computer::session::graphical as graphical_session;

/// Whether the Linux helper has a reason to run ([`Screen::wanted`](super::Screen)). A bot is one only once
/// [`once_off`](super::once_off) is done (`told`), however often that fails first.
#[cfg(target_os = "linux")]
fn wanted(hub: &crate::hub::Hub, told: bool) -> bool {
    let screen = &hub.screen;
    let setting_up = || screen.setting_up.locked().is_some_and(|until| Instant::now() < until);
    screen.enabled() || setting_up() || (told && graphical_session() && super::computer::holds_portal() && any_bot(hub))
}

/// Whether some bot may use this computer. A thread may only while its bot does.
#[cfg(target_os = "linux")]
fn any_bot(hub: &crate::hub::Hub) -> bool {
    hub.store.bots().is_ok_and(|rows| rows.iter().any(|row| !row.deleted && row.config.computer))
}

/// Linux: the host runs `codync-screen` itself while something needs it (on macOS launchd runs Codync Screen for the
/// app). Restarts it if it exits; stops it when nothing does.
#[cfg(target_os = "linux")]
pub async fn supervise_linux_helper(hub: Arc<crate::hub::Hub>) {
    let screen = hub.screen.clone();
    let mut told = false;
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("codync-screen")));
    let program = exe.filter(|p| p.is_file()).unwrap_or_else(|| "codync-screen".into());
    let mut child: Option<(tokio::process::Child, Instant)> = None;
    let mut next_look = Instant::now();
    let mut restarts = Restarts::default();
    let mut next_start = Instant::now();
    loop {
        if Instant::now() >= next_look && graphical_session() {
            // A connected one too: it starts without its streaming plugins.
            let x11 = on_x11(&screen.status.locked());
            let problem = problem(&program, x11).await;
            let health = Health { problem, accessibility: codync_computer::atspi::available().await };
            let before = std::mem::replace(&mut *screen.health.locked(), health.clone());
            if before != health {
                screen.emit();
            }
            next_look = Instant::now() + LOOK_AGAIN;
        }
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
        // Before the helper may start for a bot alone.
        if !told && graphical_session() && super::computer::holds_portal() {
            told = super::once_off::run(&hub);
        }
        let wanted = wanted(&hub, told);
        if screen.wanted.swap(wanted, Ordering::Relaxed) != wanted {
            screen.emit();
        }
        if !wanted {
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

/// What the host finds out about this Linux desktop, whether or not the helper runs.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Health {
    /// Why the helper can't run.
    pub(super) problem: Option<Problem>,
    /// It has an accessibility service.
    pub(super) accessibility: bool,
}

#[cfg(target_os = "linux")]
impl Default for Health {
    /// Nothing wrong until looked at.
    fn default() -> Self {
        Self { problem: None, accessibility: true }
    }
}

/// Packages come and go while the host runs (a cloud computer's setup installs `GStreamer` after it started).
#[cfg(target_os = "linux")]
const LOOK_AGAIN: Duration = Duration::from_mins(1);

/// Why `codync-screen` can't run here, asked of itself (`--check`).
#[cfg(target_os = "linux")]
async fn problem(program: &std::path::Path, x11: bool) -> Option<Problem> {
    let check =
        tokio::process::Command::new(program).arg("--check").args(x11.then_some("x11")).kill_on_drop(true).output();
    match tokio::time::timeout(Duration::from_secs(20), check).await {
        Ok(Ok(out)) if out.status.success() => None,
        Ok(Ok(out)) => Some(explain(&String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))),
        Ok(Err(_)) => Some(Reason::HelperMissing.into()),
        Err(_) => {
            tracing::debug!(program = %program.display(), "codync-screen --check didn't answer");
            None
        }
    }
}

/// Whether the connected helper already shows the screen through X11, so no portal package matters to it.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn on_x11(status: &Status) -> bool {
    status.capture && status.portal.is_none()
}

/// A failed `--check`: the package it names, or what the dynamic loader says before it even starts.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn explain(stdout: &str, stderr: &str) -> Problem {
    let word = |text: &str| {
        let word: String = text.chars().take_while(|c| c.is_ascii_alphanumeric() || ".+-_".contains(*c)).collect();
        (!word.is_empty() && word.len() <= 64).then_some(word)
    };
    if let Some((_, rest)) = stderr.split_once("version `GLIBC_") {
        return Problem { reason: Reason::SystemTooOld, detail: word(rest).map(|v| format!("glibc {v}")) };
    }
    let library = stderr.split_once("error while loading shared libraries: ").map(|(_, rest)| rest);
    Problem { reason: Reason::GstreamerMissing, detail: word(library.unwrap_or(stdout)) }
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
    let Some(method) = msg["method"].as_str() else {
        if let Some(waiter) = msg["id"].as_i64().and_then(|id| link.pending.locked().remove(&id)) {
            let res = match msg.get("error") {
                Some(e) => Err(e["message"].as_str().map_or_else(|| e.to_string(), str::to_owned)),
                None => Ok(msg["result"].clone()),
            };
            let _ = waiter.send(res);
        }
        return false;
    };
    match serde_json::from_value(msg.clone()) {
        Ok(notification) => handle_notification(screen, link, notification),
        Err(error) => {
            tracing::warn!(method, error = format!("{error:#}"), "can't read the screen helper's notification");
            false
        }
    }
}

#[cfg(unix)]
fn handle_notification(screen: &Arc<Screen>, link: &Arc<Link>, notification: Notification) -> bool {
    match notification {
        Notification::Status(status) => {
            screen.take_status(spoken(status));
            true
        }
        Notification::Candidate { session, candidate } => {
            screen.helper_candidate(&session, &candidate);
            false
        }
        Notification::Refused { reason, count } => {
            tracing::warn!(
                ?reason,
                count,
                "the screen helper refused processes posing as codync-host before reaching this one"
            );
            screen.report_refusal(PeerSide::Helper, reason, count);
            false
        }
        Notification::Stats { session, sample } => {
            if let Some((previous, profile)) = screen.session_stats(&session, &sample) {
                tune(screen.clone(), link.clone(), session, previous, profile);
            }
            false
        }
        Notification::Session { session, state } => match state {
            SessionState::Closed => screen.remove_session(&session),
            SessionState::Failed { error } => {
                tracing::warn!(session, kind = ?error, "the screen helper ended a session whose stream failed");
                screen.session_failed(&session, error.into())
            }
            SessionState::Connected => {
                screen.session_connected(&session);
                false
            }
        },
    }
}

/// What a helper's status counts for: one that speaks another protocol can't be asked for anything, so it has no
/// grants or displays.
#[cfg(unix)]
fn spoken(status: Status) -> Status {
    if status.protocol == PROTOCOL {
        return status;
    }
    tracing::warn!(protocol = status.protocol, expected = PROTOCOL, "the screen helper is of another Codync version");
    Status {
        protocol: status.protocol,
        platform: status.platform,
        permission_app: status.permission_app,
        ..Status::default()
    }
}

/// Moves a session to the encoding its path calls for; a failure is asked again at the next report.
#[cfg(unix)]
fn tune(screen: Arc<Screen>, link: Arc<Link>, session: String, previous: Profile, profile: Profile) {
    tokio::spawn(async move {
        match link.call(&Tune { session: session.clone(), encoding: profile.encoding() }).await {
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
    pub(super) fn take_status(&self, status: Status) {
        #[cfg(target_os = "linux")]
        if status.capture && status.input {
            self.asked.locked().clear();
        }
        *self.status.locked() = status;
    }

    /// A peer this host refused: logged and reported, the first right away and then the count since,
    /// at most once per [`REFUSAL_REPORT_EVERY`] for each reason (refusals after the last report of a
    /// burst go uncounted).
    fn refused(&self, reason: Refusal) {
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

    fn report_refusal(&self, side: PeerSide, reason: Refusal, count: u64) {
        if let Some(report) = self.on_refused.get() {
            report(side, reason, count);
        }
    }

    /// Nothing from a previous helper carries over to the next one.
    fn reset_helper_state(&self) {
        self.end_viewers(&mut self.sessions.locked(), |_, _| true);
        *self.status.locked() = Status::default();
        self.control.locked().user = None;
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
