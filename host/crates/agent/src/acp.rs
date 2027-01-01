//! Minimal ACP (Agent Client Protocol) client: JSON-RPC 2.0 over a child process's stdio. `session/update`s arrive
//! as typed [`events`](crate::events), an unknown kind kept as sent so a newer adapter never breaks reading;
//! requests from the agent as a [`Request`] that answers itself when dropped unanswered.

use super::process::Process;
use crate::LockExt;
use crate::events::{Event, TaskKind, Update};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{mpsc, oneshot};

#[cfg(unix)]
mod shimmed;
#[cfg(not(unix))]
mod unshimmed;

pub mod auth;
pub(crate) mod calls;
mod capabilities;
pub mod claude;
pub mod codebuddy;
pub mod copilot;
pub(crate) mod exit;
pub mod first_session;
mod kimi;
mod late_stop;
pub mod models;
mod opencode_failure;
pub mod own_turns;
pub mod provider_auth;
pub mod refusal;
mod request;
mod script_call;
mod session;
pub(crate) use capabilities::outdated_opencode;
pub use capabilities::{Adapter, Capabilities, Reopen, opens_session};
pub use exit::{exit_tail, stderr_reason};
pub use late_stop::StoppedPrompt;
pub use request::{
    ELICITATION, METHOD_NOT_FOUND, PERMISSION, Permission, PermissionOption, Request, UnmatchedApproval,
};
pub use script_call::ScriptCall;
pub use session::{Session, Steered, StopReason};

/// A JSON string with its text trimmed, when any is left.
pub(crate) fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// How long a stopped agent gets to exit by itself before what's left of it is killed.
pub(crate) const EXIT_GRACE: Duration = Duration::from_secs(10);

/// Who stops an agent, which bounds how long stopping it may take.
#[derive(Clone, Copy)]
enum Runner {
    Host,
    /// Codync's adapter, which the host gives [`EXIT_GRACE`] itself.
    Adapter,
}

/// Agents [`Acp::kill`] is still stopping, for the host to wait for before it exits.
static STOPPING: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>> = std::sync::Mutex::new(Vec::new());
/// Every agent started, for the host to stop whichever are left before it exits.
static STARTED: std::sync::Mutex<Started> = std::sync::Mutex::new(Started { closed: false, agents: Vec::new() });

/// The agents [`stop_all`] stops, and whether it has: an API call still under way then starts none it would leave
/// running (`process::exit` drops no process).
struct Started {
    closed: bool,
    agents: Vec<Weak<Acp>>,
}

impl Started {
    fn note(&mut self, acp: &Arc<Acp>) {
        self.agents.retain(|acp| acp.strong_count() > 0);
        self.agents.push(Arc::downgrade(acp));
    }

    /// Closes the list for good and hands back the agents still running.
    fn close(&mut self) -> Vec<Arc<Acp>> {
        self.closed = true;
        std::mem::take(&mut self.agents).iter().filter_map(Weak::upgrade).collect()
    }
}

/// What the agent sends the app.
#[derive(Debug)]
pub enum Incoming {
    /// A `session/update`, or an agent's own notification that says as much of a session ([`copilot`]).
    Update(Update),
    /// The next message is the update that says the agent began a turn by itself in `session`. `answered`: the app's
    /// last prompt it had answered by then. An answer goes to its [`Answer`], not through here, so nothing else says
    /// whether the turn began before it or behind it.
    OwnTurn { session: Option<String>, kind: TaskKind, answered: Option<i64> },
    /// Any other notification.
    Notification { method: String, params: Value },
    /// A request to the app.
    Request(Request),
    /// The process ended; the last lines it wrote to stderr.
    Closed { stderr_tail: String },
}

/// Where messages to the agent go: its stdin, or the socket of the shim that holds it ([`shimmed`]).
enum Sink {
    Pipe(ChildStdin),
    #[cfg(unix)]
    Shim(tokio::net::unix::OwnedWriteHalf),
}

impl Sink {
    /// One message as written: a line on stdin, a `Line` message to a shim.
    fn bytes(&self, msg: &Value) -> Result<Vec<u8>> {
        match self {
            Self::Pipe(_) => {
                let mut line = serde_json::to_vec(msg)?;
                line.push(b'\n');
                Ok(line)
            }
            #[cfg(unix)]
            Self::Shim(_) => Ok(crate::shim::frame(&crate::shim::ToShim::Line { line: serde_json::to_string(msg)? })),
        }
    }

    fn stream(&mut self) -> &mut (dyn AsyncWrite + Send + Unpin) {
        match self {
            Self::Pipe(stdin) => stdin,
            #[cfg(unix)]
            Self::Shim(socket) => socket,
        }
    }
}

/// What every message to the agent goes through. `None` once stopped: the closed pipe tells the agent to exit (a
/// shim's closed socket tells the shim to stop it).
pub(crate) struct Writer(tokio::sync::Mutex<Option<Sink>>);

impl Writer {
    /// Closes the agent's stdin; writes fail as stopped after it.
    async fn close(&self) {
        self.0.lock().await.take();
    }

    async fn write(&self, msg: Value) -> Result<()> {
        self.write_if(msg, || true).await.map(drop)
    }

    /// Writes `msg` when `wanted` still holds once its turn to write has come, so nothing is written between the two.
    /// Whether it was written.
    async fn write_if(&self, msg: Value, wanted: impl FnOnce() -> bool) -> Result<bool> {
        let mut sink = self.0.lock().await;
        if !wanted() {
            return Ok(false);
        }
        let sink = sink.as_mut().ok_or_else(|| Failure::error(FailureKind::Exited, "agent stopped"))?;
        let line = sink.bytes(&msg)?;
        let stream = sink.stream();
        let written = async {
            stream.write_all(&line).await?;
            stream.flush().await
        };
        match written.await {
            // The agent exited before reading it.
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
                Err(Failure::error(FailureKind::Exited, "agent process exited"))
            }
            r => Ok(r.map(|()| true)?),
        }
    }
}

/// In-flight requests by JSON-RPC id. A std mutex: it's never held across an `.await`.
type Pending = Arc<std::sync::Mutex<HashMap<i64, Waiter>>>;

/// Who waits for a request's answer.
struct Waiter {
    answer: oneshot::Sender<Result<Value, Value>>,
    /// The request is a prompt.
    prompt: bool,
    /// The compaction it asks for, in an agent that answers before it is over ([`kimi`]).
    compaction: Option<kimi::Asked>,
}

impl Waiter {
    /// For the answer to `method` with `params`, which goes to `answer`.
    fn of(method: &str, params: &Value, answer: oneshot::Sender<Result<Value, Value>>) -> Self {
        Self { answer, prompt: method == "session/prompt", compaction: kimi::Asked::by(method, params) }
    }
}

/// What the reader of an agent's output remembers from one line to the next.
#[derive(Default)]
struct Heard {
    calls: calls::Calls,
    compactions: kimi::Compactions,
    /// The last prompt whose answer was handed to its waiter.
    answered: Option<i64>,
}

/// A JSON-RPC error answer (downcast from `request`'s error to read the code).
#[derive(Debug)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    /// The adapter's own category (`data.errorKind`: Claude's `rate_limit`, `overloaded`, …, Codex's
    /// `usage_limit_exceeded`, …; `CodeBuddy`'s `data.category`: `auth`, `custom_model_auth`, …;
    /// Mistral Vibe's exhausted allowance, read by `vibe_kind`, and `OpenCode`'s failures, by `opencode_failure`, as
    /// the same), kept only when it's an identifier, as it can go to usage analytics.
    pub kind: Option<String>,
}

/// ACP's "authentication required".
pub const AUTH_REQUIRED: i64 = -32000;
/// JSON-RPC's "internal error".
pub const INTERNAL_ERROR: i64 = -32603;
/// An adapter's category for an agent that quit or went quiet before it answered: nothing was refused.
pub const NO_ANSWER: &str = "no_answer";
/// Kimi Code's refusal of a prompt while it counts another turn as running (`data.code` `turn.agent_busy`), as a
/// category ([`refused_as_busy`]).
const AGENT_BUSY: &str = "agent_busy";
/// The `kind` of a refusal to switch the running turn's mode, which its next turn takes (Codync's Codex adapter).
pub const MODE_NEXT_TURN: &str = "mode_next_turn";
/// Mistral Vibe's code for both a rate limit and an exhausted allowance (`vibe/acp/exceptions.py`); only
/// `data.reason == "usage_limit"` tells the allowance apart, as a rate limit passes once retried.
const VIBE_RATE_LIMITED: i64 = -31001;

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

/// Whether an agent's error asks for signing in: ACP's code, the category of an adapter that names one, or the
/// words of one that names none. A named category is believed: `CodeBuddy`'s `custom_model_auth` (a bad key in
/// `models.json`) says "Authentication failed" but signing in doesn't fix it. An agent that isn't set up never does,
/// though its setup hint names the sign-in command (`claude auth login`): installing it comes first.
pub fn needs_sign_in(e: &anyhow::Error) -> bool {
    if e.chain().filter_map(|c| c.downcast_ref::<Failure>()).any(|f| f.kind == FailureKind::NotSetUp) {
        return false;
    }
    match e.chain().find_map(|c| c.downcast_ref::<RpcError>()) {
        Some(r) if r.kind.is_some() => signed_out(r),
        Some(r) => r.code == AUTH_REQUIRED || says_auth(&r.message) || says_auth(&e.to_string()),
        None => says_auth(&e.to_string()),
    }
}

/// Whether an error's words are about signing in.
fn says_auth(text: &str) -> bool {
    text.to_lowercase().contains("auth")
}

/// Whether an agent's error answer says it is signed out: ACP's code, or an adapter's category for it (the Agent
/// SDK's `authentication_failed`, `CodeBuddy`'s `auth`…).
pub fn signed_out(r: &RpcError) -> bool {
    const KINDS: [&str; 4] = ["authentication_failed", "oauth_org_not_allowed", "unauthorized", "auth"];
    r.code == AUTH_REQUIRED || r.kind.as_deref().is_some_and(|k| KINDS.contains(&k))
}

/// Whether a failed prompt may have left its session dead in the agent: an internal error the
/// adapter gave no category. Claude's adapter answers every later prompt on a session whose query
/// stream ended with one ("The Claude Agent session has ended") until the session is closed.
pub fn may_end_session(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<RpcError>()).any(|r| r.code == INTERNAL_ERROR && r.kind.is_none())
}

/// Whether the agent refused a prompt unread because it counts another turn as running.
pub fn refused_as_busy(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<RpcError>()).any(|r| r.kind.as_deref() == Some(AGENT_BUSY))
}

/// Whether the agent keeps its running turn in the mode it has, and takes the one asked for at the next.
pub fn takes_mode_next_turn(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<RpcError>()).any(|r| r.kind.as_deref() == Some(MODE_NEXT_TURN))
}

/// A way an agent fails that the host itself recognizes, kept as a type so usage
/// analytics can count it (`turn_finished.error`) without its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// No way to start the agent on this computer.
    NotSetUp,
    /// Its registry build couldn't be downloaded or installed ([`crate::registry::command`]).
    InstallFailed,
    /// The agent stopped answering.
    Timeout,
    /// The agent process went away mid-request.
    Exited,
    /// The agent wouldn't take the bot's model.
    NoModel,
    /// The agent doesn't have the mode the bot works in.
    ModeMissing,
    /// The agent exited losing a race with another of its processes started at once ([`first_session`]).
    StartRace,
    /// The agent refuses to work in a folder its user never trusted (`trust`): it starts there only with its trust flag.
    FolderUntrusted,
}

#[derive(Debug)]
pub struct Failure {
    pub kind: FailureKind,
    message: String,
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn error(kind: FailureKind, message: impl Into<String>) -> anyhow::Error {
        Self::new(kind, message).into()
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// A request already written to the agent, waiting for its response.
pub struct Answer {
    id: i64,
    pending: Pending,
    rx: Option<oneshot::Receiver<std::result::Result<Value, Value>>>,
    /// A start's turn ([`first_session`]): the next agent waiting for it starts once this is answered or dropped.
    _turn: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Answer {
    /// Its JSON-RPC id.
    pub fn id(&self) -> i64 {
        self.id
    }

    pub async fn response(mut self) -> Result<Value> {
        let receiver = self.rx.take().expect("a response is consumed once");
        match receiver.await {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(rpc_error(&e).into()),
            // The reader drops every waiter when the process goes away.
            Err(_) => Err(Failure::error(FailureKind::Exited, "agent process exited")),
        }
    }
}

/// An abandoned request (timed out, cancelled) no longer waits for its response.
impl Drop for Answer {
    fn drop(&mut self) {
        self.pending.locked().remove(&self.id);
    }
}

/// A JSON-RPC error object as an [`RpcError`].
pub(crate) fn rpc_error(e: &Value) -> RpcError {
    let msg = e["message"].as_str().map_or_else(|| e.to_string(), str::to_owned);
    let message = match e["data"]["details"].as_str().or(e["data"].as_str()) {
        Some(d) => format!("{msg} ({d})"),
        None => msg,
    };
    let kind = e["data"]["errorKind"]
        .as_str()
        .or(e["data"]["category"].as_str())
        .map(str::to_owned)
        .filter(|k| !k.is_empty() && k.len() <= 40 && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        .or_else(|| vibe_kind(e))
        .or_else(|| opencode_failure::kind(e).map(str::to_owned))
        .or_else(|| (e["data"]["code"] == "turn.agent_busy").then(|| AGENT_BUSY.to_owned()));
    RpcError { code: e["code"].as_i64().unwrap_or_default(), message, kind }
}

/// Mistral Vibe names no category for an exhausted allowance, only its words or its code with `data.reason`
/// (docs/upstream-agents/mistral-vibe.md): `usage_limit_exceeded`, as Codex's.
fn vibe_kind(e: &Value) -> Option<String> {
    let exhausted = e["message"] == "Vibe budget exhausted."
        || (e["code"].as_i64() == Some(VIBE_RATE_LIMITED) && e["data"]["reason"] == "usage_limit");
    exhausted.then(|| "usage_limit_exceeded".to_owned())
}

/// What holds the agent's process tree.
enum Owner {
    /// This process: dropping it kills what the agent started.
    Local(Arc<tokio::sync::Mutex<Process>>),
    /// A shim ([`shimmed`]): ending the connection without detaching stops it.
    #[cfg(unix)]
    Shim(shimmed::Link),
}

pub struct Acp {
    writer: Arc<Writer>,
    next_id: AtomicI64,
    pending: Pending,
    owner: Owner,
    /// The process Codync started: the process group leader on Unix, the shell running the command line on Windows.
    pid: Option<u32>,
    /// What the embedder ties to this process's life (a cloud computer's keeper grants): dropped once it is stopped,
    /// or gone.
    held: std::sync::Mutex<Option<Box<dyn Send>>>,
    /// Its start's turn ([`first_session`]), given up once its session request is answered.
    opening: std::sync::Mutex<Option<tokio::sync::OwnedMutexGuard<()>>>,
}

impl Acp {
    /// Spawns `command` through the shell so user-provided commands (npx, env vars) just work.
    /// `env` stays out of the command line (it can hold API keys).
    pub fn spawn(
        command: &str,
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>)> {
        let mut process = agent_command(command, cwd, env);
        // Held until it is noted: `stop_all` either sees it or has already closed the list.
        let mut started = STARTED.locked();
        anyhow::ensure!(!started.closed, "the host is stopping");
        let mut child = process.spawn().with_context(|| format!("starting `{command}`"))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let pid = child.id();
        let child = Arc::new(tokio::sync::Mutex::new(Process::new(child)?));
        let (ended, leader_ended) = oneshot::channel();
        Process::monitor(&child, ended);
        // Deliberately unbounded: `session/load` replays a whole history as notifications
        // *before* its response, while the bot is still awaiting that response. A bounded
        // queue would stall this reader, and with it the response — a deadlock.
        let (tx, rx) = mpsc::unbounded_channel();
        let pending = Pending::default();
        let writer = Arc::new(Writer(tokio::sync::Mutex::new(Some(Sink::Pipe(stdin)))));

        let tail = Arc::new(std::sync::Mutex::new(VecDeque::<String>::with_capacity(exit::STDERR_TAIL_LINES)));
        let stderr_read = {
            let tail = tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "agent", stderr = %line);
                    exit::push_tail(&mut tail.locked(), line);
                }
            })
        };
        {
            let pending = pending.clone();
            let requests_writer = Arc::downgrade(&writer);
            tokio::spawn(async move {
                let read = async {
                    let mut lines = BufReader::new(stdout).lines();
                    let mut heard = Heard::default();
                    while let Ok(Some(line)) = lines.next_line().await {
                        dispatch(&line, &mut heard, &tx, &pending, &requests_writer);
                    }
                };
                // Once the agent exited by itself, what it wrote last is read for a moment, not until stdout closes: a
                // process that left its tree (its own session, a job escapee on Windows) can hold it open forever (#466).
                let left = async {
                    match leader_ended.await {
                        Ok(()) => tokio::time::sleep(exit::STDERR_FLUSH).await,
                        // Being stopped: `kill` fails the waiters.
                        Err(_) => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = read => {}
                    () = left => {}
                }
                // What it printed on its way out is still being read; a child that keeps stderr open isn't waited for.
                // Read before the waiters fail, so `Closed` follows their failure at once.
                let _ = tokio::time::timeout(exit::STDERR_FLUSH, stderr_read).await;
                // Process gone: dropping the waiters fails them as `FailureKind::Exited`.
                pending.locked().clear();
                let stderr_tail = tail.locked().iter().cloned().collect::<Vec<_>>().join("\n");
                let _ = tx.send(Incoming::Closed { stderr_tail });
            });
        }

        let acp = Arc::new(Self {
            writer,
            next_id: AtomicI64::new(1),
            pending,
            owner: Owner::Local(child),
            pid,
            held: std::sync::Mutex::default(),
            opening: std::sync::Mutex::default(),
        });
        started.note(&acp);
        Ok((acp, rx))
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Keeps `guard` (the grants in this process's environment) for as long as it runs: `kill` or drop drops it.
    pub fn hold(&self, guard: impl Send + 'static) {
        *self.held.locked() = Some(Box::new(guard));
    }

    /// Keeps `turn` ([`first_session::turn`]) until its first session request is answered or given up, or it stops.
    pub fn until_session(&self, turn: Option<tokio::sync::OwnedMutexGuard<()>>) {
        *self.opening.locked() = turn;
    }

    /// Whether it holds something from [`hold`](Self::hold).
    pub fn holds(&self) -> bool {
        self.held.locked().is_some()
    }

    /// Everything still running in the agent's job.
    #[cfg(windows)]
    pub async fn job_processes(&self) -> Result<Vec<super::process::JobProcess>> {
        let Owner::Local(child) = &self.owner;
        child.lock().await.processes().await
    }

    async fn write(&self, msg: Value) -> Result<()> {
        self.writer.write(msg).await
    }

    pub async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let answer = self.send(method, params).await?;
        answer.response().await
    }

    /// Writes a request and returns its pending answer: anything written after this
    /// (a `session/cancel`) reaches the agent after the request itself.
    pub async fn send(&self, method: &str, params: Value) -> Result<Answer> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.locked().insert(id, Waiter::of(method, &params, tx));
        let turn = if opens_session(method) { self.opening.locked().take() } else { None };
        let answer = Answer { id, pending: self.pending.clone(), rx: Some(rx), _turn: turn };
        self.write(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        Ok(answer)
    }

    pub async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(json!({"jsonrpc": "2.0", "method": method, "params": params})).await
    }

    /// Stops the agent and everything it started, without waiting for it. Closing its stdin
    /// lets it exit by itself first: Claude Code killed during an OAuth refresh loses the new
    /// refresh token, and the user's login with it.
    pub async fn kill(&self) {
        self.end(Runner::Host).await;
    }

    /// [`Self::kill`] for a Codex that Codync's adapter runs: over before the host, stopping the adapter, kills it.
    pub(crate) async fn kill_nested(&self) {
        self.end(Runner::Adapter).await;
    }

    async fn end(&self, runner: Runner) {
        // Its requests fail now as `FailureKind::Exited`, not at stdout EOF: a process that left its tree (its own
        // session, or a job escapee on Windows) can hold stdout open forever, and with it the turn (#466).
        self.pending.locked().clear();
        let stopping = match &self.owner {
            Owner::Local(child) => {
                let mut process = child.lock().await;
                if !process.begin_stop() {
                    return;
                }
                self.let_go();
                self.writer.close().await;
                let owned = child.clone();
                tokio::spawn(async move {
                    let mut process = owned.lock().await;
                    match runner {
                        Runner::Host => process.stop_within(EXIT_GRACE).await,
                        Runner::Adapter => process.stop_nested().await,
                    }
                })
            }
            #[cfg(unix)]
            Owner::Shim(link) => {
                let Some(stopped) = link.stop() else { return };
                self.let_go();
                self.writer.kill_shim().await;
                tokio::spawn(stopped)
            }
        };
        let mut tasks = STOPPING.locked();
        tasks.retain(|task| !task.is_finished());
        tasks.push(stopping);
    }

    /// Drops what is tied to the process's life: the embedder's guard and its start's turn.
    fn let_go(&self) {
        let held = self.held.locked().take();
        drop(held);
        let turn = self.opening.locked().take();
        drop(turn);
    }
}

/// How an agent starts, here or in its shim (`shim::serve`): through the shell so user-provided commands (npx, env vars)
/// just work, with `env` off the command line (it can hold API keys), its stdio piped, and its whole process tree its
/// own, so stopping it stops everything it started.
pub(crate) fn agent_command(command: &str, cwd: &str, env: &[(String, String)]) -> tokio::process::Command {
    let mut process = crate::shell::exec(command).tokio();
    // One this process inherited is its own agent's.
    #[cfg(unix)]
    process.env_remove(crate::shim::record::ENV);
    crate::shell::apply_env(process.as_std_mut(), env);
    // After `env`, whose `no_proxy` it extends: loopback goes direct, the rest through the user's proxy.
    crate::proxy::apply(process.as_std_mut());
    process.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    crate::process::own_tree(&mut process);
    process
}

/// An agent a shim holds again, as [`Acp::attach`] found it (never on Windows).
pub struct Attached {
    pub acp: Arc<Acp>,
    pub inbox: mpsc::UnboundedReceiver<Incoming>,
    /// The answer to the request the app asked to adopt, when the agent hasn't answered it yet or the app that left
    /// never read the answer. `None`: the app that left read it.
    pub answer: Option<Answer>,
}

/// What [`dispatch`] did with a line from the agent's stdout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dispatched {
    /// Queued in the inbox.
    Queued,
    /// Queued as two messages: [`Incoming::OwnTurn`] and the update it is about.
    OwnTurn,
    /// Answered pending request `id`.
    Answered(i64),
    /// Ignored or dropped.
    None,
}

/// Hands one line the agent wrote to whoever waits for it: a response to its request's waiter, anything else to
/// `inbox`.
fn dispatch(
    line: &str,
    heard: &mut Heard,
    inbox: &mpsc::UnboundedSender<Incoming>,
    pending: &Pending,
    requests_writer: &Weak<Writer>,
) -> Dispatched {
    let Ok(mut msg) = serde_json::from_str::<Value>(line) else {
        tracing::debug!(target: "agent", stdout = %line, "ignoring non-JSON output");
        return Dispatched::None;
    };
    let queued = |ok: bool| if ok { Dispatched::Queued } else { Dispatched::None };
    let method = msg["method"].as_str().map(str::to_owned);
    match (method, msg.get("id").cloned()) {
        (Some(method), Some(id)) if !id.is_null() => {
            if method == PERMISSION {
                heard.calls.permission(&mut msg["params"]);
            }
            let own_turn = own_turns::told(&method, &msg["params"]);
            if let Some(update) = own_turn.filter(|_| own_turns::admit(&method, &id, requests_writer)) {
                return queue_update(update, heard.answered, inbox);
            }
            let request = Request::new(id, method, msg["params"].clone(), requests_writer.clone());
            queued(inbox.send(Incoming::Request(request)).is_ok())
        }
        (Some(method), _) if method == "session/update" => {
            heard.calls.update(&mut msg["params"]);
            let ended = heard.compactions.update(&mut msg["params"], pending);
            let own_turn = own_turns::told(&method, &msg["params"]);
            let update = own_turn.unwrap_or_else(|| Update::parse(&msg["params"]));
            let sent = queue_update(update, heard.answered, inbox);
            // Behind the update: the app reads that it is over before the answer that waited for it.
            if let Some(ended) = ended {
                ended.answer(pending);
            }
            sent
        }
        (Some(method), _) => {
            let told = copilot::model_call(&method, &msg["params"]);
            if let Some(update) = told.or_else(|| own_turns::told(&method, &msg["params"])) {
                return queue_update(update, heard.answered, inbox);
            }
            let params = msg["params"].clone();
            queued(inbox.send(Incoming::Notification { method, params }).is_ok())
        }
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else { return Dispatched::None };
            heard.compactions.meet(&msg["result"]);
            if msg.get("error").is_none() && heard.compactions.keep(id, &msg["result"], pending) {
                return Dispatched::Answered(id);
            }
            let Some(waiter) = pending.locked().remove(&id) else { return Dispatched::None };
            if waiter.prompt {
                heard.answered = Some(id);
            }
            let res = match msg.get("error") {
                Some(err) => Err(err.clone()),
                None => Ok(msg["result"].clone()),
            };
            let _ = waiter.answer.send(res);
            Dispatched::Answered(id)
        }
        _ => Dispatched::None,
    }
}

/// Queues `update` in `inbox`: one that says the agent began a turn by itself behind the word of which prompt it had
/// `answered` by then.
fn queue_update(update: Update, answered: Option<i64>, inbox: &mpsc::UnboundedSender<Incoming>) -> Dispatched {
    let mut done = Dispatched::Queued;
    if let Event::Task(task) = &update.event
        && let Some(kind) = task.own_turn()
    {
        let _ = inbox.send(Incoming::OwnTurn { session: update.session.clone(), kind, answered });
        done = Dispatched::OwnTurn;
    }
    // A closed inbox takes neither.
    if inbox.send(Incoming::Update(update)).is_ok() { done } else { Dispatched::None }
}

/// Waits until every agent being stopped has exited or been killed: at most [`EXIT_GRACE`], then
/// [`UNWIND`](super::process::UNWIND) for its tree to end from its leaves up.
pub async fn stopped() {
    let tasks = std::mem::take(&mut *STOPPING.locked());
    futures::future::join_all(tasks).await;
}

/// Stops every agent left and waits for them, before the host exits: `process::exit` drops no process, and Cursor's agent
/// outlives its closed stdin. The bots stop their own, so this is for a sign-in check or a model list still under way.
pub async fn stop_all() {
    let started = STARTED.locked().close();
    futures::future::join_all(started.iter().map(|acp| acp.kill())).await;
    stopped().await;
}

/// Plain-text rendering of an ACP content block list / tool-call content list.
pub fn content_text(v: &Value) -> String {
    match v {
        Value::Array(items) => items.iter().map(content_text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => match o.get("type").and_then(Value::as_str) {
            Some("text") => o.get("text").and_then(Value::as_str).unwrap_or_default().to_owned(),
            Some("content") => o.get("content").map(content_text).unwrap_or_default(),
            Some("resource_link") => o.get("uri").and_then(Value::as_str).unwrap_or_default().to_owned(),
            Some("resource") => {
                o.get("resource").and_then(|r| r.get("text")).and_then(Value::as_str).unwrap_or_default().to_owned()
            }
            _ => String::new(),
        },
        _ => String::new(),
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests;
